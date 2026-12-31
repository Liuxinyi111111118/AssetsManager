//! 位置管理、流水查询与预警路由。

use super::{err400, ok, parse_body, submit_result};
use crate::http::{Request, Response};
use crate::json::{self, Value};
use crate::store::{now_ts, Store};
use std::collections::BTreeMap;

const DAY: i64 = 86400;
const IDLE_DAYS_DEFAULT: i64 = 30;

pub(super) fn list_locations(store: &Store) -> Response {
    store.read(|st| {
        let mut locs: Vec<(&u64, &String)> = st.locations.iter().collect();
        locs.sort_by_key(|(id, _)| **id);
        let arr: Vec<Value> = locs
            .iter()
            .map(|(id, name)| json::obj(vec![("id", json::n(**id as f64)), ("name", json::s(name))]))
            .collect();
        ok(json::obj(vec![("locations", Value::Arr(arr))]))
    })
}

pub(super) fn create_location(store: &Store, req: &Request) -> Response {
    let body = match parse_body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("loc_create")),
        ("name", json::s(body.str_or("name", ""))),
        ("operator", json::s(body.str_or("operator", ""))),
    ])))
}

pub(super) fn rename_location(store: &Store, req: &Request, id: u64) -> Response {
    let body = match parse_body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("loc_update")),
        ("loc_id", json::n(id as f64)),
        ("name", json::s(body.str_or("name", ""))),
        ("operator", json::s(body.str_or("operator", ""))),
    ])))
}

pub(super) fn delete_location(store: &Store, req: &Request, id: u64) -> Response {
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("loc_delete")),
        ("loc_id", json::n(id as f64)),
        ("operator", json::s(req.q("operator").unwrap_or(""))),
    ])))
}

/// 流水查询：直接读磁盘日志（流水不进内存），倒序分页。
pub(super) fn list_ledger(store: &Store, req: &Request) -> Response {
    let page: usize = req.q("page").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
    let page_size: usize = req
        .q("page_size")
        .and_then(|s| s.parse().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let item_id: Option<i64> = req.q("item_id").and_then(|s| s.parse().ok());
    let typ = req.q("type").unwrap_or("");
    let from: i64 = req.q("from").and_then(|s| s.parse().ok()).unwrap_or(0);
    let to: i64 = req.q("to").and_then(|s| s.parse().ok()).unwrap_or(i64::MAX);

    let text = match std::fs::read_to_string(store.ledger_path()) {
        Ok(t) => t,
        Err(e) => return err400(&format!("读取流水失败: {e}")),
    };
    let names: BTreeMap<u64, String> = store.read(|st| {
        st.items.iter().map(|(id, it)| (*id, it.name.clone())).collect()
    });
    let mut events: Vec<Value> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let ev = match json::parse(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let ts = ev.get("ts").and_then(|x| x.as_i64()).unwrap_or(0);
        if ts < from || ts > to {
            continue;
        }
        // 创建事件的条目 ID 存在 "id" 字段，其余事件在 "item_id"
        let iid = ev
            .get("item_id")
            .or_else(|| if ev.str_or("type", "") == "create" { ev.get("id") } else { None })
            .and_then(|x| x.as_i64())
            .unwrap_or(-1);
        if let Some(id) = item_id {
            if iid != id {
                continue;
            }
        }
        if !typ.is_empty() && ev.str_or("type", "") != typ {
            continue;
        }
        let mut v = ev.clone();
        if let Value::Obj(m) = &mut v {
            let name = if iid >= 0 {
                names.get(&(iid as u64)).map(|s| s.as_str()).unwrap_or("")
            } else {
                ""
            };
            m.insert("item_name".into(), json::s(name));
            let child_name = ev
                .get("child_id")
                .and_then(|x| x.as_i64())
                .and_then(|cid| names.get(&(cid as u64)))
                .map(|s| s.as_str())
                .unwrap_or("");
            m.insert("child_name".into(), json::s(child_name));
        }
        events.push(v);
    }
    events.reverse();
    let total = events.len();
    let page_items: Vec<Value> = events.into_iter().skip((page - 1) * page_size).take(page_size).collect();
    ok(json::obj(vec![
        ("total", json::n(total as f64)),
        ("page", json::n(page as f64)),
        ("events", Value::Arr(page_items)),
    ]))
}

/// 预警：低库存商品 + 闲置超过 N 天的资产。
pub(super) fn alerts(store: &Store, req: &Request) -> Response {
    let idle_days: i64 = req
        .q("idle_days")
        .and_then(|s| s.parse().ok())
        .unwrap_or(IDLE_DAYS_DEFAULT)
        .max(1);
    let now = now_ts();
    store.read(|st| {
        let mut low: Vec<Value> = Vec::new();
        let mut idle: Vec<Value> = Vec::new();
        for it in st.items.values() {
            if it.deleted {
                continue;
            }
            // 已并入组合的零件不再独立预警
            if it.rel == "part" {
                continue;
            }
            if it.kind == "sku" && it.low_stock > 0 {
                let total: i64 = st.stock.iter().filter(|((i, _), _)| *i == it.id).map(|(_, q)| *q).sum();
                if total <= it.low_stock {
                    low.push(json::obj(vec![
                        ("id", json::n(it.id as f64)),
                        ("name", json::s(&it.name)),
                        ("sku_code", json::s(&it.sku_code)),
                        ("total_stock", json::n(total as f64)),
                        ("low_stock", json::n(it.low_stock as f64)),
                    ]));
                }
            }
            if it.kind == "asset" && it.status == "闲置" {
                let days = (now - it.last_status_ts) / DAY;
                if days >= idle_days {
                    idle.push(json::obj(vec![
                        ("id", json::n(it.id as f64)),
                        ("name", json::s(&it.name)),
                        ("category", json::s(&it.category)),
                        ("idle_days", json::n(days as f64)),
                        ("tags", Value::Arr(it.tags.iter().map(|t| json::s(t)).collect())),
                    ]));
                }
            }
        }
        low.sort_by(|a, b| a.str_or("name", "").cmp(b.str_or("name", "")));
        idle.sort_by(|a, b| {
            b.get("idle_days").and_then(|x| x.as_i64()).unwrap_or(0)
                .cmp(&a.get("idle_days").and_then(|x| x.as_i64()).unwrap_or(0))
        });
        ok(json::obj(vec![
            ("low_stock", Value::Arr(low)),
            ("idle_assets", Value::Arr(idle)),
            ("idle_days_threshold", json::n(idle_days as f64)),
        ]))
    })
}
