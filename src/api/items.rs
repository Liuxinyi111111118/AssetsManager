//! 条目路由：列表、详情、增删改、状态流转、关联 / 解除与资产树。

use super::{err400, err404, ok, parse_body, submit_result};
use crate::http::{Request, Response};
use crate::json::{self, Value};
use crate::store::{Item, State, Store, STATUSES};
use std::collections::HashMap;

fn item_view(st: &State, it: &Item) -> Value {
    let mut v = it.to_json();
    if let Value::Obj(m) = &mut v {
        if it.kind == "sku" {
            let stocks: Vec<Value> = st
                .stock
                .iter()
                .filter(|((i, _), q)| *i == it.id && **q != 0)
                .map(|((_, l), q)| {
                    json::obj(vec![
                        ("location_id", json::n(*l as f64)),
                        ("location", json::s(st.locations.get(l).map(|s| s.as_str()).unwrap_or(""))),
                        ("qty", json::n(*q as f64)),
                    ])
                })
                .collect();
            let total: i64 = st
                .stock
                .iter()
                .filter(|((i, _), _)| *i == it.id)
                .map(|(_, q)| *q)
                .sum();
            m.insert("stocks".into(), Value::Arr(stocks));
            m.insert("total_stock".into(), json::n(total as f64));
        }
        m.insert(
            "location".into(),
            json::s(st.locations.get(&it.location_id).map(|s| s.as_str()).unwrap_or("")),
        );
        // 归属父物品名称 + 附属子物品 / 组成零件列表
        let parent_name = if it.parent_id != 0 {
            st.items
                .get(&it.parent_id)
                .filter(|p| !p.deleted)
                .map(|p| p.name.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        m.insert("parent_name".into(), json::s(&parent_name));
        let mut kids: Vec<&Item> = st
            .items
            .values()
            .filter(|c| !c.deleted && c.parent_id == it.id && c.id != it.id)
            .collect();
        kids.sort_by_key(|c| c.id);
        let children: Vec<Value> = kids
            .iter()
            .map(|c| {
                json::obj(vec![
                    ("id", json::n(c.id as f64)),
                    ("name", json::s(&c.name)),
                    ("kind", json::s(&c.kind)),
                    ("category", json::s(&c.category)),
                    ("status", json::s(&c.status)),
                    ("cost", json::n(c.cost)),
                    ("rel", json::s(&c.rel)),
                ])
            })
            .collect();
        m.insert("children".into(), Value::Arr(children));
    }
    v
}

/// 资产树：返回全部未删除资产组成的分支结构（含附属子物品与组成零件，递归嵌套 children）。
/// 顶层 = 无归属（parent_id == 0）或父物品已不存在的资产，按最近更新排序。
pub(super) fn asset_tree(store: &Store) -> Response {
    store.read(|st| {
        let parent_ok = |it: &Item| -> bool {
            it.parent_id != 0
                && st
                    .items
                    .get(&it.parent_id)
                    .map(|p| !p.deleted && p.kind == "asset")
                    .unwrap_or(false)
        };
        let mut kids: HashMap<u64, Vec<&Item>> = HashMap::new();
        for it in st.items.values() {
            if it.deleted || !parent_ok(it) {
                continue;
            }
            kids.entry(it.parent_id).or_default().push(it);
        }
        for v in kids.values_mut() {
            v.sort_by_key(|c| c.id);
        }
        fn build(st: &State, it: &Item, kids: &HashMap<u64, Vec<&Item>>, depth: usize) -> Value {
            let mut v = item_view(st, it);
            let ch: &[&Item] = kids.get(&it.id).map(|x| x.as_slice()).unwrap_or(&[]);
            if depth < 32 {
                let arr: Vec<Value> = ch.iter().map(|c| build(st, c, kids, depth + 1)).collect();
                if let Value::Obj(m) = &mut v {
                    m.insert("children".into(), Value::Arr(arr));
                }
            }
            v
        }
        let mut roots: Vec<&Item> = st
            .items
            .values()
            .filter(|it| !it.deleted && it.kind == "asset" && !parent_ok(it))
            .collect();
        roots.sort_by(|a, b| b.updated_ts.cmp(&a.updated_ts).then(b.id.cmp(&a.id)));
        let arr: Vec<Value> = roots.iter().map(|it| build(st, it, &kids, 0)).collect();
        ok(json::obj(vec![("roots", Value::Arr(arr))]))
    })
}

pub(super) fn list_items(store: &Store, req: &Request) -> Response {
    let page: usize = req.q("page").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
    let page_size: usize = req
        .q("page_size")
        .and_then(|s| s.parse().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let kind = req.q("kind").unwrap_or("");
    let q = req.q("q").unwrap_or("").to_lowercase();
    let tag = req.q("tag").unwrap_or("");
    let status = req.q("status").unwrap_or("");
    let category = req.q("category").unwrap_or("");
    let group = req.q("group").unwrap_or("");
    let loc: Option<u64> = req.q("location").and_then(|s| s.parse().ok());

    store.read(|st| {
        let mut matched: Vec<&Item> = st
            .items
            .values()
            .filter(|it| {
                if it.deleted {
                    return false;
                }
                // 组成零件已并入组合物品，不再单独出现在台账列表
                if it.rel == "part" {
                    return false;
                }
                if !kind.is_empty() && it.kind != kind {
                    return false;
                }
                if !status.is_empty() && it.status != status {
                    return false;
                }
                if !category.is_empty() && it.category != category {
                    return false;
                }
                if !group.is_empty() && it.group != group {
                    return false;
                }
                if !tag.is_empty() && !it.tags.iter().any(|t| t == tag) {
                    return false;
                }
                if let Some(l) = loc {
                    if it.kind == "asset" && it.location_id != l {
                        return false;
                    }
                    if it.kind == "sku"
                        && !st.stock.iter().any(|((i, ll), qty)| *i == it.id && *ll == l && *qty > 0)
                    {
                        return false;
                    }
                }
                if !q.is_empty() {
                    let hay = format!("{} {} {} {} {}", it.name, it.sku_code, it.group, it.category, it.note).to_lowercase();
                    if !hay.contains(&q) {
                        return false;
                    }
                }
                true
            })
            .collect();
        matched.sort_by(|a, b| b.updated_ts.cmp(&a.updated_ts).then(b.id.cmp(&a.id)));
        let total = matched.len();
        let items: Vec<Value> = matched
            .iter()
            .skip((page - 1) * page_size)
            .take(page_size)
            .map(|it| item_view(st, it))
            .collect();
        ok(json::obj(vec![
            ("total", json::n(total as f64)),
            ("page", json::n(page as f64)),
            ("page_size", json::n(page_size as f64)),
            ("items", Value::Arr(items)),
        ]))
    })
}

pub(super) fn create_item(store: &Store, req: &Request) -> Response {
    let body = match parse_body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("create")),
        ("operator", json::s(body.str_or("operator", ""))),
        ("data", body),
    ])))
}

