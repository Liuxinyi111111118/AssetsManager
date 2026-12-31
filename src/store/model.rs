//! 领域模型：条目（Item）、聚合状态（State）与快照序列化。

use crate::json::{self, Value};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub const STATUSES: [&str; 5] = ["在用", "闲置", "借出", "维修", "报废"];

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
    pub(super) fn from_json(v: &Value) -> Option<Item> {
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
    pub(super) fn fresh() -> State {
        let mut st = State {
            next_id: 1,
            next_loc_id: 2,
            ..Default::default()
        };
        st.locations.insert(1, "默认位置".to_string());
        st
    }
    pub(super) fn total_stock(&self, item_id: u64) -> i64 {
        self.stock
            .iter()
            .filter(|((i, _), _)| *i == item_id)
            .map(|(_, q)| *q)
            .sum()
    }
    pub(super) fn to_json(&self) -> Value {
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
    pub(super) fn load_snapshot(v: &Value) -> Option<State> {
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
