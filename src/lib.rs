//! 资产管家核心库：零第三方依赖。
//! 模块：json（解析/序列化）、http（极简服务器）、store（崩溃安全存储）、
//! csv（RFC4180）、api（业务路由）、web（内嵌前端资源）。

pub mod api;
pub mod csv;
pub mod http;
pub mod json;
pub mod store;
pub mod web;
