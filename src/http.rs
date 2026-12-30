//! 极简 HTTP/1.1 服务器（零依赖）。
//! 仅支持 Content-Length 请求体（拒绝 chunked/multipart），响应后关闭连接。
//! 资源硬上限：body ≤10MB、读写超时 5s、头 ≤64 个、URL ≤8KB。
//! 每连接处理用 catch_unwind 兜底：单请求 panic 只断该连接，进程不崩。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

pub const MAX_BODY: usize = 10 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const WORKERS: usize = 4;
const MAX_PENDING: usize = 64;

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn q(&self, key: &str) -> Option<&str> {
        self.query.get(key).map(|s| s.as_str())
    }
    pub fn body_str(&self) -> Result<&str, String> {
        std::str::from_utf8(&self.body).map_err(|_| "请求体不是合法 UTF-8".to_string())
    }
}

pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub extra_headers: Vec<(String, String)>,
}

impl Response {
    pub fn new(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Response {
            status,
            content_type: content_type.to_string(),
            body,
            extra_headers: Vec::new(),
        }
    }
    pub fn json(status: u16, body: String) -> Self {
        Self::new(status, "application/json; charset=utf-8", body.into_bytes())
    }
    pub fn text(status: u16, body: &str) -> Self {
        Self::new(status, "text/plain; charset=utf-8", body.as_bytes().to_vec())
    }
    pub fn html(body: &'static str) -> Self {
        Self::new(200, "text/html; charset=utf-8", body.as_bytes().to_vec())
    }
    fn reason(&self) -> &'static str {
        match self.status {
            200 => "OK",
            201 => "Created",
            400 => "Bad Request",
            404 => "Not Found",
            405 => "Method Not Allowed",
            409 => "Conflict",
            413 => "Payload Too Large",
            500 => "Internal Server Error",
            501 => "Not Implemented",
            _ => "OK",
        }
    }
}

