//! HTTP 服务器冒烟测试：真实 TcpListener + TcpStream，测毕即关。

use assets_manager::http::{self, Request, Response};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc};
use std::time::Duration;

fn start_test_server(
    handler: Arc<dyn Fn(&Request) -> Response + Send + Sync>,
) -> (u16, mpsc::Sender<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = http::serve(listener, handler, Some(rx));
    });
    (port, tx)
}

fn raw_request(port: u16, raw: &[u8]) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(raw).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn health_and_static_page() {
    let handler = Arc::new(|req: &Request| -> Response {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/api/health") => Response::json(200, "{\"ok\":true}".into()),
            ("GET", "/") => Response::html("<html>测试页</html>"),
            _ => Response::text(404, "未找到"),
        }
    });
    let (port, stop) = start_test_server(handler);
    let resp = raw_request(port, b"GET /api/health HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "resp: {resp}");
    assert!(resp.contains("{\"ok\":true}"));
    let resp = raw_request(port, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(resp.contains("测试页"));
    let resp = raw_request(port, b"GET /nope HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(resp.starts_with("HTTP/1.1 404"));
    let _ = stop.send(());
    // 触发一次连接使 accept 循环检查退出信号
    let _ = TcpStream::connect(("127.0.0.1", port));
}

#[test]
fn post_body_and_query() {
    let handler = Arc::new(|req: &Request| -> Response {
        let body = req.body_str().unwrap_or("").to_string();
        let q = req.q("name").unwrap_or("").to_string();
        Response::json(200, format!("{{\"body\":{},\"q\":\"{}\"}}", assets_manager::json::s(&body).to_json(), q))
    });
    let (port, stop) = start_test_server(handler);
    let body = "{\"x\":1}";
    let raw = format!(
        "POST /echo?name=%E7%94%B5%E8%84%91 HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let resp = raw_request(port, raw.as_bytes());
    assert!(resp.starts_with("HTTP/1.1 200"), "resp: {resp}");
    assert!(resp.contains("电脑"));
    assert!(resp.contains("\\\"x\\\":1"));
    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
}

#[test]
fn malformed_requests_do_not_crash() {
    let handler = Arc::new(|_req: &Request| Response::json(200, "{}".into()));
    let (port, stop) = start_test_server(handler);
    // 各种畸形请求：都必须得到 HTTP 错误响应或安全断连，进程保持存活
    let bad: Vec<&[u8]> = vec![
        b"GARBAGE\r\n\r\n",
        b"GET / HTTP/9.9\r\n\r\n",
        b"GET  /  x  y HTTP/1.1\r\n\r\n",
        b"POST / HTTP/1.1\r\nContent-Length: abc\r\n\r\n",
        b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        b"GET /../etc HTTP/1.1\r\n\r\n",
        b"POST / HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n",
    ];
    for raw in bad {
        let resp = raw_request(port, raw);
        assert!(
            resp.is_empty() || resp.starts_with("HTTP/1.1 4") || resp.starts_with("HTTP/1.1 5"),
            "unexpected resp for {:?}: {resp}",
            String::from_utf8_lossy(raw)
        );
    }
    // 进程仍存活且能正常服务
    let resp = raw_request(port, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(resp.starts_with("HTTP/1.1 200"));
    let _ = stop.send(());
    let _ = TcpStream::connect(("127.0.0.1", port));
}
