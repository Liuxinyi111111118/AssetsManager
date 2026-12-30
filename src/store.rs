//! 崩溃安全存储引擎（零依赖）。
//! 事实源 = 追加式 JSONL 事件日志；内存只存当前态（RwLock）。
//! 所有写操作经 mpsc 交单写线程：校验 → append+flush → 改内存，保证
//! “日志先行”；快照 tmp→rename 原子替换；重启按 seq 幂等重放，
//! 尾部半行/损坏行截断恢复。流水永在磁盘，空闲内存不随历史增长。

use crate::json::{self, Map, Value};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const STATUSES: [&str; 5] = ["在用", "闲置", "借出", "维修", "报废"];
const SNAPSHOT_EVERY: u64 = 1000;

pub fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: u64,
    pub kind: String, // asset | sku
    pub name: String,
    pub sku_code: String,
    pub category: String,
    /// 分组（可跨分类归组，如「工作设备」下含电脑/手机/配件）
    pub group: String,
    pub tags: Vec<String>,
    pub unit: String,
    pub cost: f64,
    pub price: f64,
    pub low_stock: i64,
    pub status: String,
    pub location_id: u64,
    /// 归属父物品 ID（0 = 无归属）。仅资产间关联。
    pub parent_id: u64,
    /// 与父物品的关系："sub" 附属子物品 / "part" 组成零件 / "" 无
    pub rel: String,
    pub acquired_at: String,
    pub note: String,
    pub deleted: bool,
    pub created_ts: i64,
    pub updated_ts: i64,
    pub last_status_ts: i64,
}

impl Item {
    pub fn to_json(&self) -> Value {
        json::obj(vec![
            ("id", json::n(self.id as f64)),
            ("kind", json::s(&self.kind)),
            ("name", json::s(&self.name)),
            ("sku_code", json::s(&self.sku_code)),
            ("category", json::s(&self.category)),
            ("group", json::s(&self.group)),
            ("tags", Value::Arr(self.tags.iter().map(|t| json::s(t)).collect())),
            ("unit", json::s(&self.unit)),
            ("cost", json::n(self.cost)),
            ("price", json::n(self.price)),
            ("low_stock", json::n(self.low_stock as f64)),
            ("status", json::s(&self.status)),
            ("location_id", json::n(self.location_id as f64)),
            ("parent_id", json::n(self.parent_id as f64)),
            ("rel", json::s(&self.rel)),
            ("acquired_at", json::s(&self.acquired_at)),
            ("note", json::s(&self.note)),
            ("deleted", Value::Bool(self.deleted)),
            ("created_ts", json::n(self.created_ts as f64)),
            ("updated_ts", json::n(self.updated_ts as f64)),
            ("last_status_ts", json::n(self.last_status_ts as f64)),
        ])
    }
    fn from_json(v: &Value) -> Option<Item> {
        Some(Item {
            id: v.get("id")?.as_i64()? as u64,
            kind: v.str_or("kind", "asset").to_string(),
            name: v.str_or("name", "").to_string(),
            sku_code: v.str_or("sku_code", "").to_string(),
            category: v.str_or("category", "").to_string(),
            group: v.str_or("group", "").to_string(),
            tags: v
                .get("tags")
                .and_then(|t| t.as_arr())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default(),
            unit: v.str_or("unit", "件").to_string(),
            cost: v.get("cost").and_then(|x| x.as_f64()).unwrap_or(0.0),
            price: v.get("price").and_then(|x| x.as_f64()).unwrap_or(0.0),
            low_stock: v.get("low_stock").and_then(|x| x.as_i64()).unwrap_or(0),
            status: v.str_or("status", "在用").to_string(),
            location_id: v.get("location_id").and_then(|x| x.as_i64()).unwrap_or(0) as u64,
            parent_id: v.get("parent_id").and_then(|x| x.as_i64()).unwrap_or(0).max(0) as u64,
            rel: v.str_or("rel", "").to_string(),
            acquired_at: v.str_or("acquired_at", "").to_string(),
            note: v.str_or("note", "").to_string(),
            deleted: v.get("deleted").and_then(|x| x.as_bool()).unwrap_or(false),
            created_ts: v.get("created_ts").and_then(|x| x.as_i64()).unwrap_or(0),
            updated_ts: v.get("updated_ts").and_then(|x| x.as_i64()).unwrap_or(0),
            last_status_ts: v.get("last_status_ts").and_then(|x| x.as_i64()).unwrap_or(0),
        })
    }
}

#[derive(Debug, Default)]
pub struct State {
    pub seq: u64,
    pub next_id: u64,
    pub next_loc_id: u64,
    pub items: HashMap<u64, Item>,
    /// (item_id, location_id) -> 数量，仅 sku
    pub stock: HashMap<(u64, u64), i64>,
    pub locations: HashMap<u64, String>,
}

