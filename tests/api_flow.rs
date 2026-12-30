//! 业务接口全流程集成测试：真实 HTTP 往返。

use assets_manager::http::{self, Request, Response};
use assets_manager::json::{self, Value};
use assets_manager::store::Store;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::Duration;

fn test_dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-data")
        .join(format!("api_{}_{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn start(store: Store) -> (u16, mpsc::Sender<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    let handler = Arc::new(move |req: &Request| -> Response {
        if req.path.starts_with("/api/") {
            return assets_manager::api::route(&store, req);
        }
        Response::text(404, "未找到")
    });
    std::thread::spawn(move || {
        let _ = http::serve(listener, handler, Some(rx));
    });
    (port, tx)
}

fn call(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body = body.unwrap_or("");
    let raw = format!(
        "{method} {path} HTTP/1.1\r\nHost: t\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(raw.as_bytes()).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    let text = String::from_utf8_lossy(&out);
    let status: u16 = text.split(' ').nth(1).unwrap().parse().unwrap();
    let json_text = text.split("\r\n\r\n").nth(1).unwrap_or("{}");
    let v = json::parse(json_text).unwrap_or(Value::Null);
    (status, v)
}

#[test]
fn asset_full_flow() {
    let dir = test_dir("flow");
    let store = Store::open(&dir).unwrap();
    let (port, stop) = start(store);

    // 创建资产
    let (st, v) = call(port, "POST", "/api/items", Some(
        r#"{"kind":"asset","name":"单反相机","category":"摄影","tags":["兴趣","摄影"],"cost":8500,"acquired_at":"2025-06-01","operator":"张三"}"#,
    ));
    assert_eq!(st, 200, "create: {v:?}");
    let id = v.get("id").unwrap().as_i64().unwrap();

    // 详情
    let (st, v) = call(port, "GET", &format!("/api/items/{id}"), None);
    assert_eq!(st, 200);
    assert_eq!(v.str_or("name", ""), "单反相机");
    assert_eq!(v.str_or("status", ""), "在用");

    // 更新
    let (st, _) = call(port, "PUT", &format!("/api/items/{id}"), Some(r#"{"note":"配 24-70 镜头","cost":9200}"#));
    assert_eq!(st, 200);

    // 状态流转：在用 → 闲置
    let (st, _) = call(port, "POST", &format!("/api/items/{id}/status"), Some(r#"{"to_status":"闲置","operator":"张三"}"#));
    assert_eq!(st, 200);
    // 非法状态拒绝
    let (st, _) = call(port, "POST", &format!("/api/items/{id}/status"), Some(r#"{"to_status":"丢了"}"#));
    assert_eq!(st, 400);

    // 列表过滤 + 分页
    let (st, v) = call(port, "GET", "/api/items?kind=asset&status=%E9%97%B2%E7%BD%AE&page=1&page_size=10", None);
    assert_eq!(st, 200);
    assert_eq!(v.get("total").unwrap().as_i64(), Some(1));
    let (st, v) = call(port, "GET", "/api/items?q=%E7%9B%B8%E6%9C%BA", None);
    assert_eq!(st, 200);
    assert_eq!(v.get("total").unwrap().as_i64(), Some(1));

    // 位置
    let (st, v) = call(port, "POST", "/api/locations", Some(r#"{"name":"书房"}"#));
    assert_eq!(st, 200);
    let loc_id = v.get("id").unwrap().as_i64().unwrap();
    let (st, v) = call(port, "GET", "/api/locations", None);
    assert_eq!(st, 200);
    assert!(v.get("locations").unwrap().as_arr().unwrap().len() >= 2);
    // 同名拒绝
    let (st, _) = call(port, "POST", "/api/locations", Some(r#"{"name":"书房"}"#));
    assert_eq!(st, 400);
    // 移动资产到书房
    let (st, _) = call(port, "PUT", &format!("/api/items/{id}"), Some(&format!(r#"{{"location_id":{loc_id}}}"#)));
    assert_eq!(st, 200);

    // 统计
    let (st, v) = call(port, "GET", "/api/stats", None);
    assert_eq!(st, 200);
    assert_eq!(v.get("asset_count").unwrap().as_i64(), Some(1));
    assert_eq!(v.get("asset_value").unwrap().as_f64(), Some(9200.0));
    assert_eq!(v.get("utilization").unwrap().as_f64(), Some(0.0)); // 唯一资产闲置

    // 预警（闲置 0 天阈值即命中）
    let (st, v) = call(port, "GET", "/api/alerts?idle_days=1", None);
    assert_eq!(st, 200);
    // 刚置闲置不足 1 天，不应命中；阈值语义按天取整
    assert_eq!(v.get("idle_assets").unwrap().as_arr().unwrap().len(), 0);

    // 流水
    let (st, v) = call(port, "GET", &format!("/api/ledger?item_id={id}"), None);
    assert_eq!(st, 200);
    let events = v.get("events").unwrap().as_arr().unwrap();
    assert!(events.len() >= 4, "events: {}", events.len());
    assert_eq!(events[0].str_or("type", ""), "update"); // 最新在前
    assert_eq!(events[0].str_or("item_name", ""), "单反相机");

    // 删除 + 404
    let (st, _) = call(port, "DELETE", &format!("/api/items/{id}?operator=张三"), None);
    assert_eq!(st, 200);
    let (st, _) = call(port, "GET", &format!("/api/items/{id}"), None);
    assert_eq!(st, 404);
    let (st, v) = call(port, "GET", "/api/items", None);
    assert_eq!(st, 200);
    assert_eq!(v.get("total").unwrap().as_i64(), Some(0));

    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_input_rejected_without_crash() {
    let dir = test_dir("bad");
    let store = Store::open(&dir).unwrap();
    let (port, stop) = start(store);
    // 非法 JSON
    let (st, _) = call(port, "POST", "/api/items", Some("{broken"));
    assert_eq!(st, 400);
    // 缺名称
    let (st, _) = call(port, "POST", "/api/items", Some(r#"{"kind":"asset"}"#));
    assert_eq!(st, 400);
    // 非法 kind
    let (st, _) = call(port, "POST", "/api/items", Some(r#"{"kind":"x","name":"a"}"#));
    assert_eq!(st, 400);
    // 负成本
    let (st, _) = call(port, "POST", "/api/items", Some(r#"{"kind":"asset","name":"a","cost":-1}"#));
    assert_eq!(st, 400);
    // 不存在条目
    let (st, _) = call(port, "PUT", "/api/items/999", Some(r#"{"name":"x"}"#));
    assert_eq!(st, 400);
    // 非法 ID
    let (st, _) = call(port, "GET", "/api/items/abc", None);
    assert_eq!(st, 400);
    // 服务仍健康
    let (st, v) = call(port, "GET", "/api/health", None);
    assert_eq!(st, 200);
    assert_eq!(v.get("ok").unwrap().as_bool(), Some(true));
    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn group_and_category_are_independent() {
    let dir = test_dir("groupcat");
    let store = Store::open(&dir).unwrap();
    let (port, stop) = start(store);
    let (_, a) = call(port, "POST", "/api/items", Some(r#"{"kind":"asset","name":"笔记本","group":"工作设备","category":"电脑","cost":6000}"#));
    let aid = a.get("id").unwrap().as_i64().unwrap() as u64;
    call(port, "POST", "/api/items", Some(r#"{"kind":"asset","name":"工作手机","group":"工作设备","category":"手机","cost":3000}"#));
    // 同一分组可跨分类
    let (_, v) = call(port, "GET", "/api/stats", None);
    let gd = v.get("group_dist").unwrap().as_arr().unwrap();
    let work = gd.iter().find(|g| g.str_or("group", "") == "工作设备").expect("工作设备 group");
    assert_eq!(work.get("count").unwrap().as_i64(), Some(2));
    assert_eq!(work.get("value").unwrap().as_f64(), Some(9000.0));
    let cd = v.get("category_dist").unwrap().as_arr().unwrap();
    assert!(cd.iter().any(|c| c.str_or("category", "") == "电脑"));
    assert!(cd.iter().any(|c| c.str_or("category", "") == "手机"));
    // 状态价值分布：两件均为默认「在用」，合计 9000
    let svd = v.get("status_value_dist").unwrap();
    assert_eq!(svd.get("在用").and_then(|x| x.as_f64()), Some(9000.0));
    // 按分组筛选
    let (_, v) = call(port, "GET", "/api/items?group=%E5%B7%A5%E4%BD%9C%E8%AE%BE%E5%A4%87", None);
    assert_eq!(v.get("total").unwrap().as_i64(), Some(2));
    // 修改分组与分类互不影响
    let (st, _) = call(port, "PUT", &format!("/api/items/{aid}"), Some(r#"{"group":"家庭","category":"电脑"}"#));
    assert_eq!(st, 200);
    let (_, it) = call(port, "GET", &format!("/api/items/{aid}"), None);
    assert_eq!(it.str_or("group", ""), "家庭");
    assert_eq!(it.str_or("category", ""), "电脑");
    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn location_rename_and_delete_flow() {
    let dir = test_dir("locops");
    let store = Store::open(&dir).unwrap();
    let (port, stop) = start(store);
    // 创建
    let (_, v) = call(port, "POST", "/api/locations", Some(r#"{"name":"书房"}"#));
    let loc = v.get("id").unwrap().as_i64().unwrap() as u64;
    // 改名
    let (st, _) = call(port, "PUT", &format!("/api/locations/{loc}"), Some(r#"{"name":"主卧书房"}"#));
    assert_eq!(st, 200);
    let (_, v) = call(port, "GET", "/api/locations", None);
    assert!(v.get("locations").unwrap().as_arr().unwrap().iter().any(|l| l.str_or("name", "") == "主卧书房"));
    // 与已有位置重名被拒绝
    let (st, _) = call(port, "PUT", &format!("/api/locations/{loc}"), Some(r#"{"name":"默认位置"}"#));
    assert_eq!(st, 400);
    // 有资产的位置不可删
    let (_, v) = call(port, "POST", "/api/items", Some(&format!(r#"{{"kind":"asset","name":"台灯","cost":99,"location_id":{loc}}}"#)));
    let item = v.get("id").unwrap().as_i64().unwrap() as u64;
    let (st, _) = call(port, "DELETE", &format!("/api/locations/{loc}"), None);
    assert_eq!(st, 400);
    // 资产转走后可删
    let (st, _) = call(port, "PUT", &format!("/api/items/{item}"), Some(r#"{"location_id":1}"#));
    assert_eq!(st, 200);
    let (st, _) = call(port, "DELETE", &format!("/api/locations/{loc}"), None);
    assert_eq!(st, 200);
    let (_, v) = call(port, "GET", "/api/locations", None);
    assert!(!v.get("locations").unwrap().as_arr().unwrap().iter().any(|l| l.str_or("name", "") == "主卧书房"));
    // 至少保留一个位置
    let (st, _) = call(port, "DELETE", "/api/locations/1", None);
    assert_eq!(st, 400);
    // 流水记录改名与删除
    let (_, v) = call(port, "GET", "/api/ledger?page_size=20", None);
    let evs = v.get("events").unwrap().as_arr().unwrap();
    assert!(evs.iter().any(|e| e.str_or("type", "") == "loc_update" && e.str_or("old_name", "") == "书房" && e.str_or("name", "") == "主卧书房"));
    assert!(evs.iter().any(|e| e.str_or("type", "") == "loc_delete" && e.str_or("name", "") == "主卧书房"));
    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn location_stats_include_assets() {
    let dir = test_dir("locstats");
    let store = Store::open(&dir).unwrap();
    let (port, stop) = start(store);

    let (_, v) = call(port, "POST", "/api/locations", Some(r#"{"name":"书房"}"#));
    let loc = v.get("id").unwrap().as_i64().unwrap() as u64;
    // 资产放在书房
    call(port, "POST", "/api/items", Some(&format!(r#"{{"kind":"asset","name":"台灯","cost":199,"location_id":{loc}}}"#)));
    // 已并入组合的零件不重复计入位置
    let (_, v) = call(port, "POST", "/api/items", Some(&format!(r#"{{"kind":"asset","name":"组合件","cost":500,"location_id":{loc}}}"#)));
    let kit = v.get("id").unwrap().as_i64().unwrap();
    let (_, v) = call(port, "POST", "/api/items", Some(&format!(r#"{{"kind":"asset","name":"零件A","cost":100,"location_id":{loc}}}"#)));
    let part = v.get("id").unwrap().as_i64().unwrap();
    call(port, "POST", &format!("/api/items/{kit}/links"), Some(&format!(r#"{{"child_id":{part},"rel":"part"}}"#)));
    // 商品库存放在书房
    let (_, v) = call(port, "POST", "/api/items", Some(r#"{"kind":"sku","name":"灯泡","cost":10,"price":20,"unit":"只"}"#));
    let sku = v.get("id").unwrap().as_i64().unwrap();
    call(port, "POST", "/api/stock/in", Some(&format!(r#"{{"item_id":{sku},"loc":{loc},"qty":5}}"#)));

    let (_, v) = call(port, "GET", "/api/stats", None);
    let locs = v.get("locations").unwrap().as_arr().unwrap();
    let row = locs.iter().find(|l| l.str_or("name", "") == "书房").expect("书房 location stats");
    assert_eq!(row.get("asset_count").unwrap().as_i64(), Some(2), "台灯 + 组合件，零件不重复");
    assert_eq!(row.get("sku_qty").unwrap().as_i64(), Some(5));
    assert_eq!(row.get("total_qty").unwrap().as_i64(), Some(7));

    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sub_items_and_composite_flow() {
    let dir = test_dir("relation");
    let store = Store::open(&dir).unwrap();
    let (port, stop) = start(store);

    let (_, v) = call(port, "POST", "/api/items", Some(r#"{"kind":"asset","name":"笔记本","cost":6000,"operator":"张三"}"#));
    let laptop = v.get("id").unwrap().as_i64().unwrap();
    let (_, v) = call(port, "POST", "/api/items", Some(r#"{"kind":"asset","name":"内存条","cost":500}"#));
    let ram = v.get("id").unwrap().as_i64().unwrap();
    let (_, v) = call(port, "POST", "/api/items", Some(r#"{"kind":"asset","name":"固态硬盘","cost":700}"#));
    let ssd = v.get("id").unwrap().as_i64().unwrap();

    // 创建时直接作为附属子物品
    let (st, v) = call(port, "POST", "/api/items", Some(&format!(
        r#"{{"kind":"asset","name":"扩展坞","cost":300,"parent_id":{laptop},"rel":"sub"}}"#
    )));
    assert_eq!(st, 200, "create sub: {v:?}");
    let dock = v.get("id").unwrap().as_i64().unwrap();
    // 关联已有资产为子物品
    let (st, _) = call(port, "POST", &format!("/api/items/{laptop}/links"), Some(&format!(r#"{{"child_id":{ram},"rel":"sub","operator":"张三"}}"#)));
    assert_eq!(st, 200);
    // 重复归属 / 自关联 / 循环引用均拒绝
    let (st, _) = call(port, "POST", &format!("/api/items/{laptop}/links"), Some(&format!(r#"{{"child_id":{ram},"rel":"part"}}"#)));
    assert_eq!(st, 400);
    let (st, _) = call(port, "POST", &format!("/api/items/{laptop}/links"), Some(&format!(r#"{{"child_id":{laptop},"rel":"sub"}}"#)));
    assert_eq!(st, 400);
    let (st, _) = call(port, "POST", &format!("/api/items/{ram}/links"), Some(&format!(r#"{{"child_id":{laptop},"rel":"sub"}}"#)));
    assert_eq!(st, 400);

    // 详情：父物品含子物品列表；子物品含 parent_name
    let (st, v) = call(port, "GET", &format!("/api/items/{laptop}"), None);
    assert_eq!(st, 200);
    assert_eq!(v.get("children").unwrap().as_arr().unwrap().len(), 2);
    let (st, v) = call(port, "GET", &format!("/api/items/{dock}"), None);
    assert_eq!(st, 200);
    assert_eq!(v.str_or("parent_name", ""), "笔记本");

    // 附属子物品仍独立计入列表与统计；有子项不可删除
    let (_, v) = call(port, "GET", "/api/items?kind=asset", None);
    assert_eq!(v.get("total").unwrap().as_i64(), Some(4));
    let (_, v) = call(port, "GET", "/api/stats", None);
    assert_eq!(v.get("asset_value").unwrap().as_f64(), Some(7500.0));
    assert_eq!(v.get("sub_count").unwrap().as_i64(), Some(2));
    assert_eq!(v.get("composite_count").unwrap().as_i64(), Some(0));
    let (st, _) = call(port, "DELETE", &format!("/api/items/{laptop}"), None);
    assert_eq!(st, 400);

    // 组装组合物品：固态硬盘作为零件并入组合
    let (_, v) = call(port, "POST", "/api/items", Some(r#"{"kind":"asset","name":"升级套装","cost":700}"#));
    let kit = v.get("id").unwrap().as_i64().unwrap();
    let (st, _) = call(port, "POST", &format!("/api/items/{kit}/links"), Some(&format!(r#"{{"child_id":{ssd},"rel":"part"}}"#)));
    assert_eq!(st, 200);
    // 零件从列表与统计中吸收，不重复计价
    let (_, v) = call(port, "GET", "/api/items?kind=asset", None);
    assert_eq!(v.get("total").unwrap().as_i64(), Some(4), "零件不应出现在台账列表");
    let (_, v) = call(port, "GET", "/api/stats", None);
    assert_eq!(v.get("asset_count").unwrap().as_i64(), Some(4));
    assert_eq!(v.get("asset_value").unwrap().as_f64(), Some(7500.0));
    assert_eq!(v.get("composite_count").unwrap().as_i64(), Some(1));
    // 已并入的零件同样可以修改状态（仅作单独标记，不影响统计）
    let (st, _) = call(port, "POST", &format!("/api/items/{ssd}/status"), Some(r#"{"to_status":"闲置"}"#));
    assert_eq!(st, 200);
    let (_, v) = call(port, "GET", &format!("/api/items/{ssd}"), None);
    assert_eq!(v.str_or("status", ""), "闲置");
    // 流水包含关联事件与子物品名称
    let (_, v) = call(port, "GET", &format!("/api/ledger?item_id={kit}"), None);
    let events = v.get("events").unwrap().as_arr().unwrap();
    assert_eq!(events[0].str_or("type", ""), "link");
    assert_eq!(events[0].str_or("child_name", ""), "固态硬盘");

    // 拆解后零件恢复独立
    let (st, _) = call(port, "DELETE", &format!("/api/items/{kit}/links/{ssd}?operator=张三"), None);
    assert_eq!(st, 200);
    let (_, v) = call(port, "GET", &format!("/api/items/{ssd}"), None);
    assert_eq!(v.get("parent_id").unwrap().as_i64(), Some(0));
    let (_, v) = call(port, "GET", "/api/stats", None);
    assert_eq!(v.get("asset_count").unwrap().as_i64(), Some(5));

    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
    let _ = std::fs::remove_dir_all(&dir);
}
