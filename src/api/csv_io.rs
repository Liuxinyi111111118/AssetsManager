//! CSV 导出与导入路由：支持 dry_run 预检、逐行报错与整体原子导入。

use super::{err400, ok};
use crate::http::{Request, Response};
use crate::json::{self, Value};
use crate::store::{Item, Store};

const CSV_HEADER: [&str; 14] = [
    "kind", "name", "sku_code", "group", "category", "unit", "cost", "price",
    "low_stock", "status", "location", "acquired_at", "note", "qty",
];

/// 导出全部未删除条目为 CSV（UTF-8 BOM，Excel 直接打开）。
pub(super) fn export_csv(store: &Store, req: &Request) -> Response {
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
pub(super) fn import_csv(store: &Store, req: &Request) -> Response {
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
