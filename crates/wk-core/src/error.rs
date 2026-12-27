use thiserror::Error;

/// 内核统一错误类型。每种错误都带一句可以直接展示给用户的中文说明。
#[derive(Debug, Error, Clone)]
pub enum CoreError {
    #[error("网络请求失败：{0}")]
    Network(String),
    #[error("登录状态已失效，请重新复制 Cookie：{0}")]
    AuthExpired(String),
    #[error("触发平台验证码或风控，需要人工处理：{0}")]
    CaptchaRequired(String),
    #[error("平台接口返回错误：{0}")]
    Api(String),
    #[error("平台接口或页面结构已变化：{0}")]
    ApiChanged(String),
    #[error("平台限流或拒绝请求：{0}")]
    RateLimited(String),
    #[error("平台限制当前账号：{0}")]
    AccountBlocked(String),
    #[error("该操作暂不支持：{0}")]
    Unsupported(String),
    #[error("配置错误：{0}")]
    Config(String),
    #[error("本地存储失败：{0}")]
    Storage(String),
    #[error("解析失败：{0}")]
    Parse(String),
    #[error("任务已停止")]
    Cancelled,
}

impl CoreError {
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::Network(_) => "network",
            CoreError::AuthExpired(_) => "auth_expired",
            CoreError::CaptchaRequired(_) => "captcha_required",
            CoreError::Api(_) => "api_error",
            CoreError::ApiChanged(_) => "api_changed",
            CoreError::RateLimited(_) => "rate_limited",
            CoreError::AccountBlocked(_) => "account_blocked",
            CoreError::Unsupported(_) => "unsupported",
            CoreError::Config(_) => "config",
            CoreError::Storage(_) => "storage",
            CoreError::Parse(_) => "parse",
            CoreError::Cancelled => "cancelled",
        }
    }

    /// 是否属于“继续跑下去只会更糟”的错误。引擎据此中止当前账号剩余任务。
    pub fn is_fatal_for_account(&self) -> bool {
        matches!(
            self,
            CoreError::AuthExpired(_)
                | CoreError::CaptchaRequired(_)
                | CoreError::ApiChanged(_)
                | CoreError::Unsupported(_)
                | CoreError::AccountBlocked(_)
                | CoreError::Cancelled
        )
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Parse(format!("JSON 解析失败：{e}"))
    }
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Storage(e.to_string())
    }
}

impl From<reqwest::Error> for CoreError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            CoreError::Network("请求超时，请检查网络或代理".into())
        } else if e.is_connect() {
            CoreError::Network(format!("无法连接服务器：{e}"))
        } else {
            let mut msg = e.to_string();
            let mut src: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(&e);
            while let Some(s) = src {
                msg.push_str(" / ");
                msg.push_str(&s.to_string());
                src = s.source();
            }
            CoreError::Network(msg)
        }
    }
}
