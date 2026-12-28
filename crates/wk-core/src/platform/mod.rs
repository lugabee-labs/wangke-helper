use crate::cancel::CancelToken;
use crate::error::Result;
use crate::http::HttpClient;
use crate::model::{AccountConfig, Course, Platform, SessionInfo, Settings, VideoTask};

pub mod chaoxing;
pub mod zhihuishu;
pub mod yuketang;

/// 适配器上报给引擎的一次进度变化。
#[derive(Clone, Debug)]
pub struct WatchProgress {
    pub played_secs: u64,
    pub duration_secs: u64,
    pub message: String,
}

/// 单个视频任务的最终结果。
#[derive(Clone, Debug)]
pub struct WatchOutcome {
    /// 平台明确判定该任务点已通过。
    pub completed: bool,
    /// 被每日上限/用户停止中途打断，或平台确认接口不可用而无法自动确认；
    /// 进度已保存，下次可续播/人工核对。引擎不计为失败。
    pub paused: bool,
    pub played_secs: u64,
    pub message: String,
}

pub struct WatchCtx<'a> {
    pub account: &'a AccountConfig,
    pub settings: &'a Settings,
    pub course: &'a Course,
    pub video: &'a VideoTask,
    /// 本地记录的已观看秒数，适配器可结合平台返回的续播点使用。
    pub start_secs: u64,
    /// 本次最多还能观看多少秒（每日上限扣掉今天已用），None = 不限制。
    pub max_additional_secs: Option<u64>,
    pub cancel: &'a CancelToken,
    pub on_progress: &'a mut dyn FnMut(WatchProgress),
}

/// 平台协议适配器。适配器本身无状态：所有网络与会话状态由调用方传入的
/// [`HttpClient`] 持有（见 [`AccountSession`]），因此同一个适配器可以服务多个账号。
pub trait PlatformAdapter: Send + Sync {
    fn platform(&self) -> Platform;
    fn check_session(&self, http: &HttpClient, account: &AccountConfig, settings: &Settings) -> Result<SessionInfo>;
    fn list_courses(&self, http: &HttpClient, account: &AccountConfig, settings: &Settings) -> Result<Vec<Course>>;
    fn load_course(
        &self,
        http: &HttpClient,
        account: &AccountConfig,
        settings: &Settings,
        course: &Course,
    ) -> Result<Course>;
    fn watch_video(&self, http: &HttpClient, ctx: &mut WatchCtx<'_>) -> Result<WatchOutcome>;
}

pub fn adapter_for(platform: Platform) -> Box<dyn PlatformAdapter> {
    match platform {
        Platform::Chaoxing => Box::new(chaoxing::ChaoxingAdapter),
        Platform::Zhihuishu => Box::new(zhihuishu::ZhihuishuAdapter),
        Platform::Yuketang => Box::new(yuketang::YuketangAdapter),
    }
}

/// 一个账号在一次运行（或一次界面操作）内的会话：
/// 持有账号自己的 `HttpClient`（含 CookieJar）、账号配置快照与设置。
///
/// - 同一 `AccountSession` 内的 `check_session` → `list_courses` → `load_course` → `watch_video`
///   共享逐跳累积的 Set-Cookie，解决“每次方法调用都从 config 冷启动 cookie jar”导致的会话粘性丢失；
/// - 不同账号各有自己的 `AccountSession`，Cookie 互不串扰；
/// - 生命周期为一次 run，账号结束即丢弃；不把运行时学到的 Set-Cookie 写回 `config.json`。
pub struct AccountSession {
    adapter: Box<dyn PlatformAdapter>,
    http: HttpClient,
    account: AccountConfig,
    settings: Settings,
}

impl AccountSession {
    pub fn new(account: &AccountConfig, settings: &Settings) -> Result<Self> {
        let settings = settings.sanitized();
        let http = HttpClient::new(account, &settings.proxy)?;
        Ok(Self {
            adapter: adapter_for(account.platform),
            http,
            account: account.clone(),
            settings,
        })
    }

    pub fn platform(&self) -> Platform {
        self.account.platform
    }

    pub fn account(&self) -> &AccountConfig {
        &self.account
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    pub fn adapter(&self) -> &dyn PlatformAdapter {
        self.adapter.as_ref()
    }

    pub fn check_session(&self) -> Result<SessionInfo> {
        self.adapter.check_session(&self.http, &self.account, &self.settings)
    }

    pub fn list_courses(&self) -> Result<Vec<Course>> {
        self.adapter.list_courses(&self.http, &self.account, &self.settings)
    }

    pub fn load_course(&self, course: &Course) -> Result<Course> {
        self.adapter.load_course(&self.http, &self.account, &self.settings, course)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn watch_video(
        &self,
        course: &Course,
        video: &VideoTask,
        start_secs: u64,
        max_additional_secs: Option<u64>,
        cancel: &CancelToken,
        on_progress: &mut dyn FnMut(WatchProgress),
    ) -> Result<WatchOutcome> {
        let mut ctx = WatchCtx {
            account: &self.account,
            settings: &self.settings,
            course,
            video,
            start_secs,
            max_additional_secs,
            cancel,
            on_progress,
        };
        self.adapter.watch_video(&self.http, &mut ctx)
    }
}

/// 轻量登录检测：给界面的“检测登录”按钮和保存前校验使用（一次性会话）。
pub fn probe_account(account: &AccountConfig, settings: &Settings) -> Result<SessionInfo> {
    AccountSession::new(account, settings)?.check_session()
}

/// 拉取某账号的课程列表（一次性会话；一次调用内的所有跳转共享 CookieJar）。
pub fn fetch_courses(account: &AccountConfig, settings: &Settings) -> Result<Vec<Course>> {
    AccountSession::new(account, settings)?.list_courses()
}

/// 拉取某门课的章节与任务点（一次性会话；一次调用内的所有请求共享 CookieJar）。
pub fn fetch_course(account: &AccountConfig, settings: &Settings, course: &Course) -> Result<Course> {
    AccountSession::new(account, settings)?.load_course(course)
}
