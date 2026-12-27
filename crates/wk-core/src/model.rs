use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// 支持的学习平台。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Chaoxing,
    Zhihuishu,
    Yuketang,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Chaoxing, Platform::Zhihuishu, Platform::Yuketang];

    pub fn id(self) -> &'static str {
        match self {
            Platform::Chaoxing => "chaoxing",
            Platform::Zhihuishu => "zhihuishu",
            Platform::Yuketang => "yuketang",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Platform::Chaoxing => "学习通",
            Platform::Zhihuishu => "智慧树",
            Platform::Yuketang => "雨课堂",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Platform::Chaoxing => "超星",
            Platform::Zhihuishu => "知到",
            Platform::Yuketang => "雨课堂",
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AccountConfig {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    /// 浏览器复制出来的整段 Cookie（`a=b; c=d`），或仅 `a=b` 形式。
    #[serde(default)]
    pub cookies: String,
    /// 雨课堂学校子域（如 `ustc.yuketang.cn`）或自定义学习地址。
    #[serde(default)]
    pub school_domain: String,
    /// 仅用于本地 mock / 镜像调试：把请求的协议+主机替换成这个前缀，路径与查询保持原样。
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(flatten, default)]
    pub unknown: Map<String, Value>,
}

impl AccountConfig {
    pub fn new(platform: Platform, name: impl Into<String>, cookies: impl Into<String>) -> Self {
        let now = chrono::Utc::now().timestamp_millis();
        let salt: u16 = rand::random();
        Self {
            id: format!("acc-{now:x}-{salt:04x}"),
            name: name.into(),
            platform,
            cookies: cookies.into(),
            school_domain: String::new(),
            base_url: None,
            unknown: Map::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    /// 播放倍速，1.0–2.0。平台允许的上限是 2×，更高的值有被回滚风险。
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// 每日学习上限（分钟），0 = 不限制。
    #[serde(default)]
    pub daily_limit_minutes: u32,
    /// 活跃时段，如 `08:00-23:00`，支持跨午夜 `22:00-06:00`；留空表示全天。
    #[serde(default = "default_active_hours")]
    pub active_hours: String,
    /// 同时跑几个账号，1–8。
    #[serde(default = "default_concurrency")]
    pub max_concurrency: usize,
    /// 请求间隔（毫秒），用于给平台请求留出余地。
    #[serde(default = "default_request_gap")]
    pub request_gap_ms: u64,
    /// HTTP 代理，如 `http://127.0.0.1:7897`；留空为直连。
    #[serde(default)]
    pub proxy: String,
    /// 覆盖适配器默认心跳间隔（秒）。仅调试/测试用，留空走平台默认。
    #[serde(default)]
    pub heartbeat_interval_secs: Option<u64>,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(flatten, default)]
    pub unknown: Map<String, Value>,
}

fn default_speed() -> f32 {
    1.0
}
fn default_active_hours() -> String {
    "00:00-23:59".to_string()
}
fn default_concurrency() -> usize {
    2
}
fn default_request_gap() -> u64 {
    500
}
fn default_log_level() -> String {
    "info".to_string()
}
fn default_theme() -> String {
    "dark".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            speed: default_speed(),
            daily_limit_minutes: 0,
            active_hours: default_active_hours(),
            max_concurrency: default_concurrency(),
            request_gap_ms: default_request_gap(),
            proxy: String::new(),
            heartbeat_interval_secs: None,
            log_level: default_log_level(),
            theme: default_theme(),
            unknown: Map::new(),
        }
    }
}

impl Settings {
    /// 把设置夹到安全范围，防止手改 config.json 写出极端值。
    pub fn sanitized(&self) -> Self {
        let mut s = self.clone();
        if !s.speed.is_finite() {
            s.speed = 1.0;
        }
        s.speed = s.speed.clamp(1.0, 2.0);
        s.max_concurrency = s.max_concurrency.clamp(1, 8);
        s.request_gap_ms = s.request_gap_ms.min(30_000);
        if let Some(h) = s.heartbeat_interval_secs {
            s.heartbeat_interval_secs = Some(h.clamp(1, 600));
        }
        s.proxy = s.proxy.trim().to_string();
        s
    }

    /// 解析活跃时段为当日分钟区间；无法解析或留空返回 None（表示全天）。
    pub fn active_window(&self) -> Option<(u16, u16)> {
        parse_active_hours(&self.active_hours)
    }
}