impl State {
    fn fresh() -> State {
        let mut st = State {
            next_id: 1,
            next_loc_id: 2,
            ..Default::default()
        };
        st.locations.insert(1, "默认位置".to_string());
        st
    }
    fn total_stock(&self, item_id: u64) -> i64 {
        self.stock
            .iter()
            .filter(|((i, _), _)| *i == item_id)
            .map(|(_, q)| *q)
            .sum()
    }
    fn to_json(&self) -> Value {
        let items: Vec<Value> = self.items.values().map(|i| i.to_json()).collect();
        let stock: Vec<Value> = self
            .stock
            .iter()
            .map(|((i, l), q)| Value::Arr(vec![json::n(*i as f64), json::n(*l as f64), json::n(*q as f64)]))
            .collect();
        let locs: Vec<Value> = self
            .locations
            .iter()
            .map(|(id, name)| Value::Arr(vec![json::n(*id as f64), json::s(name)]))
            .collect();
        json::obj(vec![
            ("seq", json::n(self.seq as f64)),
            ("next_id", json::n(self.next_id as f64)),
            ("next_loc_id", json::n(self.next_loc_id as f64)),
            ("items", Value::Arr(items)),
            ("stock", Value::Arr(stock)),
            ("locations", Value::Arr(locs)),
        ])
    }
    fn load_snapshot(v: &Value) -> Option<State> {
        let mut st = State {
            seq: v.get("seq")?.as_i64()? as u64,
            next_id: v.get("next_id")?.as_i64()? as u64,
            next_loc_id: v.get("next_loc_id")?.as_i64()? as u64,
            ..Default::default()
        };
        for iv in v.get("items")?.as_arr()? {
            let item = Item::from_json(iv)?;
            st.items.insert(item.id, item);
        }
        for sv in v.get("stock")?.as_arr()? {
            let a = sv.as_arr()?;
            if a.len() == 3 {
                st.stock.insert(
                    (a[0].as_i64()? as u64, a[1].as_i64()? as u64),
                    a[2].as_i64()?,
                );
            }
        }
        for lv in v.get("locations")?.as_arr()? {
            let a = lv.as_arr()?;
            if a.len() == 2 {
                st.locations.insert(a[0].as_i64()? as u64, a[1].as_str()?.to_string());
            }
        }
        Some(st)
    }
}

fn set_field(m: &mut Map, k: &str, v: Value) {
    m.insert(k.to_string(), v);
}

