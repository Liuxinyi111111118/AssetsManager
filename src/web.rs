//! 内嵌前端资源：HTML 骨架、样式与分模块脚本，编译时全部嵌入可执行文件。
//! `/` 返回页面骨架，`/static/...` 返回对应静态资源。

use crate::http::Response;

const INDEX: &str = include_str!("web/index.html");

/// (URL 路径, Content-Type, 内容)
const ASSETS: &[(&str, &str, &str)] = &[
    ("/static/css/base.css", "text/css; charset=utf-8", include_str!("web/css/base.css")),
    ("/static/css/views.css", "text/css; charset=utf-8", include_str!("web/css/views.css")),
    ("/static/js/core.js", "application/javascript; charset=utf-8", include_str!("web/js/core.js")),
    ("/static/js/overview.js", "application/javascript; charset=utf-8", include_str!("web/js/overview.js")),
    ("/static/js/assets.js", "application/javascript; charset=utf-8", include_str!("web/js/assets.js")),
    ("/static/js/inventory.js", "application/javascript; charset=utf-8", include_str!("web/js/inventory.js")),
    ("/static/js/locations.js", "application/javascript; charset=utf-8", include_str!("web/js/locations.js")),
    ("/static/js/ledger.js", "application/javascript; charset=utf-8", include_str!("web/js/ledger.js")),
    ("/static/js/data.js", "application/javascript; charset=utf-8", include_str!("web/js/data.js")),
    ("/static/js/detail.js", "application/javascript; charset=utf-8", include_str!("web/js/detail.js")),
    ("/static/js/modals.js", "application/javascript; charset=utf-8", include_str!("web/js/modals.js")),
    ("/static/js/interactions.js", "application/javascript; charset=utf-8", include_str!("web/js/interactions.js")),
    ("/static/js/forms.js", "application/javascript; charset=utf-8", include_str!("web/js/forms.js")),
    ("/static/js/events.js", "application/javascript; charset=utf-8", include_str!("web/js/events.js")),
    ("/static/js/boot.js", "application/javascript; charset=utf-8", include_str!("web/js/boot.js")),
];

/// 按请求路径返回前端资源；非静态资源路径返回 None。
pub fn serve(path: &str) -> Option<Response> {
    if path == "/" || path == "/index.html" {
        return Some(Response::html(INDEX));
    }
    ASSETS
        .iter()
        .find(|(p, _, _)| *p == path)
        .map(|(_, mime, body)| Response::new(200, mime, body.as_bytes().to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 页面引用的 `/static/...` 资源必须都在内嵌表中，且每个内嵌资源都被页面引用。
    #[test]
    fn index_and_assets_are_consistent() {
        assert!(serve("/").is_some());
        let mut rest = INDEX;
        while let Some(i) = rest.find("\"/static/") {
            let tail = &rest[i + 1..];
            let end = tail[1..].find('"').unwrap() + 1;
            let path = &tail[..end];
            assert!(serve(path).is_some(), "页面引用了不存在的静态资源: {path}");
            rest = &tail[end..];
        }
        for (path, _, _) in ASSETS {
            assert!(INDEX.contains(&format!("\"{path}\"")), "静态资源未在页面中引用: {path}");
        }
    }
}
