//! RFC4180 CSV 解析/生成（零依赖）。
//! 支持引号包裹、内嵌逗号/换行/双引号转义；导出带 UTF-8 BOM 便于 Excel 打开中文。

/// 解析整个 CSV 文本为行数组。首行 BOM 自动剥离。
pub fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' => {
                if field_started && !field.is_empty() {
                    return Err(format!("第 {} 行：引号出现在字段中间", rows.len() + 1));
                }
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
            }
            c => {
                field.push(c);
                field_started = true;
            }
        }
    }
    if in_quotes {
        return Err("引号未闭合".into());
    }
    if !field.is_empty() || !row.is_empty() || field_started {
        row.push(field);
        rows.push(row);
    }
    // 去掉纯空行
    rows.retain(|r| !(r.len() == 1 && r[0].trim().is_empty()));
    Ok(rows)
}

fn escape_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// 生成 CSV 文本（含 BOM、CRLF 行尾）。
pub fn generate(rows: &[Vec<String>]) -> String {
    let mut out = String::from("\u{FEFF}");
    for row in rows {
        let line: Vec<String> = row.iter().map(|f| escape_field(f)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_roundtrip() {
        let rows = vec![
            vec!["name".into(), "note".into()],
            vec!["可乐,330ml".into(), "含\"气\"饮料".into()],
            vec!["多行\n备注".into(), "普通".into()],
        ];
        let text = generate(&rows);
        assert!(text.starts_with('\u{FEFF}'));
        let back = parse(&text).unwrap();
        assert_eq!(back, rows);
    }

    #[test]
    fn quoted_edge_cases() {
        let rows = parse("\"a,b\",\"c\"\"d\",\"\"\r\nx,,z\r\n").unwrap();
        assert_eq!(rows[0], vec!["a,b", "c\"d", ""]);
        assert_eq!(rows[1], vec!["x", "", "z"]);
        // 引号内换行
        let rows = parse("\"line1\nline2\",b\n").unwrap();
        assert_eq!(rows[0][0], "line1\nline2");
        // 无结尾换行
        let rows = parse("a,b").unwrap();
        assert_eq!(rows, vec![vec!["a", "b"]]);
        // 空输入
        assert!(parse("").unwrap().is_empty());
        assert!(parse("\u{FEFF}").unwrap().is_empty());
    }

    #[test]
    fn malformed_rejected() {
        assert!(parse("\"unclosed").is_err());
        assert!(parse("ab\"cd,e").is_err());
    }

    #[test]
    fn chinese_and_bom() {
        let rows = vec![vec!["名称".into(), "仓库".into()], vec!["矿泉水".into(), "一号仓".into()]];
        let text = generate(&rows);
        let back = parse(&text).unwrap();
        assert_eq!(back[1][0], "矿泉水");
    }
}
