//! REST 业务路由。写操作一律经 Store::submit（单写线程落盘）。
//! 列表强制分页（默认 50/页，上限 200），防止大响应拖垮内存。

use crate::http::{Request, Response};
use crate::json::{self, Value};
use crate::store::{now_ts, Item, State, Store, STATUSES};
use std::collections::{BTreeMap, HashMap, HashSet};

const DAY: i64 = 86400;
const IDLE_DAYS_DEFAULT: i64 = 30;

pub fn route(store: &Store, req: &Request) -> Response {
    let path = req.path.as_str();
    let method = req.method.as_str();

    if path == "/api/health" && method == "GET" {
        return ok(json::obj(vec![("ok", Value::Bool(true))]));
    }
    if path == "/api/items" {
        return match method {
            "GET" => list_items(store, req),
            "POST" => create_item(store, req),
            _ => err405(),
        };
    }
    if let Some(rest) = path.strip_prefix("/api/items/") {
        let (id_str, action) = match rest.split_once('/') {
            Some((i, a)) => (i, Some(a)),
            None => (rest, None),
        };
        let id: u64 = match id_str.parse() {
            Ok(v) if v > 0 => v,
            _ => return err400("非法 ID"),
        };
        return match (method, action) {
            ("GET", None) => get_item(store, id),
            ("PUT", None) => update_item(store, req, id),
            ("DELETE", None) => delete_item(store, req, id),
            ("POST", Some("status")) => change_status(store, req, id),
            ("POST", Some("links")) => link_item(store, req, id),
            ("DELETE", Some(a)) if a.starts_with("links/") => {
                let child_id: u64 = match a["links/".len()..].parse() {
                    Ok(v) if v > 0 => v,
                    _ => return err400("非法子物品 ID"),
                };
                unlink_item(store, req, id, child_id)
            }
            _ => err404(),
        };
    }
    if path == "/api/locations" {
        return match method {
            "GET" => list_locations(store),
            "POST" => create_location(store, req),
            _ => err405(),
        };
    }
    if let Some(a) = path.strip_prefix("/api/locations/") {
        let id: u64 = match a.parse() {
            Ok(v) if v > 0 => v,
            _ => return err400("非法位置 ID"),
        };
        return match method {
            "PUT" => rename_location(store, req, id),
            "DELETE" => delete_location(store, req, id),
            _ => err405(),
        };
    }
    if path == "/api/ledger" && method == "GET" {
        return list_ledger(store, req);
    }
    if path == "/api/alerts" && method == "GET" {
        return alerts(store, req);
    }
    if path == "/api/stats" && method == "GET" {
        return stats(store);
    }
    if path == "/api/tree" && method == "GET" {
        return asset_tree(store);
    }
    if let Some(op) = path.strip_prefix("/api/stock/") {
        if method != "POST" {
            return err405();
        }
        return match op {
            "in" | "out" | "adjust" | "transfer" => stock_op(store, req, op),
            _ => err404(),
        };
    }
    if path == "/api/export.csv" && method == "GET" {
        return export_csv(store, req);
    }
    if path == "/api/import.csv" && method == "POST" {
        return import_csv(store, req);
    }
    err404()
}

/// 库存操作：入库/出库/盘点/移仓。出库与移仓不得超库存（存储层强校验）。
fn stock_op(store: &Store, req: &Request, op: &str) -> Response {
    let body = match parse_body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let item_id = match body.get("item_id").and_then(|x| x.as_i64()) {
        Some(v) if v > 0 => v,
        _ => return err400("缺少 item_id"),
    };
    let mut fields = vec![
        ("type", json::s(op)),
        ("item_id", json::n(item_id as f64)),
        ("operator", json::s(body.str_or("operator", ""))),
        ("note", json::s(body.str_or("note", ""))),
    ];
    // loc 支持传位置 ID 或位置名称
    let loc_val = body.get("loc").cloned().unwrap_or(Value::Null);
    let loc_id: u64 = if let Some(id) = loc_val.as_i64() {
        id as u64
    } else if let Some(name) = loc_val.as_str() {
        match store.read(|st| st.locations.iter().find(|(_, n)| n.as_str() == name).map(|(id, _)| *id)) {
            Some(id) => id,
            None => return err400(&format!("位置不存在: {name}")),
        }
    } else {
        1 // 默认位置
    };
    fields.push(("loc", json::n(loc_id as f64)));
    if op == "adjust" {
        match body.get("qty").and_then(|x| x.as_i64()) {
            Some(q) if q >= 0 => fields.push(("qty", json::n(q as f64))),
            _ => return err400("盘点需要非负整数 qty"),
        }
    } else {
        match body.get("qty").and_then(|x| x.as_i64()) {
            Some(q) if q > 0 => fields.push(("delta", json::n(q as f64))),
            _ => return err400("需要正整数 qty"),
        }
    }
    if op == "transfer" {
        let to_val = body.get("to_loc").cloned().unwrap_or(Value::Null);
        let to_id: u64 = if let Some(id) = to_val.as_i64() {
            id as u64
        } else if let Some(name) = to_val.as_str() {
            match store.read(|st| st.locations.iter().find(|(_, n)| n.as_str() == name).map(|(id, _)| *id)) {
                Some(id) => id,
                None => return err400(&format!("目标位置不存在: {name}")),
            }
        } else {
            return err400("移仓需要 to_loc");
        };
        fields.push(("to_loc", json::n(to_id as f64)));
    }
    submit_result(store.submit(json::obj(fields)))
}

