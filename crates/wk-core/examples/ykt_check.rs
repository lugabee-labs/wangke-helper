//! 手工校验（可选）：读取本地 config.json，对雨课堂账号执行 check → list → load，
//! 打印课程名（用于核对学校域的 course.name 回退）与视频时长来源（API / mvhd / size_estimate / fallback）。
//!
//! 用法：
//!   cargo run -p wk-core --example ykt_check -- <path/to/config.json>
//! 可用环境变量：WANKE_CONFIG、WANKE_ACCOUNT（备注名或 id）、WANKE_COURSE（课名子串，默认第一门）、WANKE_LIMIT（打印视频数，默认 10）。
use std::path::PathBuf;
use wk_core::{AccountSession, AppConfig, Platform};

fn config_path() -> PathBuf {
    std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("WANKE_CONFIG").map(PathBuf::from))
        .unwrap_or_else(|| {
            eprintln!("用法: cargo run -p wk-core --example ykt_check -- <config.json>");
            std::process::exit(2);
        })
}

fn main() {
    let path = config_path();
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("读取 {} 失败：{e}", path.display()));
    let cfg: AppConfig = serde_json::from_str(&raw).expect("config.json 解析失败");
    let account_filter = std::env::var("WANKE_ACCOUNT").ok();
    let acc = cfg
        .accounts
        .iter()
        .find(|a| {
            matches!(a.platform, Platform::Yuketang)
                && account_filter.as_ref().map(|f| a.name == *f || a.id == *f).unwrap_or(true)
        })
        .cloned()
        .expect("配置里没有匹配的雨课堂账号");
    let session = AccountSession::new(&acc, &cfg.settings).expect("创建账号会话失败");
    let info = session.check_session().expect("check_session 失败");
    println!("account: {} | {}", acc.name, info.message);
    let courses = session.list_courses().expect("list_courses 失败");
    println!("courses: {}", courses.len());
    for c in &courses {
        println!("  NAME: {} [{}]", c.name, c.id);
    }
    if courses.is_empty() {
        return;
    }
    let course_filter = std::env::var("WANKE_COURSE").unwrap_or_default();
    let target = courses
        .iter()
        .find(|c| course_filter.is_empty() || c.name.contains(&course_filter) || c.id.contains(&course_filter))
        .unwrap_or(&courses[0])
        .clone();
    let course = session.load_course(&target).expect("load_course 失败");
    println!("course: {} | {} | {}", course.name, course.detail, course.teacher.clone().unwrap_or_default());
    let limit: usize = std::env::var("WANKE_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let mut printed = 0usize;
    let mut total = 0usize;
    for ch in &course.chapters {
        for t in &ch.tasks {
            total += 1;
            if let Some(v) = &t.video {
                if printed < limit {
                    let source = v.context.get("duration_source").map(String::as_str).unwrap_or("unknown");
                    println!("[{}] {} | {}s | source={} | done={} | {}", ch.title, t.title, v.duration_secs, source, t.completed, t.detail);
                    printed += 1;
                }
            }
        }
    }
    println!("videos: total={total} printed={printed}");
}
