//! 极简 JSON 解析/序列化（零依赖）。
//! 约束：嵌套深度 ≤64；数字统一 f64；字符串完整支持 \u 转义与代理对。

use std::collections::BTreeMap;
use std::fmt::Write as _;

pub type Map = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Map),
}

pub fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Obj(m)
}

pub fn s(v: &str) -> Value {
    Value::Str(v.to_string())
}

pub fn n(v: impl Into<f64>) -> Value {
    Value::Num(v.into())
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(m) => m.get(key),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|f| f as i64)
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_obj(&self) -> Option<&Map> {
        match self {
            Value::Obj(m) => Some(m),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
    /// 取字符串字段，缺省为空串
    pub fn str_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.get(key).and_then(|v| v.as_str()).unwrap_or(default)
    }
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        write_value(&mut out, self);
        out
    }
}

pub fn parse(input: &str) -> Result<Value, String> {
    let mut p = Parser {
        b: input.as_bytes(),
        i: 0,
        depth: 0,
    };
    p.skip_ws();
    let v = p.parse_value()?;
    p.skip_ws();
    if p.i != p.b.len() {
        return Err(format!("位置 {} 存在多余内容", p.i));
    }
    Ok(v)
}

const MAX_DEPTH: usize = 64;

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }
    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' {
                self.i += 1;
            } else {
                break;
            }
        }
    }
    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("位置 {} 期望 '{}'", self.i, c as char))
        }
    }
    fn parse_value(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("嵌套深度超过 64".into());
        }
        let r = match self.peek() {
            Some(b'{') => self.parse_obj(),
            Some(b'[') => self.parse_arr(),
            Some(b'"') => self.parse_string().map(Value::Str),
            Some(b't') => self.parse_lit("true", Value::Bool(true)),
            Some(b'f') => self.parse_lit("false", Value::Bool(false)),
            Some(b'n') => self.parse_lit("null", Value::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.parse_num(),
            _ => Err(format!("位置 {} 非法字符", self.i)),
        };
        self.depth -= 1;
        r
    }
    fn parse_lit(&mut self, lit: &str, v: Value) -> Result<Value, String> {
        if self.b[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            Ok(v)
        } else {
            Err(format!("位置 {} 非法字面量", self.i))
        }
    }
    fn parse_obj(&mut self) -> Result<Value, String> {
        self.expect(b'{')?;
        let mut m = Map::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Value::Obj(m));
        }
        loop {
            self.skip_ws();
            let k = self.parse_string()?;
            self.skip_ws();
            self.expect(b':')?;
            self.skip_ws();
            let v = self.parse_value()?;
            m.insert(k, v);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                }
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Obj(m));
                }
                _ => return Err(format!("位置 {} 期望 ',' 或 '}}'", self.i)),
            }
        }
    }
    fn parse_arr(&mut self) -> Result<Value, String> {
        self.expect(b'[')?;
        let mut a = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Value::Arr(a));
        }
        loop {
            self.skip_ws();
            a.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                }
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Arr(a));
                }
                _ => return Err(format!("位置 {} 期望 ',' 或 ']'", self.i)),
            }
        }
    }
    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let c = self
                .peek()
                .ok_or_else(|| "字符串未闭合".to_string())?;
            self.i += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = self.peek().ok_or_else(|| "转义未闭合".to_string())?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.parse_hex4()?;
                            let ch = if (0xD800..0xDC00).contains(&hi) {
                                // 高代理，必须跟低代理
                                if self.peek() == Some(b'\\')
                                    && self.b.get(self.i + 1) == Some(&b'u')
                                {
                                    self.i += 2;
                                    let lo = self.parse_hex4()?;
                                    if !(0xDC00..0xE000).contains(&lo) {
                                        return Err("非法低代理".into());
                                    }
                                    let cp =
                                        0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                    char::from_u32(cp).ok_or("非法码点")?
                                } else {
                                    return Err("高代理缺少低代理".into());
                                }
                            } else if (0xDC00..0xE000).contains(&hi) {
                                return Err("孤立低代理".into());
                            } else {
                                char::from_u32(hi).ok_or("非法码点")?
                            };
                            out.push(ch);
                        }
                        _ => return Err(format!("非法转义 \\{}", e as char)),
                    }
                }
                c if c < 0x20 => return Err("字符串含未转义控制字符".into()),
                _ => {
                    // UTF-8 多字节序列原样收集
                    let start = self.i - 1;
                    let len = utf8_len(c);
                    if len > 1 {
                        self.i = start + len;
                        if self.i > self.b.len() {
                            return Err("UTF-8 截断".into());
                        }
                    }
                    let slice = &self.b[start..self.i];
                    let s = std::str::from_utf8(slice).map_err(|_| "非法 UTF-8")?;
                    out.push_str(s);
                }
            }
        }
    }
    fn parse_hex4(&mut self) -> Result<u32, String> {
        if self.i + 4 > self.b.len() {
            return Err("\\u 转义截断".into());
        }
        let mut v = 0u32;
        for _ in 0..4 {
            let c = self.b[self.i];
            self.i += 1;
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a' + 10) as u32,
                b'A'..=b'F' => (c - b'A' + 10) as u32,
                _ => return Err("非法十六进制".into()),
            };
            v = v * 16 + d;
        }
        Ok(v)
    }
    fn parse_num(&mut self) -> Result<Value, String> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.i += 1;
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            let f = self.i;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
            if self.i == f {
                return Err("小数点后无数字".into());
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.i += 1;
            }
            let f = self.i;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
            if self.i == f {
                return Err("指数无数字".into());
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "非法数字")?;
        let v: f64 = text.parse().map_err(|_| format!("非法数字 {text}"))?;
        if !v.is_finite() {
            return Err("数字溢出".into());
        }
        Ok(Value::Num(v))
    }
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else if first >> 3 == 0b11110 {
        4
    } else {
        1 // 非法首字节，交给 from_utf8 报错
    }
}

