//! 手工校验（可选）：读取本地 config.json，对学习通账号逐课执行 check → list → load。
//!
//! 用法：
//!   cargo run -p wk-core --example cx_check -- <path/to/config.json>
//! 也可用环境变量 WANKE_CONFIG 指定配置，WANKE_ACCOUNT 按备注名或 id 选择账号。
//! 不会打印 Cookie；请勿把真实配置提交到仓库。
use std::path::PathBuf;
use wk_core::{AccountSession, AppConfig, Platform};

fn config_path() -> PathBuf {
    std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("WANKE_CONFIG").map(PathBuf::from))
        .unwrap_or_else(|| {
            eprintln!("用法: cargo run -p wk-core --example cx_check -- <config.json>");
            std::process::exit(2);
        })
}

fn main() {
    let path = config_path();
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("读取 {} 失败：{e}", path.display()));
    let cfg: AppConfig = serde_json::from_str(&raw).expect("config.json 解析失败");
    let filter = std::env::var("WANKE_ACCOUNT").ok();
    let acc = cfg
        .accounts
        .iter()
        .find(|a| {
            matches!(a.platform, Platform::Chaoxing)
                && filter.as_ref().map(|f| a.name == *f || a.id == *f).unwrap_or(true)
        })
        .cloned()
        .expect("配置里没有匹配的学习通账号");
    let session = AccountSession::new(&acc, &cfg.settings).expect("创建账号会话失败");
    let info = session.check_session().expect("check_session 失败");
    println!("account: {} | {}", acc.name, info.message);
    let courses = session.list_courses().expect("list_courses 失败");
    println!("courses: {}", courses.len());
    let mut ok = 0usize;
    let mut failed = 0usize;
    for c in &courses {
        match session.load_course(c) {
            Ok(loaded) => {
                let vids: usize = loaded
                    .chapters
                    .iter()
                    .flat_map(|ch| ch.tasks.iter())
                    .filter(|t| t.video.is_some())
                    .count();
                println!("OK   {:30} | {} 章 | {} 视频 | {}", c.name, loaded.chapters.len(), vids, loaded.detail);
                ok += 1;
            }
            Err(e) => {
                println!("FAIL {:30} | {}", c.name, e);
                failed += 1;
            }
        }
    }
    println!("summary: ok={ok} failed={failed}");
    if failed > 0 { std::process::exit(1); }
}
