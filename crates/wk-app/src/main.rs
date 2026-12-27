mod app;
use app::WangkeApp;
use std::sync::Arc;
use std::time::Duration;
use wk_core::{
    save_config, storage, AccountPlan, Engine, EngineEvent, LogLevel, Paths, RunRequest,
};

fn make_icon() -> egui::IconData {
    let size = 64u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            let px = x as f32;
            let py = y as f32;
            // rounded square mask
            let dx = (px - 31.5).abs();
            let dy = (py - 31.5).abs();
            let rad = 14.0f32;
            let inside = if dx <= 31.0 - rad || dy <= 31.0 - rad { dx <= 31.0 && dy <= 31.0 }
                else { (dx - (31.0 - rad)).powi(2) + (dy - (31.0 - rad)).powi(2) <= rad * rad };
            if inside {
                let t = (px + py) / 126.0;
                rgba[idx] = (64.0 + 36.0 * t) as u8;
                rgba[idx + 1] = (108.0 + 48.0 * t) as u8;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = 255;
            }
            if px >= 24.0 && px <= 45.0 {
                let half = (45.0 - px) * 0.62;
                if (py - 32.0).abs() <= half {
                    rgba[idx] = 255; rgba[idx + 1] = 255; rgba[idx + 2] = 255; rgba[idx + 3] = 255;
                }
            }
        }
    }
    egui::IconData { rgba, width: size, height: size }
}

fn print_help() {
    println!("wangke {} — 网课助手（学习通 / 智慧树 / 雨课堂 本地桌面客户端）", wk_core::VERSION);
    println!("用法:");
    println!("  wangke.exe                       打开桌面界面");
    println!("  wangke.exe --version             显示版本");
    println!("  wangke.exe --smoke               初始化/校验本地配置与目录后退出（用于验收）");
    println!("  wangke.exe --headless [--account 名称]   无界面运行配置中的全部或指定账号");
    println!("说明: 数据目录默认为 exe 所在目录，可用环境变量 WANKE_HOME 覆盖。");
}

fn run_smoke() -> i32 {
    let paths = Paths::portable();
    if let Err(e) = paths.ensure() {
        eprintln!("smoke failed: {e}");
        return 1;
    }
    let (cfg, warnings) = storage::load_config_or_default(&paths);
    if let Err(e) = save_config(&paths, &cfg) {
        eprintln!("smoke failed saving config: {e}");
        return 1;
    }
    println!("wangke {}", wk_core::VERSION);
    println!("root: {}", paths.root.display());
    println!("config: {}", paths.config_path.display());
    println!("progress: {}", paths.progress_path.display());
    println!("log: {}", paths.log_path.display());
    println!("accounts: {}", cfg.accounts.len());
    for w in warnings { println!("notice: {w}"); }
    println!("status: ok");
    0
}

fn run_headless(args: &[String]) -> i32 {
    let mut account_filter: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--account" || args[i] == "-a" {
            if i + 1 >= args.len() { eprintln!("--account 需要一个账号名称参数"); return 2; }
            account_filter = Some(args[i + 1].clone());
            i += 1;
        }
        i += 1;
    }
    let paths = Paths::portable();
    if let Err(e) = paths.ensure() { eprintln!("初始化目录失败：{e}"); return 2; }
    let (cfg, warnings) = storage::load_config_or_default(&paths);
    for w in warnings { println!("[notice] {w}"); }
    let accounts: Vec<AccountPlan> = cfg
        .accounts
        .iter()
        .filter(|a| account_filter.as_ref().map(|f| a.name == *f || a.id == *f).unwrap_or(true))
        .cloned()
        .map(|account| AccountPlan { account, courses: Vec::new() })
        .collect();
    if accounts.is_empty() {
        eprintln!("没有匹配的账号可运行（配置中共 {} 个账号）", cfg.accounts.len());
        return 2;
    }
    println!("wangke {} headless — {} 个账号", wk_core::VERSION, accounts.len());
    let settings = cfg.settings.sanitized();
    let handle = Engine::start(&paths, RunRequest { accounts }, settings);
    let mut summary = None;
    let mut cancelled = false;
    loop {
        match handle.receiver().recv_timeout(Duration::from_secs(3600)) {
            Ok(ev) => {
                match &ev {
                    EngineEvent::RunStarted { run_id, accounts } => println!("[run] {run_id} accounts={accounts}"),
                    EngineEvent::AccountStarted { account_name, platform, .. } => println!("[account] {account_name} ({platform}) 开始"),
                    EngineEvent::AccountNotice { level, message, .. } => println!("[{}] {message}", level_tag(*level)),
                    EngineEvent::AccountError { account_name, error, .. } => println!("[ERROR] {account_name}: {error}"),
                    EngineEvent::TaskStarted { title, duration_secs, start_secs, .. } => println!("[task] 《{title}》 时长 {duration_secs}s 从 {start_secs}s 开始"),
                    EngineEvent::TaskCompleted { title, .. } => println!("[OK] 《{title}》 平台已确认完成"),
                    EngineEvent::TaskSkipped { title, reason, .. } => println!("[skip] 《{title}》 {reason}"),
                    EngineEvent::TaskFailed { title, error, .. } => println!("[FAIL] 《{title}》 {error}"),
                    EngineEvent::AccountFinished { account_name, completed, failed, skipped, cancelled: c, .. } => println!("[account] {account_name} 结束 completed={completed} failed={failed} skipped={skipped} cancelled={c}"),
                    EngineEvent::RunFinished { summary: s, cancelled: c, .. } => {
                        println!("[done] completed={} failed={} skipped={} accounts_failed={} cancelled={}", s.completed, s.failed, s.skipped, s.accounts_failed, c);
                        summary = Some(s.clone());
                        cancelled = *c;
                        break;
                    }
                    EngineEvent::TaskProgress { .. } => {}
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // 心跳一直有事件；一小时无事件视为异常退出
                eprintln!("headless 超时：长时间没有事件");
                handle.stop();
                break;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    handle.join();
    match summary {
        Some(s) if s.failed == 0 && s.accounts_failed == 0 && !cancelled => 0,
        Some(_) => 1,
        None => 1,
    }
}

fn level_tag(l: LogLevel) -> &'static str {
    match l { LogLevel::Info => "info", LogLevel::Success => "ok", LogLevel::Warn => "warn", LogLevel::Error => "error" }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("wangke {}", wk_core::VERSION);
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return;
    }
    if args.iter().any(|a| a == "--smoke") {
        std::process::exit(run_smoke());
    }
    if args.iter().any(|a| a == "--headless") {
        std::process::exit(run_headless(&args));
    }
    let paths = Paths::portable();
    let _ = paths.ensure();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([1000.0, 680.0])
            .with_title("网课助手")
            .with_icon(Arc::new(make_icon())),
        ..Default::default()
    };
    let p = paths.clone();
    let result = eframe::run_native(
        "网课助手",
        options,
        Box::new(move |cc| Ok(Box::new(WangkeApp::new(cc, p)))),
    );
    if let Err(e) = result {
        eprintln!("启动界面失败：{e}");
        std::process::exit(1);
    }
}
