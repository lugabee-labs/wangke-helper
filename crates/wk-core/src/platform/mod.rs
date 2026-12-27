use crate::cancel::CancelToken;
use crate::error::Result;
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
    /// 被每日上限/用户停止中途打断，进度已保存，下次可续播。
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

pub trait PlatformAdapter: Send + Sync {
    fn platform(&self) -> Platform;
    fn check_session(&self, account: &AccountConfig, settings: &Settings) -> Result<SessionInfo>;
    fn list_courses(&self, account: &AccountConfig, settings: &Settings) -> Result<Vec<Course>>;
    fn load_course(&self, account: &AccountConfig, settings: &Settings, course: &Course) -> Result<Course>;
    fn watch_video(&self, ctx: &mut WatchCtx<'_>) -> Result<WatchOutcome>;
}

pub fn adapter_for(platform: Platform) -> Box<dyn PlatformAdapter> {
    match platform {
        Platform::Chaoxing => Box::new(chaoxing::ChaoxingAdapter),
        Platform::Zhihuishu => Box::new(zhihuishu::ZhihuishuAdapter),
        Platform::Yuketang => Box::new(yuketang::YuketangAdapter),
    }
}

/// 轻量登录检测：给界面的“检测登录”按钮和保存前校验使用。
pub fn probe_account(account: &AccountConfig, settings: &Settings) -> Result<SessionInfo> {
    let adapter = adapter_for(account.platform);
    adapter.check_session(account, &settings.sanitized())
}

/// 拉取某账号的课程列表。
pub fn fetch_courses(account: &AccountConfig, settings: &Settings) -> Result<Vec<Course>> {
    let adapter = adapter_for(account.platform);
    adapter.list_courses(account, &settings.sanitized())
}

/// 拉取某门课的章节与任务点。
pub fn fetch_course(account: &AccountConfig, settings: &Settings, course: &Course) -> Result<Course> {
    let adapter = adapter_for(account.platform);
    adapter.load_course(account, &settings.sanitized(), course)
}