/// 校验并（commit 时）应用一个事件。dry 模式只校验不改状态。
/// 事件须已含 seq/ts/预分配 id/adjust 的 delta。
fn apply_event(st: &mut State, ev: &Value, commit: bool) -> Result<Value, String> {
    let typ = ev.str_or("type", "");
    let ts = ev.get("ts").and_then(|x| x.as_i64()).unwrap_or(0);
    let item_id = ev.get("item_id").and_then(|x| x.as_i64()).unwrap_or(0) as u64;
    let loc = ev.get("loc").and_then(|x| x.as_i64()).unwrap_or(0) as u64;
    let to_loc = ev.get("to_loc").and_then(|x| x.as_i64()).unwrap_or(0) as u64;
    let delta = ev.get("delta").and_then(|x| x.as_i64()).unwrap_or(0);

    match typ {
        "create" => {
            let data = ev.get("data").ok_or("缺少 data")?;
            let mut m = data.as_obj().ok_or("data 必须是对象")?.clone();
            let id = ev.get("id").and_then(|x| x.as_i64()).ok_or("缺少 id")? as u64;
            let name = data.str_or("name", "").trim().to_string();
            if name.is_empty() || name.chars().count() > 200 {
                return Err("名称必填且不超过 200 字".into());
            }
            let kind = data.str_or("kind", "asset");
            if kind != "asset" && kind != "sku" {
                return Err("kind 必须是 asset 或 sku".into());
            }
            let cost = data.get("cost").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let price = data.get("price").and_then(|x| x.as_f64()).unwrap_or(0.0);
            if !cost.is_finite() || cost < 0.0 || !price.is_finite() || price < 0.0 {
                return Err("成本/售价必须是非负数".into());
            }
            let low = data.get("low_stock").and_then(|x| x.as_i64()).unwrap_or(0);
            if low < 0 {
                return Err("低库存阈值不能为负".into());
            }
            let status = data.str_or("status", "在用");
            if kind == "asset" && !STATUSES.contains(&status) {
                return Err("非法状态".into());
            }
            if let Some(tags) = data.get("tags").and_then(|x| x.as_arr()) {
                if tags.len() > 20 || tags.iter().any(|t| t.as_str().is_none()) {
                    return Err("标签必须是字符串数组且不超过 20 个".into());
                }
            }
            // 可选：创建时直接归属某个父物品（附属子物品）
            let parent_id = data
                .get("parent_id")
                .and_then(|x| x.as_i64())
                .unwrap_or(0)
                .max(0) as u64;
            let mut rel = data.str_or("rel", "").to_string();
            if parent_id != 0 {
                if kind != "asset" {
                    return Err("仅资产支持附属/组合关系".into());
                }
                if rel != "sub" && rel != "part" {
                    return Err("rel 必须是 sub 或 part".into());
                }
                match st.items.get(&parent_id) {
                    Some(p) if !p.deleted && p.kind == "asset" => {}
                    _ => return Err("父物品不存在或不是资产".into()),
                }
            } else {
                rel.clear();
            }
            set_field(&mut m, "parent_id", json::n(parent_id as f64));
            set_field(&mut m, "rel", json::s(&rel));
            set_field(&mut m, "id", json::n(id as f64));
            set_field(&mut m, "name", json::s(&name));
            set_field(&mut m, "kind", json::s(kind));
            set_field(&mut m, "status", json::s(if kind == "sku" { "" } else { status }));
            set_field(&mut m, "deleted", Value::Bool(false));
            set_field(&mut m, "created_ts", json::n(ts as f64));
            set_field(&mut m, "updated_ts", json::n(ts as f64));
            set_field(&mut m, "last_status_ts", json::n(ts as f64));
            let item = Item::from_json(&Value::Obj(m)).ok_or("内部错误：条目构造失败")?;
            if commit {
                st.items.insert(id, item);
                if id >= st.next_id {
                    st.next_id = id + 1;
                }
            }
            Ok(json::obj(vec![("id", json::n(id as f64))]))
        }
        "update" => {
            let item = st.items.get(&item_id).ok_or("条目不存在")?;
            if item.deleted {
                return Err("条目已删除".into());
            }
            let patch = ev.get("data").and_then(|x| x.as_obj()).ok_or("缺少 data")?;
            let mut v = item.to_json();
            let m = match &mut v {
                Value::Obj(m) => m,
                _ => unreachable!(),
            };
            for k in [
                "name", "sku_code", "group", "category", "unit", "acquired_at", "note",
            ] {
                if let Some(pv) = patch.get(k) {
                    let s = pv.as_str().ok_or(format!("{k} 必须是字符串"))?;
                    if k == "name" && (s.trim().is_empty() || s.chars().count() > 200) {
                        return Err("名称必填且不超过 200 字".into());
                    }
                    if k == "group" && s.chars().count() > 50 {
                        return Err("分组名称不超过 50 字".into());
                    }
                    set_field(m, k, json::s(s));
                }
            }
            for k in ["cost", "price"] {
                if let Some(pv) = patch.get(k) {
                    let x = pv.as_f64().ok_or(format!("{k} 必须是数字"))?;
                    if !x.is_finite() || x < 0.0 {
                        return Err("成本/售价必须是非负数".into());
                    }
                    set_field(m, k, json::n(x));
                }
            }
            if let Some(pv) = patch.get("low_stock") {
                let x = pv.as_i64().ok_or("low_stock 必须是整数")?;
                if x < 0 {
                    return Err("低库存阈值不能为负".into());
                }
                set_field(m, "low_stock", json::n(x as f64));
            }
            if let Some(pv) = patch.get("location_id") {
                let x = pv.as_i64().ok_or("location_id 必须是整数")? as u64;
                if x != 0 && !st.locations.contains_key(&x) {
                    return Err("位置不存在".into());
                }
                set_field(m, "location_id", json::n(x as f64));
            }
            if let Some(pv) = patch.get("tags") {
                let a = pv.as_arr().ok_or("tags 必须是数组")?;
                if a.len() > 20 || a.iter().any(|t| t.as_str().is_none()) {
                    return Err("标签必须是字符串数组且不超过 20 个".into());
                }
                set_field(m, "tags", pv.clone());
            }
            set_field(m, "updated_ts", json::n(ts as f64));
            let new_item = Item::from_json(&v).ok_or("内部错误：条目构造失败")?;
            if commit {
                st.items.insert(item_id, new_item);
            }
            Ok(json::obj(vec![("id", json::n(item_id as f64))]))
        }
        "delete" => {
            let item = st.items.get(&item_id).ok_or("条目不存在")?;
            if item.deleted {
                return Err("条目已删除".into());
            }
            if st.items.values().any(|x| !x.deleted && x.parent_id == item_id) {
                return Err("该条目下存在附属子物品或组成零件，请先解除关联或拆解".into());
            }
            if item.kind == "sku" && st.total_stock(item_id) > 0 {
                return Err("该商品仍有库存，请先出库或盘点清零".into());
            }
            if commit {
                if let Some(it) = st.items.get_mut(&item_id) {
                    it.deleted = true;
                    it.updated_ts = ts;
                }
            }
            Ok(json::obj(vec![("id", json::n(item_id as f64))]))
        }
        "status" => {
            let item = st.items.get(&item_id).ok_or("条目不存在")?;
            if item.deleted || item.kind != "asset" {
                return Err("仅资产支持状态流转".into());
            }
            let to = ev.str_or("to_status", "");
            if !STATUSES.contains(&to) {
                return Err("非法状态".into());
            }
            if commit {
                if let Some(it) = st.items.get_mut(&item_id) {
                    it.status = to.to_string();
                    it.last_status_ts = ts;
                    it.updated_ts = ts;
                }
            }
            Ok(json::obj(vec![("id", json::n(item_id as f64)), ("status", json::s(to))]))
        }
        "link" => {
            // item_id 为父物品，把 child_id 挂到父物品下（rel: sub 附属 / part 组成零件）
            let parent = st.items.get(&item_id).ok_or("父物品不存在")?;
            if parent.deleted || parent.kind != "asset" {
                return Err("父物品不存在或不是资产".into());
            }
            let child_id = ev.get("child_id").and_then(|x| x.as_i64()).ok_or("缺少 child_id")? as u64;
            if child_id == item_id {
                return Err("不能将条目关联到自身".into());
            }
            let rel = ev.str_or("rel", "");
            if rel != "sub" && rel != "part" {
                return Err("rel 必须是 sub 或 part".into());
            }
            let child = st.items.get(&child_id).ok_or("子物品不存在")?;
            if child.deleted || child.kind != "asset" {
                return Err("子物品不存在或不是资产".into());
            }
            if child.parent_id != 0 {
                return Err("该资产已有归属，请先解除原有关联".into());
            }
            // 防循环：沿父链向上，若遇到 child 则成环
            let mut cur = parent.parent_id;
            let mut guard = 0;
            while cur != 0 && guard < 1000 {
                if cur == child_id {
                    return Err("不能形成循环关联".into());
                }
                cur = st.items.get(&cur).map(|x| x.parent_id).unwrap_or(0);
                guard += 1;
            }
            if commit {
                if let Some(c) = st.items.get_mut(&child_id) {
                    c.parent_id = item_id;
                    c.rel = rel.to_string();
                    c.updated_ts = ts;
                }
            }
            Ok(json::obj(vec![
                ("item_id", json::n(item_id as f64)),
                ("child_id", json::n(child_id as f64)),
                ("rel", json::s(rel)),
            ]))
        }
        "unlink" => {
            let child_id = ev.get("child_id").and_then(|x| x.as_i64()).ok_or("缺少 child_id")? as u64;
            let child = st.items.get(&child_id).ok_or("子物品不存在")?;
            if child.deleted {
                return Err("子物品不存在".into());
            }
            if child.parent_id != item_id {
                return Err("关联不存在".into());
            }
            if commit {
                if let Some(c) = st.items.get_mut(&child_id) {
                    c.parent_id = 0;
                    c.rel.clear();
                    c.updated_ts = ts;
                }
            }
            Ok(json::obj(vec![
                ("item_id", json::n(item_id as f64)),
                ("child_id", json::n(child_id as f64)),
            ]))
        }
        "in" | "out" | "adjust" | "transfer" => {
            let item = st.items.get(&item_id).ok_or("条目不存在")?;
            if item.deleted || item.kind != "sku" {
                return Err("仅商品支持库存操作".into());
            }
            if !st.locations.contains_key(&loc) {
                return Err("位置不存在".into());
            }
            let cur = st.stock.get(&(item_id, loc)).copied().unwrap_or(0);
            let (new_qty, applied_delta) = match typ {
                "in" => {
                    if delta <= 0 {
                        return Err("入库数量必须为正".into());
                    }
                    (cur + delta, delta)
                }
                "out" => {
                    if delta <= 0 {
                        return Err("出库数量必须为正".into());
                    }
                    if cur < delta {
                        return Err(format!("库存不足：当前 {cur}，请求出库 {delta}"));
                    }
                    (cur - delta, -delta)
                }
                "adjust" => {
                    if delta < 0 {
                        return Err("盘点目标数量不能为负".into());
                    }
                    (delta, delta - cur)
                }
                _ => {
                    // transfer
                    if delta <= 0 {
                        return Err("移仓数量必须为正".into());
                    }
                    if !st.locations.contains_key(&to_loc) || to_loc == loc {
                        return Err("目标位置无效".into());
                    }
                    if cur < delta {
                        return Err(format!("库存不足：当前 {cur}，请求移仓 {delta}"));
                    }
                    (cur - delta, -delta)
                }
            };
            if commit {
                st.stock.insert((item_id, loc), new_qty);
                if typ == "transfer" {
                    let dst = st.stock.get(&(item_id, to_loc)).copied().unwrap_or(0);
                    st.stock.insert((item_id, to_loc), dst + delta);
                }
                if let Some(it) = st.items.get_mut(&item_id) {
                    it.updated_ts = ts;
                }
            }
            Ok(json::obj(vec![
                ("item_id", json::n(item_id as f64)),
                ("loc", json::n(loc as f64)),
                ("qty", json::n(new_qty as f64)),
                ("delta", json::n(applied_delta as f64)),
            ]))
        }
        "loc_create" => {
            let name = ev.str_or("name", "").trim().to_string();
            if name.is_empty() || name.chars().count() > 100 {
                return Err("位置名称必填且不超过 100 字".into());
            }
            if st.locations.values().any(|n| n == &name) {
                return Err("同名位置已存在".into());
            }
            let id = ev.get("id").and_then(|x| x.as_i64()).ok_or("缺少 id")? as u64;
            if commit {
                st.locations.insert(id, name.clone());
                if id >= st.next_loc_id {
                    st.next_loc_id = id + 1;
                }
            }
            Ok(json::obj(vec![("id", json::n(id as f64)), ("name", json::s(&name))]))
        }
        "loc_update" => {
            let id = ev.get("loc_id").and_then(|x| x.as_i64()).ok_or("缺少 loc_id")? as u64;
            let old = st.locations.get(&id).cloned().ok_or("位置不存在")?;
            let name = ev.str_or("name", "").trim().to_string();
            if name.is_empty() || name.chars().count() > 100 {
                return Err("位置名称必填且不超过 100 字".into());
            }
            if st.locations.iter().any(|(k, v)| *k != id && v == &name) {
                return Err("同名位置已存在".into());
            }
            if commit {
                st.locations.insert(id, name.clone());
            }
            Ok(json::obj(vec![
                ("id", json::n(id as f64)),
                ("name", json::s(&name)),
                ("old_name", json::s(&old)),
            ]))
        }
        "loc_delete" => {
            let id = ev.get("loc_id").and_then(|x| x.as_i64()).ok_or("缺少 loc_id")? as u64;
            let name = st.locations.get(&id).cloned().ok_or("位置不存在")?;
            if st.locations.len() <= 1 {
                return Err("至少保留一个存放位置".into());
            }
            let asset_used = st
                .items
                .values()
                .filter(|it| !it.deleted && it.kind == "asset" && it.location_id == id)
                .count();
            let stock_used = st.stock.iter().any(|((_, l), q)| *l == id && *q > 0);
            if asset_used > 0 || stock_used {
                return Err("该位置下仍有资产或库存，请先转移后再删除".into());
            }
            if commit {
                st.locations.remove(&id);
                st.stock.retain(|(_, l), _| *l != id);
            }
            Ok(json::obj(vec![("id", json::n(id as f64)), ("name", json::s(&name))]))
        }
        other => Err(format!("未知事件类型 {other}")),
    }
}

