//! 库存操作路由：入库 / 出库 / 盘点 / 移仓。

use super::{err400, parse_body, submit_result};
use crate::http::{Request, Response};
use crate::json::{self, Value};
use crate::store::Store;

/// 库存操作：入库/出库/盘点/移仓。出库与移仓不得超库存（存储层强校验）。
pub(super) fn stock_op(store: &Store, req: &Request, op: &str) -> Response {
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
