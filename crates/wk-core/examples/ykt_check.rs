//! 手工校验：用 config.json 拉雨课堂课程，打印每个视频任务的时长来源结果。
use wk_core::model::{AppConfig, Platform};
use wk_core::platform::yuketang::YuketangAdapter;
use wk_core::platform::PlatformAdapter;

fn main() {
    let raw = std::fs::read_to_string("E:/Hermes/wangke-helper/config.json").expect("read config");
    let cfg: AppConfig = serde_json::from_str(&raw).expect("parse config");
    let acc = cfg
        .accounts
        .iter()
        .find(|a| matches!(a.platform, Platform::Yuketang))
        .cloned()
        .expect("yuketang account");
    let adapter = YuketangAdapter;
    let courses = adapter.list_courses(&acc, &cfg.settings).expect("list");
    println!("courses: {}", courses.len());
    for c in &courses { println!("  NAME: {}", c.name); }
    let target = courses
        .iter()
        .find(|c| c.id.contains("31349898"))
        .cloned()
        .expect("taiji course");
    let course = adapter.load_course(&acc, &cfg.settings, &target).expect("load");
    let mut n = 0;
    for ch in &course.chapters {
        for t in &ch.tasks {
            n += 1;
            let dur = t.video.as_ref().map(|v| v.duration_secs).unwrap_or(0);
            println!("[{}] {} | {}s | done={}", ch.title, t.title, dur, t.completed);
            if n >= 5 {
                return;
            }
        }
    }
    println!("tasks printed: {n}");
}