type Job = (Value, mpsc::Sender<Result<Value, String>>);

struct Inner {
    state: Arc<RwLock<State>>,
    tx: mpsc::Sender<Job>,
    dir: PathBuf,
}

#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

impl Store {
    /// 打开数据目录：加载快照 → 重放日志（幂等、截断损坏尾部）→ 启动写线程。
    pub fn open(dir: &Path) -> Result<Store, String> {
        fs::create_dir_all(dir).map_err(|e| format!("无法创建数据目录: {e}"))?;
        let snap_path = dir.join("state.json");
        let ledger_path = dir.join("ledger.jsonl");

        let mut st = if snap_path.exists() {
            let text = fs::read_to_string(&snap_path).map_err(|e| format!("读取快照失败: {e}"))?;
            let v = json::parse(&text).map_err(|e| format!("快照损坏: {e}"))?;
            State::load_snapshot(&v).ok_or("快照结构非法")?
        } else {
            State::fresh()
        };

        // 重放：seq <= 当前 state.seq 的事件跳过（幂等）；损坏行起截断。
        if ledger_path.exists() {
            let file = File::open(&ledger_path).map_err(|e| format!("打开日志失败: {e}"))?;
            let reader = BufReader::new(file);
            let mut good_bytes: u64 = 0;
            let mut corrupt = false;
            for line in reader.split(b'\n') {
                let line = match line {
                    Ok(l) => l,
                    Err(_) => {
                        corrupt = true;
                        break;
                    }
                };
                let len = line.len() as u64 + 1;
                let text = String::from_utf8_lossy(&line);
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    good_bytes += len;
                    continue;
                }
                match json::parse(trimmed) {
                    Ok(ev) => {
                        let seq = ev.get("seq").and_then(|x| x.as_i64()).unwrap_or(0) as u64;
                        if seq == 0 || seq <= st.seq {
                            good_bytes += len;
                            continue;
                        }
                        match apply_event(&mut st, &ev, true) {
                            Ok(_) => {
                                st.seq = seq;
                                good_bytes += len;
                            }
                            Err(e) => {
                                eprintln!("日志第 {seq} 条重放失败（{e}），自此截断");
                                corrupt = true;
                                break;
                            }
                        }
                    }
                    Err(_) => {
                        corrupt = true;
                        break;
                    }
                }
            }
            if corrupt {
                // 截断损坏尾部（可能是崩溃时的半行）
                let f = OpenOptions::new()
                    .write(true)
                    .open(&ledger_path)
                    .map_err(|e| format!("截断日志失败: {e}"))?;
                f.set_len(good_bytes).map_err(|e| format!("截断日志失败: {e}"))?;
                eprintln!("已恢复日志到偏移 {good_bytes}");
            }
        }