const CSV_HEADER: [&str; 14] = [
    "kind", "name", "sku_code", "group", "category", "unit", "cost", "price",
    "low_stock", "status", "location", "acquired_at", "note", "qty",
];

/// 导出全部未删除条目为 CSV（UTF-8 BOM，Excel 直接打开）。
fn export_csv(store: &Store, req: &Request) -> Response {
    let kind = req.q("kind").unwrap_or("");
    let rows: Vec<Vec<String>> = store.read(|st| {
        let mut items: Vec<&Item> = st
            .items
            .values()
            .filter(|it| !it.deleted && (kind.is_empty() || it.kind == kind))
            .collect();
        items.sort_by_key(|it| it.id);
        let mut rows = vec![CSV_HEADER.iter().map(|s| s.to_string()).collect::<Vec<_>>()];
        for it in items {
            let total: i64 = st.stock.iter().filter(|((i, _), _)| *i == it.id).map(|(_, q)| *q).sum();
            rows.push(vec![
                it.kind.clone(),
                it.name.clone(),
                it.sku_code.clone(),
                it.group.clone(),
                it.category.clone(),
                it.unit.clone(),
                format_num(it.cost),
                format_num(it.price),
                it.low_stock.to_string(),
                it.status.clone(),
                st.locations.get(&it.location_id).cloned().unwrap_or_default(),
                it.acquired_at.clone(),
                it.note.clone(),
                if it.kind == "sku" { total.to_string() } else { String::new() },
            ]);
        }
        rows
    });
    let text = crate::csv::generate(&rows);
    let mut resp = Response::new(200, "text/csv; charset=utf-8", text.into_bytes());
    resp.extra_headers.push((
        "Content-Disposition".into(),
        "attachment; filename=\"assets_export.csv\"".into(),
    ));
    resp
}

