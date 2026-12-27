/// 从浏览器复制出来的 Cookie 文本解析成键值对。
/// 支持 `a=b; c=d`、多行、带 `Cookie:` 前缀、`document.cookie` 形式。
pub fn parse_cookie_input(raw: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in raw.lines() {
        let mut line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.get(..7).map(|s| s.eq_ignore_ascii_case("cookie:")).unwrap_or(false) {
            line = line[7..].trim();
        }
        for part in line.split(';') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            let k = k.trim();
            if k.is_empty() {
                continue;
            }
            // 直接粘贴 Set-Cookie 时，后面的属性不是 Cookie。
            let lower = k.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "path" | "domain" | "expires" | "max-age" | "samesite" | "secure" | "httponly" | "priority"
            ) {
                continue;
            }
            let v = v.trim().trim_matches('"').to_string();
            upsert(&mut out, k.to_string(), v);
        }
    }
    out
}

fn upsert(list: &mut Vec<(String, String)>, key: String, value: String) {
    if let Some(item) = list.iter_mut().find(|(k, _)| k == &key) {
        item.1 = value;
    } else {
        list.push((key, value));
    }
}

#[derive(Clone, Debug, Default)]
pub struct CookieJar {
    entries: Vec<(String, String)>,
}

impl CookieJar {
    pub fn from_input(raw: &str) -> Self {
        Self {
            entries: parse_cookie_input(raw),
        }
    }

    pub fn header_value(&self) -> String {
        self.entries
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn set(&mut self, key: &str, value: &str) {
        upsert(&mut self.entries, key.to_string(), value.to_string());
    }

    /// 处理响应里的 Set-Cookie（可能有多条）。
    pub fn merge_set_cookie(&mut self, header: &str) {
        let first = header.split(';').next().unwrap_or("").trim();
        let Some((k, v)) = first.split_once('=') else {
            return;
        };
        let k = k.trim();
        if k.is_empty() {
            return;
        }
        let lower = header.to_ascii_lowercase();
        let expired = lower.contains("max-age=0")
            || lower.contains("max-age=-")
            || lower.contains("expires=thu, 01 jan 1970");
        if expired || v.trim().is_empty() {
            self.entries.retain(|(name, _)| name != k);
        } else {
            upsert(&mut self.entries, k.to_string(), v.trim().to_string());
        }
    }
}

/// 日志、界面里展示 Cookie 时使用：只保留前两个字符。
pub fn mask_cookie_value(value: &str) -> String {
    let n = value.chars().count();
    if n == 0 {
        return "***".into();
    }
    if n <= 4 {
        return "***".into();
    }
    let prefix: String = value.chars().take(2).collect();
    format!("{prefix}***")
}

/// 把整段 Cookie 文本变成可安全展示的摘要。
pub fn mask_cookie_input(raw: &str) -> String {
    parse_cookie_input(raw)
        .into_iter()
        .map(|(k, v)| format!("{k}={}", mask_cookie_value(&v)))
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_various_cookie_inputs() {
        let raw = "Cookie: _uid=123456; UID=123456; _d=abcdef==\nvc3=xyz%3D; path=/; HttpOnly";
        let jar = CookieJar::from_input(raw);
        assert_eq!(jar.get("_uid"), Some("123456"));
        assert_eq!(jar.get("_d"), Some("abcdef=="));
        assert_eq!(jar.get("vc3"), Some("xyz%3D"));
        assert_eq!(jar.get("path"), None);
        assert_eq!(jar.get("HttpOnly"), None);
    }

    #[test]
    fn merge_set_cookie_updates_and_deletes() {
        let mut jar = CookieJar::from_input("a=1; b=2");
        jar.merge_set_cookie("a=9; Path=/; HttpOnly");
        assert_eq!(jar.get("a"), Some("9"));
        jar.merge_set_cookie("b=; Max-Age=0; Path=/");
        assert_eq!(jar.get("b"), None);
    }

    #[test]
    fn masks_values() {
        assert_eq!(mask_cookie_value("abcdefgh"), "ab***");
        assert_eq!(mask_cookie_value("abc"), "***");
        assert!(mask_cookie_input("_uid=123456; UID=abcdef").contains("_uid=12***"));
    }
}