        let ledger = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&ledger_path)
            .map_err(|e| format!("打开日志失败: {e}"))?;

        let state = Arc::new(RwLock::new(st));
        let (tx, rx) = mpsc::channel::<Job>();
        {
            let state = Arc::clone(&state);
            let dir = dir.to_path_buf();
            std::thread::Builder::new()
                .name("store-writer".into())
                .spawn(move || writer_loop(state, rx, ledger, dir))
                .map_err(|e| format!("写线程启动失败: {e}"))?;
        }
        Ok(Store {
            inner: Arc::new(Inner {
                state,
                tx,
                dir: dir.to_path_buf(),
            }),
        })
    }

    pub fn read<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        let st = self.inner.state.read().unwrap();
        f(&st)
    }

    /// 只校验不落盘（CSV 导入预检）。create/loc_create 自动补临时 id。
    pub fn validate(&self, ev: &Value) -> Result<(), String> {
        let mut ev = ev.clone();
        let mut st = self.inner.state.write().unwrap();
        let typ = ev.str_or("type", "").to_string();
        if let Value::Obj(m) = &mut ev {
            if typ == "create" {
                m.insert("id".into(), json::n(st.next_id as f64));
            }
            if typ == "loc_create" {
                m.insert("id".into(), json::n(st.next_loc_id as f64));
            }
        }
        apply_event(&mut st, &ev, false).map(|_| ())
    }

    /// 提交一个变更事件（type + 业务字段），同步等待落盘结果。
    pub fn submit(&self, ev: Value) -> Result<Value, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.inner
            .tx
            .send((ev, reply_tx))
            .map_err(|_| "存储写线程已停止".to_string())?;
        reply_rx.recv().map_err(|_| "存储写线程无响应".to_string())?
    }

    /// 立即生成快照并（可选）用于测试。
    pub fn compact(&self) -> Result<(), String> {
        self.submit(json::obj(vec![("type", json::s("_compact"))]))
            .map(|_| ())
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.inner.dir.join("ledger.jsonl")
    }
    pub fn dir(&self) -> PathBuf {
        self.inner.dir.clone()
    }
}