pub(super) fn get_item(store: &Store, id: u64) -> Response {
    store.read(|st| match st.items.get(&id) {
        Some(it) if !it.deleted => ok(item_view(st, it)),
        _ => err404(),
    })
}

pub(super) fn update_item(store: &Store, req: &Request, id: u64) -> Response {
    let body = match parse_body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("update")),
        ("item_id", json::n(id as f64)),
        ("operator", json::s(body.str_or("operator", ""))),
        ("data", body),
    ])))
}

pub(super) fn delete_item(store: &Store, req: &Request, id: u64) -> Response {
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("delete")),
        ("item_id", json::n(id as f64)),
        ("operator", json::s(req.q("operator").unwrap_or(""))),
    ])))
}

pub(super) fn change_status(store: &Store, req: &Request, id: u64) -> Response {
    let body = match parse_body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let to = body.str_or("to_status", "");
    if !STATUSES.contains(&to) {
        return err400("非法状态，可选：在用/闲置/借出/维修/报废");
    }
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("status")),
        ("item_id", json::n(id as f64)),
        ("to_status", json::s(to)),
        ("operator", json::s(body.str_or("operator", ""))),
        ("note", json::s(body.str_or("note", ""))),
    ])))
}

/// 建立附属/组合关系：父物品 = :id，body { child_id, rel: "sub"|"part", operator, note }。
pub(super) fn link_item(store: &Store, req: &Request, id: u64) -> Response {
    let body = match parse_body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let child_id = match body.get("child_id").and_then(|x| x.as_i64()) {
        Some(v) if v > 0 => v,
        _ => return err400("缺少 child_id"),
    };
    let rel = body.str_or("rel", "");
    if rel != "sub" && rel != "part" {
        return err400("rel 必须是 sub（附属子物品）或 part（组成零件）");
    }
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("link")),
        ("item_id", json::n(id as f64)),
        ("child_id", json::n(child_id as f64)),
        ("rel", json::s(rel)),
        ("operator", json::s(body.str_or("operator", ""))),
        ("note", json::s(body.str_or("note", ""))),
    ])))
}

/// 解除关联 / 拆解零件。
pub(super) fn unlink_item(store: &Store, req: &Request, id: u64, child_id: u64) -> Response {
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("unlink")),
        ("item_id", json::n(id as f64)),
        ("child_id", json::n(child_id as f64)),
        ("operator", json::s(req.q("operator").unwrap_or(""))),
    ])))
}