/// URL 百分号解码（+ 视为空格，用于 query）
pub fn url_decode(s: &str, plus_as_space: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let h = hex(b[i + 1]);
                let l = hex(b[i + 2]);
                if let (Some(h), Some(l)) = (h, l) {
                    out.push(h * 16 + l);
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

pub fn parse_query(q: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        m.insert(url_decode(k, true), url_decode(v, true));
    }
    m
}

/// 从字节流解析一个请求。Err 携带应返回的状态码。
pub fn parse_request(stream: &mut TcpStream) -> Result<Request, u16> {
    let mut buf: Vec<u8> = Vec::with_capacity(2048);
    let mut tmp = [0u8; 4096];
    // 读到头部结束
    let head_end = loop {
        if let Some(pos) = find_sub(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(400);
        }
        let n = stream.read(&mut tmp).map_err(|_| 400u16)?;
        if n == 0 {
            return Err(400);
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = std::str::from_utf8(&buf[..head_end]).map_err(|_| 400u16)?;
    let mut lines = head.split("\r\n");
    let req_line = lines.next().ok_or(400u16)?;
    let mut parts = req_line.split(' ');
    let method = parts.next().ok_or(400u16)?.to_string();
    let target = parts.next().ok_or(400u16)?;
    let version = parts.next().ok_or(400u16)?;
    if parts.next().is_some() || target.len() > 8192 {
        return Err(400);
    }
    if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "DELETE") {
        return Err(405);
    }
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(400);
    }
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, parse_query(q)),
        None => (target, HashMap::new()),
    };
    let path = url_decode(path, false);
    if path.contains("..") {
        return Err(400);
    }

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (k, v) = line.split_once(':').ok_or(400u16)?;
        if k.is_empty() || k.len() > 256 {
            return Err(400);
        }
        if headers.len() >= 64 {
            return Err(400);
        }
        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
    }
    if headers.contains_key("transfer-encoding") {
        return Err(501); // 拒绝 chunked
    }
    let len: usize = match headers.get("content-length") {
        Some(v) => {
            let l: usize = v.parse().map_err(|_| 400u16)?;
            if l > MAX_BODY {
                return Err(413);
            }
            l
        }
        None => 0,
    };
    let mut body = buf[head_end + 4..].to_vec();
    if body.len() > len {
        return Err(400);
    }
    while body.len() < len {
        let want = (len - body.len()).min(tmp.len());
        let n = stream.read(&mut tmp[..want]).map_err(|_| 400u16)?;
        if n == 0 {
            return Err(400);
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Ok(Request {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

pub fn write_response(stream: &mut TcpStream, resp: &Response) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n",
        resp.status,
        resp.reason(),
        resp.content_type,
        resp.body.len()
    );
    for (k, v) in &resp.extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&resp.body)?;
    stream.flush()
}

type Handler = Arc<dyn Fn(&Request) -> Response + Send + Sync + 'static>;

/// 启动服务：固定 4 工作线程 + 有界队列；过载直接拒绝，防内存膨胀。
/// 返回实际监听端口。shutdown_rx 收到信号后退出 accept 循环（用于测试）。
pub fn serve(
    listener: TcpListener,
    handler: Handler,
    shutdown: Option<mpsc::Receiver<()>>,
) -> std::io::Result<()> {
    let addr = listener.local_addr()?;
    eprintln!("资产管家已启动: http://{}", addr);
    let (tx, rx) = mpsc::channel::<TcpStream>();
    let rx = Arc::new(std::sync::Mutex::new(rx));
    let pending = Arc::new(AtomicUsize::new(0));
    for _ in 0..WORKERS {
        let rx = Arc::clone(&rx);
        let handler = Arc::clone(&handler);
        let pending = Arc::clone(&pending);
        std::thread::spawn(move || loop {
            let stream = {
                let guard = rx.lock().unwrap();
                match guard.recv() {
                    Ok(s) => s,
                    Err(_) => break,
                }
            };
            pending.fetch_sub(1, Ordering::Relaxed);
            let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
            let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
            let handler = Arc::clone(&handler);
            // catch_unwind：单连接 panic 不影响进程
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                handle_conn(stream, handler);
            }));
        });
    }
    for incoming in listener.incoming() {
        if let Some(ref sd) = shutdown {
            if sd.try_recv().is_ok() {
                break;
            }
        }
        match incoming {
            Ok(stream) => {
                if pending.load(Ordering::Relaxed) >= MAX_PENDING {
                    let mut s = stream;
                    let _ = write_response(&mut s, &Response::text(503, "服务繁忙"));
                    continue;
                }
                pending.fetch_add(1, Ordering::Relaxed);
                if tx.send(stream).is_err() {
                    break;
                }
            }
            Err(_) => continue,
        }
    }
    Ok(())
}

fn handle_conn(mut stream: TcpStream, handler: Handler) {
    let resp = match parse_request(&mut stream) {
        Ok(req) => handler(&req),
        Err(status) => Response::text(status, "请求无法解析"),
    };
    let _ = write_response(&mut stream, &resp);
}

/// 绑定端口：从 start 起最多尝试 20 个，占用则递增。
pub fn bind(start_port: u16) -> std::io::Result<TcpListener> {
    let mut last_err = None;
    for p in start_port..start_port.saturating_add(20) {
        match TcpListener::bind(("0.0.0.0", p)) {
            Ok(l) => return Ok(l),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_decode() {
        let q = parse_query("kind=asset&q=%E7%94%B5%E8%84%91&page=2&tag=a+b");
        assert_eq!(q.get("kind").unwrap(), "asset");
        assert_eq!(q.get("q").unwrap(), "电脑");
        assert_eq!(q.get("tag").unwrap(), "a b");
        assert_eq!(url_decode("/a%2Fb", false), "/a/b");
    }

    #[test]
    fn response_format() {
        let r = Response::json(200, "{\"ok\":true}".into());
        assert_eq!(r.reason(), "OK");
        assert_eq!(r.body.len(), 11);
    }

    #[test]
    fn find_sub_works() {
        assert_eq!(find_sub(b"ab\r\n\r\ncd", b"\r\n\r\n"), Some(2));
        assert_eq!(find_sub(b"abc", b"\r\n\r\n"), None);
    }
}