fn writer_loop(
    state: Arc<RwLock<State>>,
    rx: mpsc::Receiver<Job>,
    mut ledger: File,
    dir: PathBuf,
) {
    let mut since_snapshot: u64 = 0;
    for (mut ev, reply) in rx {
        let result = process_event(&state, &mut ledger, &mut ev, &dir, &mut since_snapshot);
        let _ = reply.send(result);
    }
}

fn process_event(
    state: &Arc<RwLock<State>>,
    ledger: &mut File,
    ev: &mut Value,
    dir: &Path,
    since_snapshot: &mut u64,
) -> Result<Value, String> {
    let mut st = state.write().unwrap();
    let typ = ev.str_or("type", "").to_string();
    if typ == "_compact" {
        write_snapshot(&st, dir)?;
        *since_snapshot = 0;
        return Ok(json::obj(vec![("ok", Value::Bool(true))]));
    }
    // 先读取盘点目标数量（借用结束前不改写 ev）
    let adjust_target = if typ == "adjust" {
        Some(ev.get("qty").and_then(|x| x.as_i64()).ok_or("盘点缺少 qty")?)
    } else {
        None
    };
    // 位置改名：记录旧名，便于流水展示与重放确定性
    let loc_old_name = if typ == "loc_update" {
        ev.get("loc_id")
            .and_then(|x| x.as_i64())
            .and_then(|lid| st.locations.get(&(lid as u64)).cloned())
    } else {
        None
    };
    // 位置删除：记录被删除的位置名，便于流水展示
    let loc_del_name = if typ == "loc_delete" {
        ev.get("loc_id")
            .and_then(|x| x.as_i64())
            .and_then(|lid| st.locations.get(&(lid as u64)).cloned())
    } else {
        None
    };
    let m = match ev {
        Value::Obj(m) => m,
        _ => return Err("事件必须是对象".into()),
    };
    let seq = st.seq + 1;
    let ts = now_ts();
    set_field(m, "seq", json::n(seq as f64));
    set_field(m, "ts", json::n(ts as f64));
    if typ == "create" {
        set_field(m, "id", json::n(st.next_id as f64));
    }
    if typ == "loc_create" {
        set_field(m, "id", json::n(st.next_loc_id as f64));
    }
    if let Some(old) = loc_old_name {
        set_field(m, "old_name", json::s(&old));
    }
    if let Some(n) = loc_del_name {
        set_field(m, "name", json::s(&n));
    }
    if let Some(target) = adjust_target {
        // 盘点：以目标数量写入 delta，保证重放确定性
        set_field(m, "delta", json::n(target as f64));
    }
    // 先 dry 校验
    let result = apply_event(&mut st, ev, false)?;
    // 日志先行：append + flush 成功后才改内存
    let line = format!("{}\n", ev.to_json());
    ledger
        .write_all(line.as_bytes())
        .and_then(|_| ledger.flush())
        .map_err(|e| format!("日志写入失败: {e}"))?;
    apply_event(&mut st, ev, true).map_err(|e| format!("内部不一致: {e}"))?;
    st.seq = seq;
    *since_snapshot += 1;
    if *since_snapshot >= SNAPSHOT_EVERY {
        if let Err(e) = write_snapshot(&st, dir) {
            eprintln!("快照写入失败（不影响数据安全，日志仍在）: {e}");
        } else {
            *since_snapshot = 0;
        }
    }
    Ok(result)
}