fn write_value(out: &mut String, v: &Value) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Num(x) => {
            if x.fract() == 0.0 && x.abs() < 9.0e15 {
                let _ = write!(out, "{}", *x as i64);
            } else {
                let _ = write!(out, "{}", x);
            }
        }
        Value::Str(s) => write_string(out, s),
        Value::Arr(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(out, x);
            }
            out.push(']');
        }
        Value::Obj(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(out, k);
                out.push(':');
                write_value(out, x);
            }
            out.push('}');
        }
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(src: &str) {
        let v = parse(src).unwrap();
        let out = v.to_json();
        let v2 = parse(&out).unwrap();
        assert_eq!(v, v2, "roundtrip failed: {src}");
    }

    #[test]
    fn basics() {
        roundtrip(r#"{"a":1,"b":[true,false,null],"c":"中文\n\t\"\\","d":-2.5e3}"#);
        roundtrip(r#"{}"#);
        roundtrip(r#"[]"#);
        roundtrip(r#""lone string""#);
        roundtrip(r#"0"#);
        assert_eq!(parse("  {\"x\" : 1}  ").unwrap().get("x").unwrap().as_i64(), Some(1));
    }

    #[test]
    fn unicode_escape_and_surrogate() {
        let v = parse(r#""\u4e2d\u6587""#).unwrap();
        assert_eq!(v.as_str(), Some("中文"));
        let v = parse(r#""\uD83D\uDE00""#).unwrap();
        assert_eq!(v.as_str(), Some("😀"));
        assert!(parse(r#""\uD83D""#).is_err());
        assert!(parse(r#""\uDE00""#).is_err());
        roundtrip(r#""emoji 😀 与 é 控制\u0001""#);
    }

    #[test]
    fn malformed_rejected() {
        for bad in [
            "", "{", "[1,]", "{\"a\":}", "{\"a\" 1}", "tru", "01x", "1.", "1e",
            "\"abc", "\"\\q\"", "\"\u{0001}\"", "[1] trailing", "{\"a\":1,}",
        ] {
            assert!(parse(bad).is_err(), "should reject: {bad:?}");
        }
    }

    #[test]
    fn depth_limit() {
        let deep = format!("{}1{}", "[".repeat(70), "]".repeat(70));
        assert!(parse(&deep).is_err());
        let ok = format!("{}1{}", "[".repeat(60), "]".repeat(60));
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn number_format() {
        assert_eq!(n(3.0).to_json(), "3");
        assert_eq!(n(2.5).to_json(), "2.5");
        assert_eq!(parse("1e3").unwrap().as_i64(), Some(1000));
    }

    #[test]
    fn helpers() {
        let v = obj(vec![("name", s("电脑")), ("cost", n(5999)), ("tags", Value::Arr(vec![s("工作")]))]);
        assert_eq!(v.str_or("name", ""), "电脑");
        assert_eq!(v.str_or("missing", "默认"), "默认");
        assert_eq!(v.get("cost").unwrap().as_f64(), Some(5999.0));
        assert_eq!(v.get("tags").unwrap().as_arr().unwrap().len(), 1);
    }
}