/// 解析 `HH:MM-HH:MM`，返回 (开始分钟, 结束分钟)，允许跨午夜；`start == end` 视为全天。
pub fn parse_active_hours(spec: &str) -> Option<(u16, u16)> {
    let spec = spec.trim();
    if spec.is_empty() || spec.eq_ignore_ascii_case("always") {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    fn hm(s: &str) -> Option<u16> {
        let (h, m) = s.trim().split_once(':')?;
        let h: u16 = h.parse().ok()?;
        let m: u16 = m.parse().ok()?;
        if h > 24 || m > 59 || (h == 24 && m != 0) {
            return None;
        }
        Some(h * 60 + m)
    }
    let start = hm(a)?;
    let end = hm(b)?;
    if start == end {
        return None;
    }
    Some((start, end))
}

/// 当前时间是否在活跃时段内。
pub fn in_active_window(window: Option<(u16, u16)>, now: chrono::DateTime<chrono::Local>) -> bool {
    let Some((start, end)) = window else {
        return true;
    };
    use chrono::Timelike;
    let m = (now.hour() * 60 + now.minute()) as u16;
    if start < end {
        m >= start && m < end
    } else {
        m >= start || m < end
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub accounts: Vec<AccountConfig>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(flatten, default)]
    pub unknown: Map<String, Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            accounts: Vec::new(),
            settings: Settings::default(),
            unknown: Map::new(),
        }
    }
}

impl AppConfig {
    pub fn sanitized(&self) -> Self {
        let mut c = self.clone();
        c.settings = c.settings.sanitized();
        c
    }

    pub fn account(&self, id: &str) -> Option<&AccountConfig> {
        self.accounts.iter().find(|a| a.id == id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    pub ok: bool,
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub user_id: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Course {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub teacher: Option<String>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    /// 平台侧课程总进度（0.0–1.0），未知为 None。
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Chapter {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub pending_count: Option<u32>,
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Video,
    Document,
    Quiz,
    Other,
}

impl TaskKind {
    pub fn label(self) -> &'static str {
        match self {
            TaskKind::Video => "视频",
            TaskKind::Document => "文档",
            TaskKind::Quiz => "测验",
            TaskKind::Other => "其他",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub kind: TaskKind,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub video: Option<VideoTask>,
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct VideoTask {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub duration_secs: u64,
    #[serde(default)]
    pub completed: bool,
    /// 适配器需要的全部上下文（objectId, jobid, otherInfo, jtoken, reportUrl, defaults…）。
    #[serde(default)]
    pub context: BTreeMap<String, String>,
}

impl VideoTask {
    pub fn ctx(&self, key: &str) -> Option<&str> {
        self.context.get(key).map(|s| s.as_str())
    }
}

impl TaskKind {
    pub const fn default_kind() -> Self {
        TaskKind::Other
    }
}

impl Default for TaskKind {
    fn default() -> Self {
        TaskKind::Other
    }
}

/// 用户选中的一门课。`task_ids = None` 表示该课程全部未完成视频。
#[derive(Clone, Debug)]
pub struct CoursePlan {
    pub course: Course,
    pub task_ids: Option<Vec<String>>,
}

/// 一个账号的运行计划。`courses` 为空表示“该账号下全部课程都自动拉取并播放”。
#[derive(Clone, Debug)]
pub struct AccountPlan {
    pub account: AccountConfig,
    pub courses: Vec<CoursePlan>,
}

#[derive(Clone, Debug)]
pub struct RunRequest {
    pub accounts: Vec<AccountPlan>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct RunSummary {
    pub accounts_total: usize,
    pub accounts_failed: usize,
    pub completed: usize,
    pub failed: usize,
    pub skipped: usize,
}

/// 引擎通过通道发给界面的实时事件。
#[derive(Clone, Debug)]
pub enum EngineEvent {
    RunStarted {
        run_id: String,
        accounts: usize,
    },
    AccountStarted {
        account_id: String,
        account_name: String,
        platform: Platform,
    },
    AccountNotice {
        account_id: String,
        level: LogLevel,
        message: String,
    },
    AccountError {
        account_id: String,
        account_name: String,
        error: String,
    },
    TaskStarted {
        account_id: String,
        course_name: String,
        task_id: String,
        title: String,
        duration_secs: u64,
        start_secs: u64,
    },
    TaskProgress {
        account_id: String,
        task_id: String,
        title: String,
        progress: f32,
        played_secs: u64,
        duration_secs: u64,
        message: String,
    },
    TaskCompleted {
        account_id: String,
        task_id: String,
        title: String,
    },
    TaskSkipped {
        account_id: String,
        task_id: String,
        title: String,
        reason: String,
    },
    TaskFailed {
        account_id: String,
        task_id: String,
        title: String,
        error: String,
    },
    AccountFinished {
        account_id: String,
        account_name: String,
        completed: usize,
        failed: usize,
        skipped: usize,
        cancelled: bool,
    },
    RunFinished {
        run_id: String,
        summary: RunSummary,
        cancelled: bool,
    },
}