fn write_snapshot(st: &State, dir: &Path) -> Result<(), String> {
    let tmp = dir.join("state.json.tmp");
    let final_path = dir.join("state.json");
    let mut f = File::create(&tmp).map_err(|e| format!("快照创建失败: {e}"))?;
    f.write_all(st.to_json().to_json().as_bytes())
        .and_then(|_| f.flush())
        .map_err(|e| format!("快照写入失败: {e}"))?;
    drop(f);
    fs::rename(&tmp, &final_path).map_err(|e| format!("快照替换失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join(format!("{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn create_asset(store: &Store, name: &str) -> u64 {
        let r = store
            .submit(json::obj(vec![
                ("type", json::s("create")),
                ("data", json::obj(vec![("kind", json::s("asset")), ("name", json::s(name))])),
            ]))
            .unwrap();
        r.get("id").unwrap().as_i64().unwrap() as u64
    }

    fn create_sku(store: &Store, name: &str) -> u64 {
        let r = store
            .submit(json::obj(vec![
                ("type", json::s("create")),
                ("data", json::obj(vec![("kind", json::s("sku")), ("name", json::s(name))])),
            ]))
            .unwrap();
        r.get("id").unwrap().as_i64().unwrap() as u64
    }

    #[test]
    fn crud_and_status() {
        let dir = test_dir("crud");
        let store = Store::open(&dir).unwrap();
        let id = create_asset(&store, "笔记本电脑");
        store
            .submit(json::obj(vec![
                ("type", json::s("update")),
                ("item_id", json::n(id as f64)),
                ("data", json::obj(vec![("cost", json::n(6999)), ("tags", Value::Arr(vec![json::s("工作")]))])),
            ]))
            .unwrap();
        store
            .submit(json::obj(vec![
                ("type", json::s("status")),
                ("item_id", json::n(id as f64)),
                ("to_status", json::s("借出")),
            ]))
            .unwrap();
        store.read(|st| {
            let it = &st.items[&id];
            assert_eq!(it.cost, 6999.0);
            assert_eq!(it.status, "借出");
            assert_eq!(it.tags, vec!["工作".to_string()]);
        });
        // 非法状态拒绝
        assert!(store
            .submit(json::obj(vec![
                ("type", json::s("status")),
                ("item_id", json::n(id as f64)),
                ("to_status", json::s("丢失")),
            ]))
            .is_err());
        store.submit(json::obj(vec![("type", json::s("delete")), ("item_id", json::n(id as f64))])).unwrap();
        store.read(|st| assert!(st.items[&id].deleted));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stock_rules() {
        let dir = test_dir("stock");
        let store = Store::open(&dir).unwrap();
        let id = create_sku(&store, "可乐 330ml");
        let op = |typ: &str, delta: i64| {
            store.submit(json::obj(vec![
                ("type", json::s(typ)),
                ("item_id", json::n(id as f64)),
                ("loc", json::n(1)),
                ("delta", json::n(delta as f64)),
            ]))
        };
        op("in", 100).unwrap();
        op("out", 30).unwrap();
        assert!(op("out", 1000).is_err(), "超库存出库必须拒绝");
        assert!(op("in", -5).is_err());
        store.read(|st| assert_eq!(st.stock[&(id, 1)], 70));
        // 移仓
        store.submit(json::obj(vec![("type", json::s("loc_create")), ("name", json::s("二号仓"))])).unwrap();
        store
            .submit(json::obj(vec![
                ("type", json::s("transfer")),
                ("item_id", json::n(id as f64)),
                ("loc", json::n(1)),
                ("to_loc", json::n(2)),
                ("delta", json::n(20)),
            ]))
            .unwrap();
        store.read(|st| {
            assert_eq!(st.stock[&(id, 1)], 50);
            assert_eq!(st.stock[&(id, 2)], 20);
        });
        // 盘点到 5
        store
            .submit(json::obj(vec![
                ("type", json::s("adjust")),
                ("item_id", json::n(id as f64)),
                ("loc", json::n(2)),
                ("qty", json::n(5)),
            ]))
            .unwrap();
        store.read(|st| assert_eq!(st.stock[&(id, 2)], 5));
        // 有库存不许删
        assert!(store.submit(json::obj(vec![("type", json::s("delete")), ("item_id", json::n(id as f64))])).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replay_after_reopen() {
        let dir = test_dir("replay");
        let id;
        {
            let store = Store::open(&dir).unwrap();
            id = create_asset(&store, "相机");
            let sku = create_sku(&store, "电池");
            store
                .submit(json::obj(vec![
                    ("type", json::s("in")),
                    ("item_id", json::n(sku as f64)),
                    ("loc", json::n(1)),
                    ("delta", json::n(8)),
                ]))
                .unwrap();
            store
                .submit(json::obj(vec![
                    ("type", json::s("adjust")),
                    ("item_id", json::n(sku as f64)),
                    ("loc", json::n(1)),
                    ("qty", json::n(6)),
                ]))
                .unwrap();
        } // drop Store → 写线程退出
        std::thread::sleep(std::time::Duration::from_millis(50));
        let store = Store::open(&dir).unwrap();
        store.read(|st| {
            assert_eq!(st.items[&id].name, "相机");
            assert_eq!(st.stock.values().sum::<i64>(), 6);
            assert_eq!(st.seq, 4);
        });
        // 重放后继续写，id 不冲突
        let id2 = create_asset(&store, "镜头");
        assert!(id2 > id);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncated_tail_recovery_and_seq_idempotent() {
        let dir = test_dir("trunc");
        {
            let store = Store::open(&dir).unwrap();
            create_asset(&store, "书桌");
            create_asset(&store, "椅子");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        let ledger = dir.join("ledger.jsonl");
        let full = fs::read_to_string(&ledger).unwrap();
        // 模拟崩溃：追加半行 + 重复最后一条完整事件（seq 幂等）
        let last_line = full.lines().last().unwrap().to_string();
        let mut broken = full.clone();
        broken.push_str(&last_line);
        broken.push('\n');
        broken.push_str("{\"seq\":3,\"type\":\"cre"); // 半行
        fs::write(&ledger, broken).unwrap();
        let store = Store::open(&dir).unwrap();
        store.read(|st| {
            assert_eq!(st.items.len(), 2, "重复事件不得重复应用");
            assert_eq!(st.seq, 2);
        });
        // 恢复后可继续写
        create_asset(&store, "台灯");
        store.read(|st| assert_eq!(st.items.len(), 3));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_and_replay_mix() {
        let dir = test_dir("snap");
        {
            let store = Store::open(&dir).unwrap();
            for i in 0..5 {
                create_asset(&store, &format!("资产{i}"));
            }
            store.compact().unwrap();
            create_asset(&store, "快照后新增");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        let store = Store::open(&dir).unwrap();
        store.read(|st| {
            assert_eq!(st.items.len(), 6);
            assert_eq!(st.seq, 6);
        });
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_write_leaves_no_trace() {
        let dir = test_dir("notrace");
        let store = Store::open(&dir).unwrap();
        let id = create_sku(&store, "矿泉水");
        assert!(store
            .submit(json::obj(vec![
                ("type", json::s("out")),
                ("item_id", json::n(id as f64)),
                ("loc", json::n(1)),
                ("delta", json::n(1)),
            ]))
            .is_err());
        let ledger = fs::read_to_string(dir.join("ledger.jsonl")).unwrap();
        assert_eq!(ledger.lines().count(), 1, "失败操作不得写日志");
        store.read(|st| assert_eq!(st.seq, 1));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn link_unlink_and_composite_rules() {
        let dir = test_dir("link");
        let store = Store::open(&dir).unwrap();
        let laptop = create_asset(&store, "笔记本");
        let ram = create_asset(&store, "内存条");
        let ssd = create_asset(&store, "固态硬盘");
        let sku = create_sku(&store, "鼠标");
        // 关联为附属子物品
        store
            .submit(json::obj(vec![
                ("type", json::s("link")),
                ("item_id", json::n(laptop as f64)),
                ("child_id", json::n(ram as f64)),
                ("rel", json::s("sub")),
            ]))
            .unwrap();
        // 重复归属拒绝：一个条目只能归属一个父物品
        assert!(store
            .submit(json::obj(vec![
                ("type", json::s("link")),
                ("item_id", json::n(ssd as f64)),
                ("child_id", json::n(ram as f64)),
                ("rel", json::s("sub")),
            ]))
            .is_err());
        // 循环引用拒绝
        assert!(store
            .submit(json::obj(vec![
                ("type", json::s("link")),
                ("item_id", json::n(ram as f64)),
                ("child_id", json::n(laptop as f64)),
                ("rel", json::s("sub")),
            ]))
            .is_err());
        // 商品不参与关联
        assert!(store
            .submit(json::obj(vec![
                ("type", json::s("link")),
                ("item_id", json::n(laptop as f64)),
                ("child_id", json::n(sku as f64)),
                ("rel", json::s("sub")),
            ]))
            .is_err());
        // 组成零件
        store
            .submit(json::obj(vec![
                ("type", json::s("link")),
                ("item_id", json::n(laptop as f64)),
                ("child_id", json::n(ssd as f64)),
                ("rel", json::s("part")),
            ]))
            .unwrap();
        // 已并入的零件同样可以流转状态；有子项不可删除
        store
            .submit(json::obj(vec![
                ("type", json::s("status")),
                ("item_id", json::n(ssd as f64)),
                ("to_status", json::s("闲置")),
            ]))
            .unwrap();
        assert!(store
            .submit(json::obj(vec![("type", json::s("delete")), ("item_id", json::n(laptop as f64))]))
            .is_err());
        store.read(|st| {
            assert_eq!(st.items[&ram].parent_id, laptop);
            assert_eq!(st.items[&ram].rel, "sub");
            assert_eq!(st.items[&ssd].parent_id, laptop);
            assert_eq!(st.items[&ssd].rel, "part");
            assert_eq!(st.items[&ssd].status, "闲置");
        });
        // 解除与拆解
        store
            .submit(json::obj(vec![
                ("type", json::s("unlink")),
                ("item_id", json::n(laptop as f64)),
                ("child_id", json::n(ram as f64)),
            ]))
            .unwrap();
        assert!(store
            .submit(json::obj(vec![
                ("type", json::s("unlink")),
                ("item_id", json::n(laptop as f64)),
                ("child_id", json::n(ram as f64)),
            ]))
            .is_err());
        store.read(|st| {
            assert_eq!(st.items[&ram].parent_id, 0);
            assert!(st.items[&ram].rel.is_empty());
        });
        // 压缩快照后重开，关系保留
        store.compact().unwrap();
        drop(store);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let store = Store::open(&dir).unwrap();
        store.read(|st| {
            assert_eq!(st.items[&ssd].parent_id, laptop);
            assert_eq!(st.items[&ssd].rel, "part");
        });
        let _ = fs::remove_dir_all(&dir);
    }
}
