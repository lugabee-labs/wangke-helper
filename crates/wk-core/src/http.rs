use crate::cookies::CookieJar;
use crate::error::{CoreError, Result};
use crate::model::AccountConfig;
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, ACCEPT, ACCEPT_LANGUAGE, CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE, USER_AGENT as UA_HEADER};
use reqwest::{Method, Proxy};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36";

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub final_url: String,
    pub headers: HeaderMap,
    pub text: String,
    /// 原始响应字节（mp4 mvhd 等二进制探测用；文本响应与 text 同源）。
    pub bytes: Vec<u8>,
}

impl HttpResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Result<serde_json::Value> {
        serde_json::from_str(&self.text).map_err(|e| {
            CoreError::Parse(format!(
                "响应不是有效 JSON（HTTP {}）：{} [{}]",
                self.status,
                e,
                self.text.chars().take(160).collect::<String>()
            ))
        })
    }

    pub fn snippet(&self) -> String {
        let s: String = self.text.chars().take(300).collect();
        s.replace(['\n', '\r'], " ")
    }
}

/// 轻量 HTTP 客户端。负责：手贴 Cookie 注入、Set-Cookie 回写、代理、请求头、超时。
/// 不实现自动重试（各平台对重复心跳/重复提交的容忍度不同，由适配器自己决定）。
#[derive(Clone)]
pub struct HttpClient {
    client: Client,
    jar: Arc<Mutex<CookieJar>>,
    base_override: Option<String>,
}

impl HttpClient {
    pub fn new(account: &AccountConfig, proxy: &str) -> Result<Self> {
        let mut builder = Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(12))
            .pool_max_idle_per_host(0)
            .tcp_nodelay(true)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(USER_AGENT);
        let proxy = proxy.trim();
        if proxy.is_empty() {
            // 不继承环境变量里的代理，保证“留空 = 直连”的配置语义。
            builder = builder.no_proxy();
        } else {
            let p = Proxy::all(proxy)
                .map_err(|e| CoreError::Config(format!("代理地址无效（{proxy}）：{e}")))?;
            builder = builder.proxy(p);
        }
        let client = builder
            .build()
            .map_err(|e| CoreError::Config(format!("HTTP 客户端初始化失败：{e}")))?;
        Ok(Self {
            client,
            jar: Arc::new(Mutex::new(CookieJar::from_input(&account.cookies))),
            base_override: account
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.trim_end_matches('/').to_string()),
        })
    }

    pub fn jar(&self) -> CookieJar {
        self.jar.lock().map(|j| j.clone()).unwrap_or_default()
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        self.jar
            .lock()
            .ok()
            .and_then(|j| j.get(name).map(str::to_string))
    }

    pub fn resolve(&self, original: &str) -> String {
        resolve_url(self.base_override.as_deref(), original)
    }

    pub fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse> {
        self.request(Method::GET, url, headers, None)
    }

    pub fn get_retry(&self, url: &str, headers: &[(&str, &str)], attempts: usize) -> Result<HttpResponse> {
        let attempts = attempts.max(1);
        let mut last_err: Option<CoreError> = None;
        for i in 0..attempts {
            match self.get(url, headers) {
                Ok(resp) => {
                    if (resp.status == 429 || resp.status >= 500) && i + 1 < attempts {
                        std::thread::sleep(Duration::from_millis(400 * (i as u64 + 1)));
                        continue;
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    last_err = Some(e);
                    if i + 1 < attempts {
                        std::thread::sleep(Duration::from_millis(500 * (i as u64 + 1)));
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| CoreError::Network("请求失败".into())))
    }

    pub fn post_form(&self, url: &str, form: &[(&str, &str)], headers: &[(&str, &str)]) -> Result<HttpResponse> {
        let body = serde_urlencoded::to_string(form)
            .map_err(|e| CoreError::Config(format!("表单编码失败：{e}")))?;
        self.request(
            Method::POST,
            url,
            headers,
            Some((body.into_bytes(), "application/x-www-form-urlencoded; charset=UTF-8".to_string())),
        )
    }

    pub fn post_json(&self, url: &str, json: &serde_json::Value, headers: &[(&str, &str)]) -> Result<HttpResponse> {
        let body = serde_json::to_vec(json)?;
        self.request(
            Method::POST,
            url,
            headers,
            Some((body, "application/json; charset=UTF-8".to_string())),
        )
    }

    fn request(
        &self,
        method: Method,
        original_url: &str,
        headers: &[(&str, &str)],
        body: Option<(Vec<u8>, String)>,
    ) -> Result<HttpResponse> {
        // 手工跟跳转：chaoxing 系第一跳会下发新的 route/会话 cookie，
        // 后续跳必须带着它才认登录态。reqwest 内建跟随只在最终响应合并
        // 一次 Set-Cookie，中间跳的更新全丢，于是课程入口被弹回 passport。
        let mut cur = self.resolve(original_url);
        let mut cur_method = method;
        let mut resp = self.send_once(&cur_method, &cur, headers, body.as_ref())?;
        for _ in 0..12 {
            let status = resp.status().as_u16();
            let set_cookie: Vec<String> = resp
                .headers()
                .get_all(SET_COOKIE)
                .iter()
                .filter_map(|v| v.to_str().ok().map(str::to_string))
                .collect();
            if let Ok(mut jar) = self.jar.lock() {
                for value in &set_cookie {
                    jar.merge_set_cookie(value);
                }
            }
            if !(300..400).contains(&status) {
                let hdrs = resp.headers().clone();
                let bytes = resp.bytes().unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes).to_string();
                return Ok(HttpResponse {
                    status,
                    final_url: cur.clone(),
                    headers: hdrs,
                    text,
                    bytes: bytes.to_vec(),
                });
            }
            let Some(loc) = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
            else {
                let hdrs = resp.headers().clone();
                let bytes = resp.bytes().unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes).to_string();
                return Ok(HttpResponse {
                    status,
                    final_url: cur.clone(),
                    headers: hdrs,
                    text,
                    bytes: bytes.to_vec(),
                });
            };
            let next = if loc.contains("://") {
                loc
            } else {
                let base = Url::parse(&cur).map_err(|e| CoreError::Network(e.to_string()))?;
                base.join(&loc).map(|u| u.to_string()).unwrap_or(loc)
            };
            // 30x 之后按浏览器惯例转 GET、丢 body
            cur_method = Method::GET;
            cur = next;
            resp = self.send_once(&cur_method, &cur, headers, None)?;
        }
        let st = resp.status().as_u16();
        let hdrs = resp.headers().clone();
        let bytes = resp.bytes().unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes).to_string();
        Ok(HttpResponse {
            status: st,
            final_url: cur,
            headers: hdrs,
            text,
            bytes: bytes.to_vec(),
        })
    }

    fn send_once(
        &self,
        method: &Method,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&(Vec<u8>, String)>,
    ) -> Result<reqwest::blocking::Response> {
        let mut req = self.client.request(method.clone(), url);
        let mut has_accept = false;
        let mut has_lang = false;
        let mut has_ct = false;
        let mut has_ua = false;
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("accept") {
                has_accept = true;
            } else if k.eq_ignore_ascii_case("accept-language") {
                has_lang = true;
            } else if k.eq_ignore_ascii_case("content-type") {
                has_ct = true;
            } else if k.eq_ignore_ascii_case("user-agent") {
                has_ua = true;
            }
            req = req.header(*k, *v);
        }
        if !has_accept {
            req = req.header(ACCEPT, "*/*");
        }
        if !has_lang {
            req = req.header(ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9,en;q=0.8");
        }
        if !has_ua {
            req = req.header(UA_HEADER, USER_AGENT);
        }
        let cookie_header = self
            .jar
            .lock()
            .map(|j| j.header_value())
            .unwrap_or_default();
        if !cookie_header.is_empty() {
            req = req.header(COOKIE, cookie_header);
        }
        if let Some((bytes, content_type)) = body {
            if !has_ct {
                req = req.header(CONTENT_TYPE, content_type.clone());
            }
            req = req.body(bytes.clone());
        }
        Ok(req.send()?)
    }
}

