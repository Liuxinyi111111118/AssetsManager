//! REST 业务路由。写操作一律经 Store::submit（单写线程落盘）。
//! 列表强制分页（默认 50/页，上限 200），防止大响应拖垮内存。
//!
//! 子模块：items（条目/树/关联）、stock（库存操作）、csv_io（导入导出）、
//! meta（位置/流水/预警）、stats（统计聚合）。

mod csv_io;
mod items;
mod meta;
mod stats;
mod stock;

use crate::http::{Request, Response};
use crate::json::{self, Value};
use crate::store::Store;
use csv_io::{export_csv, import_csv};
use items::{
    asset_tree, change_status, create_item, delete_item, get_item, link_item, list_items,
    unlink_item, update_item,
};
use meta::{alerts, create_location, delete_location, list_ledger, list_locations, rename_location};
use stats::stats;
use stock::stock_op;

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
