//! 手工校验：学习通逐课 load_course，打印每门课结果或错误。
use wk_core::model::{AppConfig, Platform};
use wk_core::platform::chaoxing::ChaoxingAdapter;
use wk_core::platform::PlatformAdapter;

fn main() {
    let raw = std::fs::read_to_string("E:/Hermes/wangke-helper/config.json").expect("read config");
    let cfg: AppConfig = serde_json::from_str(&raw).expect("parse config");
    let acc = cfg
        .accounts
        .iter()
        .find(|a| matches!(a.platform, Platform::Chaoxing))
        .cloned()
        .expect("chaoxing account");
    let adapter = ChaoxingAdapter;
    let session = adapter.check_session(&acc, &cfg.settings).expect("session");
    println!("session: {}", session.message);
    let courses = adapter.list_courses(&acc, &cfg.settings).expect("list");
    println!("courses: {}", courses.len());
    for c in &courses {
        match adapter.load_course(&acc, &cfg.settings, c) {
            Ok(loaded) => {
                let vids: usize = loaded
                    .chapters
                    .iter()
                    .flat_map(|ch| ch.tasks.iter())
                    .filter(|t| t.video.is_some())
                    .count();
                println!("OK   {:30} | {} 章 | {} 视频 | {}", c.name, loaded.chapters.len(), vids, loaded.detail);
            }
            Err(e) => println!("FAIL {:30} | {}", c.name, e),
        }
    }
}