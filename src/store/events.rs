//! 事件校验与应用：所有状态变更都经这里，dry 模式只校验不改状态。

use super::model::{Item, State, STATUSES};
use crate::json::{self, Map, Value};

pub(super) fn set_field(m: &mut Map, k: &str, v: Value) {
    m.insert(k.to_string(), v);
}

/// 校验并（commit 时）应用一个事件。dry 模式只校验不改状态。
/// 事件须已含 seq/ts/预分配 id/adjust 的 delta。
pub(super) fn apply_event(st: &mut State, ev: &Value, commit: bool) -> Result<Value, String> {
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