fn format_num(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

/// 导入 CSV：dry_run=1 只校验不落盘；逐行报错，任何一行失败则整体不导入。
fn import_csv(store: &Store, req: &Request) -> Response {
    let dry = req.q("dry_run").map(|v| v == "1" || v == "true").unwrap_or(false);
    let text = match req.body_str() {
        Ok(t) => t,
        Err(e) => return err400(&e),
    };
    let rows = match crate::csv::parse(text) {
        Ok(r) => r,
        Err(e) => return err400(&format!("CSV 解析失败: {e}")),
    };
    if rows.is_empty() {
        return err400("CSV 为空");
    }
    if rows.len() > 10001 {
        return err400("单次导入不超过 10000 行");
    }
    let header: Vec<String> = rows[0].iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |name: &str| header.iter().position(|h| h == name);
    if col("name").is_none() {
        return err400("缺少必需列 name");
    }
    let get = |row: &[String], name: &str| -> String {
        col(name)
            .and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };

    // 第一遍：构造并校验全部事件（含建位置、建条目、初始入库）
    let mut events: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    let mut new_locs: Vec<String> = Vec::new();
    for (idx, row) in rows[1..].iter().enumerate() {
        let line_no = idx + 2;
        let name = get(row, "name");
        if name.is_empty() {
            errors.push(json::obj(vec![("line", json::n(line_no as f64)), ("error", json::s("name 为空"))]));
            continue;
        }
        let kind = {
            let k = get(row, "kind");
            if k.is_empty() { "asset".to_string() } else { k }
        };
        let mut data = vec![
            ("kind", json::s(&kind)),
            ("name", json::s(&name)),
            ("sku_code", json::s(&get(row, "sku_code"))),
            ("group", json::s(&get(row, "group"))),
            ("category", json::s(&get(row, "category"))),
            ("unit", {
                let u = get(row, "unit");
                json::s(if u.is_empty() { "件" } else { &u })
            }),
            ("acquired_at", json::s(&get(row, "acquired_at"))),
            ("note", json::s(&get(row, "note"))),
        ];
        data.push(("tags", Value::Arr(vec![])));
        let mut bad_row = false;
        for k in ["cost", "price"] {
            let s = get(row, k);
            if !s.is_empty() {
                match s.parse::<f64>() {
                    Ok(v) => data.push((k, json::n(v))),
                    Err(_) => {
                        errors.push(json::obj(vec![("line", json::n(line_no as f64)), ("error", json::s(&format!("{k} 不是数字: {s}")))]));
                        bad_row = true;
                    }
                }
            }
        }
        if bad_row {
            continue;
        }
        let low = get(row, "low_stock");
        if !low.is_empty() {
            match low.parse::<i64>() {
                Ok(v) => data.push(("low_stock", json::n(v as f64))),
                Err(_) => {
                    errors.push(json::obj(vec![("line", json::n(line_no as f64)), ("error", json::s(&format!("low_stock 不是整数: {low}")))]));
                    continue;
                }
            }
        }
        let status = get(row, "status");
        if !status.is_empty() && kind == "asset" {
            data.push(("status", json::s(&status)));
        }
        // 位置：不存在则准备创建
        let loc_name = get(row, "location");
        let mut need_loc: Option<String> = None;
        if !loc_name.is_empty() {
            let exists = store.read(|st| st.locations.values().any(|n| n == &loc_name))
                || new_locs.iter().any(|n| n == &loc_name);
            if !exists {
                need_loc = Some(loc_name.clone());
                new_locs.push(loc_name.clone());
            }
        }
        let create_ev = json::obj(vec![("type", json::s("create")), ("data", json::obj(data))]);
        if let Err(e) = store.validate(&create_ev) {
            errors.push(json::obj(vec![("line", json::n(line_no as f64)), ("error", json::s(&e))]));
            continue;
        }
        if let Some(l) = need_loc {
            events.push(json::obj(vec![("type", json::s("loc_create")), ("name", json::s(&l))]));
        }
        events.push(create_ev);
        // sku 初始库存
        if kind == "sku" {
            let qty_s = get(row, "qty");
            if !qty_s.is_empty() {
                match qty_s.parse::<i64>() {
                    Ok(q) if q > 0 => events.push(json::obj(vec![
                        ("type", json::s("_import_stock")),
                        ("row_name", json::s(&name)),
                        ("loc_name", json::s(&loc_name)),
                        ("qty", json::n(q as f64)),
                    ])),
                    Ok(_) => {}
                    Err(_) => errors.push(json::obj(vec![("line", json::n(line_no as f64)), ("error", json::s(&format!("qty 不是整数: {qty_s}")))])),
                }
            }
        }
    }
    if !errors.is_empty() {
        return Response::json(400, json::obj(vec![
            ("ok", Value::Bool(false)),
            ("dry_run", Value::Bool(dry)),
            ("errors", Value::Arr(errors)),
        ]).to_json());
    }
    if dry {
        return ok(json::obj(vec![
            ("ok", Value::Bool(true)),
            ("dry_run", Value::Bool(true)),
            ("rows", json::n((rows.len() - 1) as f64)),
        ]));
    }
    // 第二遍：顺序提交。_import_stock 需先解析出刚创建条目的真实 id。
    let mut imported = 0u64;
    let mut last_id: u64 = 0;
    let mut commit_errors: Vec<Value> = Vec::new();
    for ev in events {
        let typ = ev.str_or("type", "").to_string();
        let real_ev = if typ == "_import_stock" {
            let loc_name = ev.str_or("loc_name", "");
            let loc_id = if loc_name.is_empty() {
                1
            } else {
                store.read(|st| st.locations.iter().find(|(_, n)| n.as_str() == loc_name).map(|(id, _)| *id)).unwrap_or(1)
            };
            json::obj(vec![
                ("type", json::s("in")),
                ("item_id", json::n(last_id as f64)),
                ("loc", json::n(loc_id as f64)),
                ("delta", ev.get("qty").cloned().unwrap_or(json::n(0))),
                ("note", json::s("CSV 导入初始库存")),
            ])
        } else {
            ev
        };
        match store.submit(real_ev) {
            Ok(r) => {
                if typ == "create" {
                    last_id = r.get("id").and_then(|x| x.as_i64()).unwrap_or(0) as u64;
                    imported += 1;
                }
            }
            Err(e) => commit_errors.push(json::obj(vec![("error", json::s(&e))])),
        }
    }
    if !commit_errors.is_empty() {
        return Response::json(400, json::obj(vec![
            ("ok", Value::Bool(false)),
            ("imported", json::n(imported as f64)),
            ("errors", Value::Arr(commit_errors)),
        ]).to_json());
    }
    ok(json::obj(vec![
        ("ok", Value::Bool(true)),
        ("dry_run", Value::Bool(false)),
        ("imported", json::n(imported as f64)),
    ]))
}

fn ok(v: Value) -> Response {
    Response::json(200, v.to_json())
}
fn err400(msg: &str) -> Response {
    Response::json(400, json::obj(vec![("error", json::s(msg))]).to_json())
}
fn err404() -> Response {
    Response::json(404, json::obj(vec![("error", json::s("未找到"))]).to_json())
}
fn err405() -> Response {
    Response::json(405, json::obj(vec![("error", json::s("方法不允许"))]).to_json())
}
fn submit_result(r: Result<Value, String>) -> Response {
    match r {
        Ok(v) => ok(v),
        Err(e) => err400(&e),
    }
}
fn parse_body(req: &Request) -> Result<Value, Response> {
    let text = req.body_str().map_err(|e| err400(&e))?;
    json::parse(text).map_err(|e| err400(&format!("JSON 解析失败: {e}")))
}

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
fn asset_tree(store: &Store) -> Response {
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

fn list_items(store: &Store, req: &Request) -> Response {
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

fn create_item(store: &Store, req: &Request) -> Response {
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

fn get_item(store: &Store, id: u64) -> Response {
    store.read(|st| match st.items.get(&id) {
        Some(it) if !it.deleted => ok(item_view(st, it)),
        _ => err404(),
    })
}

fn update_item(store: &Store, req: &Request, id: u64) -> Response {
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

fn delete_item(store: &Store, req: &Request, id: u64) -> Response {
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("delete")),
        ("item_id", json::n(id as f64)),
        ("operator", json::s(req.q("operator").unwrap_or(""))),
    ])))
}