/// 把原始 URL 的协议+主机替换成自定义前缀，路径与查询不动。
pub fn resolve_url(base_override: Option<&str>, original: &str) -> String {
    let Some(base) = base_override.map(str::trim).filter(|s| !s.is_empty()) else {
        return original.to_string();
    };
    let base = base.trim_end_matches('/');
    match Url::parse(original) {
        Ok(u) => {
            let mut rest = u.path().to_string();
            if let Some(q) = u.query() {
                rest.push('?');
                rest.push_str(q);
            }
            format!("{base}{rest}")
        }
        Err(_) => original.to_string(),
    }
}

/// RFC 3986 百分号编码（保留 A-Z a-z 0-9 - . _ ~）。
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 检测平台风控/登录页的通用标记。
pub fn looks_like_login(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("passport2.chaoxing.com/login")
        || lower.contains("passport.zhihuishu.com/login")
        || lower.contains("id=\"user_login\"")
        || (lower.contains("请先登录") || lower.contains("用户登录")) && lower.contains("login")
}

/// 把消息里可能出现的 Cookie 行脱敏（适配器不主动拼 Cookie，双保险）。
pub fn scrub_message(msg: &str) -> String {
    if msg.len() > 500 {
        format!("{}…", msg.chars().take(500).collect::<String>())
    } else {
        msg.to_string()
    }
}

pub fn header_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_override_keeps_path_and_query() {
        assert_eq!(
            resolve_url(Some("http://127.0.0.1:18080/"), "https://mooc1.chaoxing.com/mooc-ans/knowledge/cards?a=1&b=2"),
            "http://127.0.0.1:18080/mooc-ans/knowledge/cards?a=1&b=2"
        );
        assert_eq!(resolve_url(None, "https://x/y"), "https://x/y");
    }

    #[test]
    fn encode_keeps_unreserved() {
        assert_eq!(url_encode("a b/c?d=e&f"), "a%20b%2Fc%3Fd%3De%26f");
        assert_eq!(url_encode("中文"), "%E4%B8%AD%E6%96%87");
    }
}
