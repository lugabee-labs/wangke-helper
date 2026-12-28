//! 网课助手核心库。
//!
//! - `platform`：学习通 / 智慧树 / 雨课堂 三个协议适配器
//! - `engine`：多账号后台调度、事件流、断点续播、每日上限
//! - `storage`：exe 同级的 config.json / data/progress.json / logs
//!
//! GUI 只需要依赖本 crate 的公开 API，不直接碰 HTTP 细节。

pub mod cancel;
pub mod cookies;
pub mod engine;
pub mod error;
pub mod http;
pub mod model;
pub mod platform;
pub mod storage;

pub use cancel::CancelToken;
pub use engine::{Engine, EngineHandle};
pub use error::{CoreError, Result};
pub use model::*;
pub use platform::{
    adapter_for, fetch_course, fetch_courses, probe_account, AccountSession, PlatformAdapter, WatchCtx,
    WatchOutcome, WatchProgress,
};
pub use storage::{save_config, Paths, ProgressStore};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