fn change_status(store: &Store, req: &Request, id: u64) -> Response {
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
fn link_item(store: &Store, req: &Request, id: u64) -> Response {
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
fn unlink_item(store: &Store, req: &Request, id: u64, child_id: u64) -> Response {
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("unlink")),
        ("item_id", json::n(id as f64)),
        ("child_id", json::n(child_id as f64)),
        ("operator", json::s(req.q("operator").unwrap_or(""))),
    ])))
}

fn list_locations(store: &Store) -> Response {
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

fn create_location(store: &Store, req: &Request) -> Response {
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

fn rename_location(store: &Store, req: &Request, id: u64) -> Response {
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

fn delete_location(store: &Store, req: &Request, id: u64) -> Response {
    submit_result(store.submit(json::obj(vec![
        ("type", json::s("loc_delete")),
        ("loc_id", json::n(id as f64)),
        ("operator", json::s(req.q("operator").unwrap_or(""))),
    ])))
}

/// 流水查询：直接读磁盘日志（流水不进内存），倒序分页。
fn list_ledger(store: &Store, req: &Request) -> Response {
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
fn alerts(store: &Store, req: &Request) -> Response {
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

/// 统计：总量/总值、状态分布、分类分布、标签分布（兴趣/工作流归组）、仓库库存。
fn stats(store: &Store) -> Response {
    store.read(|st| {
        let mut asset_count = 0u64;
        let mut sku_count = 0u64;
        let mut asset_value = 0f64;
        let mut stock_value = 0f64;
        let mut retail_value = 0f64;
        let mut status_dist: BTreeMap<String, u64> = BTreeMap::new();
        let mut status_value_dist: BTreeMap<String, f64> = BTreeMap::new();
        let mut category_dist: BTreeMap<String, (u64, f64)> = BTreeMap::new();
        let mut group_dist: BTreeMap<String, (u64, f64)> = BTreeMap::new();
        let mut tag_dist: BTreeMap<String, (u64, u64)> = BTreeMap::new(); // (总数, 闲置数)
        let mut in_use = 0u64;
        let mut composite_count = 0u64;
        let mut sub_count = 0u64;
        let mut part_parents: HashSet<u64> = HashSet::new();
        for it in st.items.values() {
            if it.deleted || it.parent_id == 0 {
                continue;
            }
            if it.rel == "part" {
                part_parents.insert(it.parent_id);
            } else if it.rel == "sub" {
                sub_count += 1;
            }
        }
        for it in st.items.values() {
            if it.deleted {
                continue;
            }
            // 组成零件已并入组合物品，不重复计入数量与价值
            if it.rel == "part" {
                continue;
            }
            let cat = if it.category.is_empty() { "未分类" } else { &it.category };
            let grp = if it.group.is_empty() { "未分组" } else { &it.group };
            if it.kind == "asset" {
                asset_count += 1;
                asset_value += it.cost;
                *status_dist.entry(it.status.clone()).or_insert(0) += 1;
                *status_value_dist.entry(it.status.clone()).or_insert(0.0) += it.cost;
                let e = category_dist.entry(cat.to_string()).or_insert((0, 0.0));
                e.0 += 1;
                e.1 += it.cost;
                let g = group_dist.entry(grp.to_string()).or_insert((0, 0.0));
                g.0 += 1;
                g.1 += it.cost;
                if it.status == "在用" {
                    in_use += 1;
                }
                if part_parents.contains(&it.id) {
                    composite_count += 1;
                }
                for t in &it.tags {
                    let e = tag_dist.entry(t.clone()).or_insert((0, 0));
                    e.0 += 1;
                    if it.status == "闲置" {
                        e.1 += 1;
                    }
                }
            } else {
                sku_count += 1;
                let total: i64 = st.stock.iter().filter(|((i, _), _)| *i == it.id).map(|(_, q)| *q).sum();
                stock_value += it.cost * total as f64;
                retail_value += it.price * total as f64;
                let e = category_dist.entry(cat.to_string()).or_insert((0, 0.0));
                e.0 += 1;
                e.1 += it.cost * total as f64;
                let g = group_dist.entry(grp.to_string()).or_insert((0, 0.0));
                g.0 += 1;
                g.1 += it.cost * total as f64;
            }
        }
        let loc_stats: Vec<Value> = {
            // 位置统计 = 该位置的资产件数 + 商品库存件数（组成零件已并入组合，不重复计数）
            let mut asset_by_loc: HashMap<u64, u64> = HashMap::new();
            for it in st.items.values() {
                if it.deleted || it.kind != "asset" || it.rel == "part" || it.location_id == 0 {
                    continue;
                }
                *asset_by_loc.entry(it.location_id).or_insert(0) += 1;
            }
            let mut locs: Vec<(&u64, &String)> = st.locations.iter().collect();
            locs.sort_by_key(|(id, _)| **id);
            locs
                .iter()
                .map(|(id, name)| {
                    let sku_qty: i64 = st.stock.iter().filter(|((_, l), _)| l == *id).map(|(_, q)| *q).sum();
                    let asset_cnt = *asset_by_loc.get(*id).unwrap_or(&0);
                    let total = asset_cnt + sku_qty.max(0) as u64;
                    json::obj(vec![
                        ("id", json::n(**id as f64)),
                        ("name", json::s(name)),
                        ("asset_count", json::n(asset_cnt as f64)),
                        ("sku_qty", json::n(sku_qty as f64)),
                        ("total_qty", json::n(total as f64)),
                    ])
                })
                .collect()
        };
        let util = if asset_count > 0 { in_use as f64 / asset_count as f64 } else { 0.0 };
        ok(json::obj(vec![
            ("asset_count", json::n(asset_count as f64)),
            ("sku_count", json::n(sku_count as f64)),
            ("asset_value", json::n(asset_value)),
            ("stock_cost_value", json::n(stock_value)),
            ("stock_retail_value", json::n(retail_value)),
            ("utilization", json::n(util)),
            ("composite_count", json::n(composite_count as f64)),
            ("sub_count", json::n(sub_count as f64)),
            ("status_dist", map_count_json(&status_dist)),
            ("status_value_dist", Value::Obj(
                status_value_dist.iter().map(|(k, v)| (k.clone(), json::n(*v))).collect(),
            )),
            ("category_dist", Value::Arr(
                category_dist.iter().map(|(k, (c, v))| {
                    json::obj(vec![("category", json::s(k)), ("count", json::n(*c as f64)), ("value", json::n(*v))])
                }).collect(),
            )),
            ("group_dist", Value::Arr(
                group_dist.iter().map(|(k, (c, v))| {
                    json::obj(vec![("group", json::s(k)), ("count", json::n(*c as f64)), ("value", json::n(*v))])
                }).collect(),
            )),
            ("tag_dist", Value::Arr(
                tag_dist.iter().map(|(k, (c, idle))| {
                    json::obj(vec![("tag", json::s(k)), ("count", json::n(*c as f64)), ("idle", json::n(*idle as f64))])
                }).collect(),
            )),
            ("locations", Value::Arr(loc_stats)),
        ]))
    })
}

fn map_count_json(m: &BTreeMap<String, u64>) -> Value {
    Value::Obj(m.iter().map(|(k, v)| (k.clone(), json::n(*v as f64))).collect())
}
