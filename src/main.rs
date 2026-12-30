//! 资产管家入口：双击启动本地服务，浏览器访问；局域网内其他设备亦可访问。
//! 用法: assets_manager [端口]  （默认 8080，占用自动递增）
//! 数据保存在可执行文件旁 data 目录。

use assets_manager::http::{self, Request, Response};
use assets_manager::store::Store;
use std::sync::Arc;

const INDEX_HTML: &str = include_str!("web/index.html");

fn main() {
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(8080);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let data_dir = exe_dir.join("data");
    let store = match Store::open(&data_dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("数据目录打开失败: {e}");
            std::process::exit(1);
        }
    };
    let listener = match http::bind(port) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("端口绑定失败: {e}");
            std::process::exit(1);
        }
    };
    let addr = listener.local_addr().unwrap();
    println!("资产管家已启动，请用浏览器打开: http://127.0.0.1:{}", addr.port());
    println!("局域网内其他设备可访问: http://<本机IP>:{}", addr.port());
    println!("关闭此窗口即停止服务。数据目录: {}", data_dir.display());

    let handler = Arc::new(move |req: &Request| -> Response {
        if req.method == "GET" && req.path == "/" {
            return Response::html(INDEX_HTML);
        }
        if req.path.starts_with("/api/") {
            return assets_manager::api::route(&store, req);
        }
        Response::text(404, "未找到")
    });
    if let Err(e) = http::serve(listener, handler, None) {
        eprintln!("服务异常退出: {e}");
        std::process::exit(1);
    }
}
