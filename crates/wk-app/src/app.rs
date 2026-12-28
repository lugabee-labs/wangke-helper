use eframe::egui::{self, Align, Align2, Color32, FontFamily, FontId, Layout, Margin, RichText, Rounding, ScrollArea, Sense, Stroke, TextStyle, Vec2};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use wk_core::cookies::mask_cookie_input;
use wk_core::{
    fetch_course, fetch_courses, probe_account, save_config, AccountConfig, AccountPlan, AppConfig,
    CancelToken, CoreError, Course, CoursePlan, Engine, EngineEvent, EngineHandle, LogLevel, Paths,
    Platform, RunRequest, RunSummary, SessionInfo, Settings, TaskKind,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page { Accounts, Courses, Run, Settings, Help }

enum BgMsg {
    Probe { account_id: String, result: Result<SessionInfo, CoreError> },
    Courses { account_id: String, result: Result<Vec<Course>, CoreError> },
    CourseLoaded { account_id: String, course_id: String, result: Result<Course, CoreError> },
}

struct Toast { text: String, error: bool, at: Instant }
struct LogEntry { time: String, level: LogLevel, text: String }

#[derive(Default)]
struct ProbeUi { checking: bool, ok: Option<bool>, message: String }

#[derive(Default)]
struct CoursesUi {
    loading: bool,
    loaded_once: bool,
    error: Option<String>,
    courses: Vec<Course>,
    loaded: HashMap<String, Course>,
    loading_course: Option<String>,
    selected: HashSet<String>,
    course_errors: HashMap<String, String>,
}

struct AccountDraft {
    platform: Platform,
    name: String,
    cookies: String,
    school_domain: String,
    show_cookie: bool,
}
impl Default for AccountDraft {
    fn default() -> Self {
        Self { platform: Platform::Chaoxing, name: String::new(), cookies: String::new(), school_domain: String::new(), show_cookie: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunStatus { Running, Completed, Skipped, Failed }

struct RunTaskUi {
    account_id: String,
    task_id: String,
    title: String,
    course_name: String,
    duration_secs: u64,
    played_secs: u64,
    progress: f32,
    status: RunStatus,
    message: String,
}

#[derive(Clone)]
struct Palette {
    bg: Color32, sidebar: Color32, panel: Color32, card: Color32, card_alt: Color32, border: Color32,
    text: Color32, muted: Color32, faint: Color32, accent: Color32, accent_hover: Color32, accent_soft: Color32,
    success: Color32, success_soft: Color32, warn: Color32, warn_soft: Color32, danger: Color32, danger_soft: Color32,
    input: Color32, white: Color32, black: Color32,
}

fn rgb(hex: u32) -> Color32 { Color32::from_rgb(((hex >> 16) & 0xff) as u8, ((hex >> 8) & 0xff) as u8, (hex & 0xff) as u8) }

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: rgb(0x0D1119), sidebar: rgb(0x111723), panel: rgb(0x141B29), card: rgb(0x182132), card_alt: rgb(0x1D283C),
            border: rgb(0x2A3750), text: rgb(0xE9EEF7), muted: rgb(0x94A3BC), faint: rgb(0x64738C),
            accent: rgb(0x5B8DFF), accent_hover: rgb(0x4778F0), accent_soft: rgb(0x1C2C4D),
            success: rgb(0x3DD6A3), success_soft: rgb(0x12352D), warn: rgb(0xFFB454), warn_soft: rgb(0x3A2A12),
            danger: rgb(0xFF6B78), danger_soft: rgb(0x3D1E24), input: rgb(0x0F1622), white: rgb(0xFFFFFF), black: rgb(0x0A0E15),
        }
    } else {
        Palette {
            bg: rgb(0xF3F5FA), sidebar: rgb(0xFFFFFF), panel: rgb(0xFFFFFF), card: rgb(0xFFFFFF), card_alt: rgb(0xF7F9FD),
            border: rgb(0xDDE3EF), text: rgb(0x182033), muted: rgb(0x66738C), faint: rgb(0x95A1B7),
            accent: rgb(0x3568F0), accent_hover: rgb(0x2B57D0), accent_soft: rgb(0xE7EEFF),
            success: rgb(0x168A5B), success_soft: rgb(0xE1F5EC), warn: rgb(0xB8730A), warn_soft: rgb(0xFFF3D9),
            danger: rgb(0xD14343), danger_soft: rgb(0xFDE8E8), input: rgb(0xF5F7FB), white: rgb(0xFFFFFF), black: rgb(0x0A0E15),
        }
    }
}

fn platform_color(p: Platform) -> Color32 {
    match p { Platform::Chaoxing => rgb(0xFF8A65), Platform::Zhihuishu => rgb(0x35C98E), Platform::Yuketang => rgb(0x5B9DFF) }
}

pub struct WangkeApp {
    paths: Paths,
    config: AppConfig,
    page: Page,
    bg_tx: Sender<BgMsg>,
    bg_rx: Receiver<BgMsg>,
    probe: HashMap<String, ProbeUi>,
    courses_ui: HashMap<String, CoursesUi>,
    selected_account: Option<String>,
    show_add: bool,
    draft: AccountDraft,
    engines: Vec<EngineHandle>,
    /// run_id → 本次 run 预留/占用的账号 id；RunFinished 时兜底释放 running_accounts。
    run_accounts: HashMap<String, Vec<String>>,
    run_tasks: Vec<RunTaskUi>,
    logs: Vec<LogEntry>,
    last_summary: Option<RunSummary>,
    running_accounts: HashSet<String>,
    toast: Option<Toast>,
    fonts_loaded: bool,
    request_repaint_until: Option<Instant>,
    help_open: HelpSection,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HelpSection { Start, Chaoxing, Zhihuishu, Yuketang, Limits, Faq }

impl WangkeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: Paths) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        let mut loaded = false;
        for p in ["C:/Windows/Fonts/msyh.ttc", "C:/Windows/Fonts/msyh.ttf", "C:/Windows/Fonts/simhei.ttf", "C:/Windows/Fonts/Deng.ttf", "C:/Windows/Fonts/simsun.ttc"] {
            if let Ok(bytes) = fs::read(p) {
                fonts.font_data.insert("zh".into(), egui::FontData::from_owned(bytes));
                fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "zh".into());
                fonts.families.entry(egui::FontFamily::Monospace).or_default().push("zh".into());
                loaded = true;
                break;
            }
        }
        cc.egui_ctx.set_fonts(fonts);
        let (config, warnings) = wk_core::storage::load_config_or_default(&paths);
        let (bg_tx, bg_rx) = mpsc::channel();
        let mut app = Self {
            paths, config, page: Page::Accounts, bg_tx, bg_rx, probe: HashMap::new(), courses_ui: HashMap::new(),
            selected_account: None, show_add: false, draft: AccountDraft::default(), engines: Vec::new(), run_accounts: HashMap::new(), run_tasks: Vec::new(),
            logs: Vec::new(), last_summary: None, running_accounts: HashSet::new(), toast: None, fonts_loaded: loaded,
            request_repaint_until: None, help_open: HelpSection::Start,
        };
        for w in warnings {
            app.push_log(LogLevel::Warn, &w);
            if app.toast.is_none() { app.toast = Some(Toast { text: w, error: false, at: Instant::now() }); }
        }
        if !loaded {
            app.push_log(LogLevel::Warn, "未找到系统中文字体（msyh.ttc/simhei.ttf），界面中文可能显示为方块");
        }
        app
    }

    fn push_log(&mut self, level: LogLevel, text: &str) {
        let text = text.replace(['\r', '\n'], " ");
        let time = chrono::Local::now().format("%H:%M:%S").to_string();
        let line = format!("[{time}] {:?} {}", level, text);
        let _ = wk_core::storage::append_log(&self.paths, &line);
        self.logs.push(LogEntry { time, level, text });
        if self.logs.len() > 1200 { let drain = self.logs.len() - 1000; self.logs.drain(0..drain); }
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        self.push_log(if error { LogLevel::Error } else { LogLevel::Success }, &text);
        self.toast = Some(Toast { text, error, at: Instant::now() });
    }

    fn save_now(&mut self, ok_msg: Option<&str>) -> bool {
        match save_config(&self.paths, &self.config) {
            Ok(()) => { if let Some(m)=ok_msg { self.notify(m, false); } true }
            Err(e) => { self.notify(format!("保存配置失败：{e}"), true); false }
        }
    }

    fn spawn_probe(&mut self, ctx: &egui::Context, account: AccountConfig) {
        let id = account.id.clone();
        self.probe.insert(id.clone(), ProbeUi { checking: true, ok: None, message: "正在检测登录…".into() });
        let tx = self.bg_tx.clone();
        let settings = self.config.settings.sanitized();
        thread::spawn(move || {
            let result = probe_account(&account, &settings);
            let _ = tx.send(BgMsg::Probe { account_id: id, result });
        });
        self.request_repaint_until = Some(Instant::now() + Duration::from_secs(1));
        ctx.request_repaint_after(Duration::from_millis(120));
    }

    fn spawn_courses(&mut self, ctx: &egui::Context, account_id: &str) {
        let Some(acc) = self.config.account(account_id).cloned() else { return; };
        let state = self.courses_ui.entry(account_id.to_string()).or_default();
        state.loading = true; state.loaded_once = true; state.error = None; state.courses.clear(); state.loaded.clear();
        state.loading_course = None; state.selected.clear(); state.course_errors.clear();
        let tx = self.bg_tx.clone();
        let settings = self.config.settings.sanitized();
        let id = account_id.to_string();
        thread::spawn(move || {
            let result = fetch_courses(&acc, &settings);
            let _ = tx.send(BgMsg::Courses { account_id: id, result });
        });
        ctx.request_repaint_after(Duration::from_millis(150));
    }

    fn spawn_load_course(&mut self, ctx: &egui::Context, account_id: &str, course: Course) {
        let Some(acc) = self.config.account(account_id).cloned() else { return; };
        let state = self.courses_ui.entry(account_id.to_string()).or_default();
        state.loading_course = Some(course.id.clone());
        state.course_errors.remove(&course.id);
        let tx = self.bg_tx.clone();
        let settings = self.config.settings.sanitized();
        let account_id = account_id.to_string();
        let course_id = course.id.clone();
        thread::spawn(move || {
            let result = fetch_course(&acc, &settings, &course);
            let _ = tx.send(BgMsg::CourseLoaded { account_id, course_id, result });
        });
        ctx.request_repaint_after(Duration::from_millis(150));
    }

    fn poll_background(&mut self) {
        let mut msgs = Vec::new();
        while let Ok(m) = self.bg_rx.try_recv() { msgs.push(m); }
        for msg in msgs {
            match msg {
                BgMsg::Probe { account_id, result } => {
                    let name = self.config.account(&account_id).map(|a| a.name.clone()).unwrap_or_else(|| "账号".into());
                    match result {
                        Ok(info) => {
                            self.probe.insert(account_id.clone(), ProbeUi { checking: false, ok: Some(true), message: info.message.clone() });
                            self.push_log(LogLevel::Success, &format!("[{name}] 登录检测通过：{}", info.message));
                        }
                        Err(e) => {
                            self.probe.insert(account_id.clone(), ProbeUi { checking: false, ok: Some(false), message: e.to_string() });
                            self.push_log(LogLevel::Error, &format!("[{name}] 登录检测失败：{e}"));
                        }
                    }
                }
                BgMsg::Courses { account_id, result } => {
                    let name = self.config.account(&account_id).map(|a| a.name.clone()).unwrap_or_else(|| "账号".into());
                    match result {
                        Ok(list) => {
                            let n = list.len();
                            let st = self.courses_ui.entry(account_id).or_default();
                            st.loading = false; st.error = None; st.courses = list; st.loaded_once = true;
                            self.push_log(LogLevel::Info, &format!("[{name}] 获取到 {n} 门课程"));
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let st = self.courses_ui.entry(account_id).or_default();
                            st.loading = false; st.error = Some(msg.clone());
                            self.push_log(LogLevel::Error, &format!("[{name}] 获取课程失败：{msg}"));
                        }
                    }
                }
                BgMsg::CourseLoaded { account_id, course_id, result } => {
                    let st = self.courses_ui.entry(account_id).or_default();
                    if st.loading_course.as_deref() == Some(course_id.as_str()) { st.loading_course = None; }
                    match result {
                        Ok(loaded) => {
                            let n_videos: usize = loaded.chapters.iter().flat_map(|c| c.tasks.iter()).filter(|t| t.kind == TaskKind::Video).count();
                            let title = loaded.name.clone();
                            st.course_errors.remove(&course_id);
                            st.loaded.insert(course_id.clone(), loaded.clone());
                            if let Some(item) = st.courses.iter_mut().find(|c| c.id == course_id) {
                                item.chapters = loaded.chapters.clone(); item.progress = loaded.progress; item.detail = loaded.detail.clone(); item.teacher = loaded.teacher.clone();
                            }
                            self.push_log(LogLevel::Info, &format!("已加载《{title}》：{} 个章节，{} 个视频任务", loaded.chapters.len(), n_videos));
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            st.course_errors.insert(course_id, msg.clone());
                            self.push_log(LogLevel::Error, &format!("加载章节失败：{msg}"));
                        }
                    }
                }
            }
        }
    }

    fn poll_engine(&mut self) {
        // 多 run 并存：逐个 handle 排空事件；线程结束（Disconnected）即收尸 join。
        let mut events: Vec<EngineEvent> = Vec::new();
        let mut dead: Vec<usize> = Vec::new();
        for (i, h) in self.engines.iter().enumerate() {
            loop {
                match h.receiver().try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        dead.push(i);
                        break;
                    }
                }
            }
        }
        for i in dead.into_iter().rev() {
            let h = self.engines.remove(i);
            h.join();
        }
        for ev in events {
            self.handle_engine_event(ev);
        }
    }

    fn handle_engine_event(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::RunStarted { accounts, .. } => {
                self.push_log(LogLevel::Info, &format!("开始运行：{accounts} 个账号"));
            }
            EngineEvent::AccountStarted { account_id, account_name, platform } => {
                self.running_accounts.insert(account_id);
                self.push_log(LogLevel::Info, &format!("[{account_name} · {platform}] 开始检查登录与课程"));
            }
            EngineEvent::AccountNotice { account_id, level, message } => {
                let name = self.config.account(&account_id).map(|a| a.name.clone()).unwrap_or_else(|| "运行".into());
                self.push_log(level, &format!("[{name}] {message}"));
                if level == LogLevel::Warn { self.toast = Some(Toast { text: message, error: false, at: Instant::now() }); }
            }
            EngineEvent::AccountError { account_id, account_name, error } => {
                let name = if account_name.is_empty() { account_id } else { account_name };
                self.push_log(LogLevel::Error, &format!("[{name}] {error}"));
                self.toast = Some(Toast { text: format!("{name}：{error}"), error: true, at: Instant::now() });
            }
            EngineEvent::TaskStarted { account_id, course_name, task_id, title, duration_secs, start_secs } => {
                let prog = if duration_secs > 0 { (start_secs as f32 / duration_secs as f32).clamp(0.0, 1.0) } else { 0.0 };
                self.upsert_task(account_id, task_id, title, course_name, duration_secs, start_secs, prog, RunStatus::Running, format!("准备播放（从 {start_secs}s 开始）"));
            }
            EngineEvent::TaskProgress { account_id, task_id, title, progress, played_secs, duration_secs, message } => {
                if let Some(t) = self.run_tasks.iter_mut().find(|t| t.account_id == account_id && t.task_id == task_id) {
                    t.progress = progress; t.played_secs = played_secs; t.duration_secs = duration_secs; t.message = message; t.status = RunStatus::Running;
                } else {
                    self.upsert_task(account_id, task_id, title, String::new(), duration_secs, played_secs, progress, RunStatus::Running, message);
                }
            }
            EngineEvent::TaskCompleted { account_id, task_id, title } => {
                let title_for_log = title.clone();
                if let Some(t) = self.run_tasks.iter_mut().find(|t| t.account_id == account_id && t.task_id == task_id) {
                    t.status = RunStatus::Completed; t.progress = 1.0; t.played_secs = t.duration_secs; t.message = "平台已确认完成".into();
                } else {
                    self.upsert_task(account_id, task_id, title, String::new(), 0, 0, 1.0, RunStatus::Completed, "平台已确认完成".into());
                }
                self.push_log(LogLevel::Success, &format!("完成：{title_for_log}"));
            }
            EngineEvent::TaskSkipped { account_id, task_id, title, reason } => {
                if let Some(t) = self.run_tasks.iter_mut().find(|t| t.account_id == account_id && t.task_id == task_id) {
                    t.status = RunStatus::Skipped; t.message = reason.clone();
                    if reason.contains("已完成") { t.progress = 1.0; }
                } else {
                    self.upsert_task(account_id, task_id, title.clone(), String::new(), 0, 0, if reason.contains("已完成") { 1.0 } else { 0.0 }, RunStatus::Skipped, reason.clone());
                }
                self.push_log(LogLevel::Info, &format!("跳过《{title}》：{reason}"));
            }
            EngineEvent::TaskFailed { account_id, task_id, title, error } => {
                if let Some(t) = self.run_tasks.iter_mut().find(|t| t.account_id == account_id && t.task_id == task_id) {
                    t.status = RunStatus::Failed; t.message = error.clone();
                } else {
                    self.upsert_task(account_id, task_id, title.clone(), String::new(), 0, 0, 0.0, RunStatus::Failed, error.clone());
                }
                self.push_log(LogLevel::Error, &format!("任务失败《{title}》：{error}"));
            }
            EngineEvent::AccountFinished { account_id, account_name, completed, failed, skipped, cancelled } => {
                self.running_accounts.remove(&account_id);
                self.push_log(if failed > 0 || cancelled { LogLevel::Warn } else { LogLevel::Success },
                    &format!("[{account_name}] 结束：完成 {completed}，失败 {failed}，跳过 {skipped}{}", if cancelled { "，已停止" } else { "" }));
            }
            EngineEvent::RunFinished { run_id, summary, cancelled } => {
                // 正常路径 AccountFinished 已逐账号释放；这里兜底释放本 run 预留但未走到
                // AccountFinished 的账号（例如线程启动失败/通道异常）。
                if let Some(ids) = self.run_accounts.remove(&run_id) {
                    for id in ids { self.running_accounts.remove(&id); }
                }
                let text = format!("运行结束：完成 {}，失败 {}，跳过 {}，账号异常 {}{}", summary.completed, summary.failed, summary.skipped, summary.accounts_failed, if cancelled { "（手动停止）" } else { "" });
                self.push_log(if cancelled { LogLevel::Warn } else if summary.failed > 0 || summary.accounts_failed > 0 { LogLevel::Error } else { LogLevel::Success }, &text);
                self.toast = Some(Toast { text, error: summary.failed > 0 || summary.accounts_failed > 0, at: Instant::now() });
                self.last_summary = Some(summary);
            }
        }
    }

    fn upsert_task(&mut self, account_id: String, task_id: String, title: String, course_name: String, duration_secs: u64, played_secs: u64, progress: f32, status: RunStatus, message: String) {
        if let Some(t) = self.run_tasks.iter_mut().find(|t| t.account_id == account_id && t.task_id == task_id) {
            t.title = title; t.course_name = course_name; t.duration_secs = duration_secs; t.played_secs = played_secs; t.progress = progress; t.status = status; t.message = message;
        } else {
            self.run_tasks.push(RunTaskUi { account_id, task_id, title, course_name, duration_secs, played_secs, progress, status, message });
        }
    }

    fn start_plans(&mut self, ctx: &egui::Context, accounts: Vec<AccountPlan>) {
        if accounts.is_empty() { self.toast = Some(Toast { text: "没有可运行的账号或任务".into(), error: true, at: Instant::now() }); return; }
        // 账号相对独立：不同账号的 run 并存；同账号重复启动才拦。
        // 关键：在创建 EngineHandle 之前就把账号 id 预留进 running_accounts，
        // 否则连点两次“开始”时 AccountStarted 事件尚未轮询到，会重复启动同一账号。
        let mut fresh: Vec<AccountPlan> = Vec::new();
        let mut dup: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for p in accounts {
            if !seen.insert(p.account.id.clone()) || self.running_accounts.contains(&p.account.id) {
                dup.push(p.account.name.clone());
            } else {
                fresh.push(p);
            }
        }
        if fresh.is_empty() {
            self.toast = Some(Toast { text: format!("{} 已在运行中", dup.join("、")), error: false, at: Instant::now() });
            return;
        }
        if !dup.is_empty() {
            self.push_log(LogLevel::Warn, &format!("{} 已在运行中，本次跳过；其余账号继续启动", dup.join("、")));
        }
        // 没有任何活动 run 时，这是一轮全新运行：清理上一轮的任务卡片；
        // 已有 run 在跑时（追加启动其他账号）必须保留正在刷的任务列表。
        if self.engines.is_empty() {
            self.run_tasks.clear();
            self.last_summary = None;
        }
        let n = fresh.len();
        let fresh_ids: Vec<String> = fresh.iter().map(|p| p.account.id.clone()).collect();
        for id in &fresh_ids { self.running_accounts.insert(id.clone()); }
        self.push_log(LogLevel::Info, &format!("====== 启动运行（{n} 个账号）======"));
        let handle = Engine::start(&self.paths, RunRequest { accounts: fresh }, self.config.settings.clone());
        self.run_accounts.insert(handle.run_id.clone(), fresh_ids);
        self.engines.push(handle);
        self.page = Page::Run;
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    fn start_all_accounts(&mut self, ctx: &egui::Context) {
        if self.config.accounts.is_empty() { self.toast = Some(Toast { text: "请先添加至少一个账号".into(), error: true, at: Instant::now() }); return; }
        let accounts = self.config.accounts.iter().cloned().map(|account| AccountPlan { account, courses: Vec::new() }).collect();
        self.start_plans(ctx, accounts);
    }

    fn stop_run(&mut self, ctx: &egui::Context) {
        if self.engines.is_empty() {
            self.toast = Some(Toast { text: "当前没有运行中的任务".into(), error: false, at: Instant::now() });
            return;
        }
        for h in &self.engines { h.stop(); }
        self.push_log(LogLevel::Warn, "已发送停止信号，正在等待当前请求结束…");
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    fn submit_add(&mut self, ctx: &egui::Context) {
        let cookies = self.draft.cookies.trim().to_string();
        if cookies.is_empty() { self.toast = Some(Toast { text: "Cookie 不能为空：请从浏览器请求头复制完整 Cookie".into(), error: true, at: Instant::now() }); return; }
        let platform = self.draft.platform;
        let mut account = AccountConfig::new(platform, if self.draft.name.trim().is_empty() { format!("{}账号 {}", platform.label(), self.config.accounts.len() + 1) } else { self.draft.name.trim().to_string() }, cookies);
        account.school_domain = self.draft.school_domain.trim().to_string();
        self.config.accounts.push(account.clone());
        self.selected_account = Some(account.id.clone());
        self.save_now(None);
        self.push_log(LogLevel::Success, &format!("已添加账号「{}」（{}）", account.name, platform.label()));
        self.spawn_probe(ctx, account);
        self.show_add = false;
        self.draft = AccountDraft::default();
    }

    fn remove_account(&mut self, id: &str) {
        if self.running_accounts.contains(id) { self.toast = Some(Toast { text: "该账号正在运行，请先停止它的任务".into(), error: false, at: Instant::now() }); return; }
        if let Some(pos) = self.config.accounts.iter().position(|a| a.id == id) {
            let acc = self.config.accounts.remove(pos);
            self.probe.remove(id); self.courses_ui.remove(id);
            if self.selected_account.as_deref() == Some(id) { self.selected_account = self.config.accounts.first().map(|a| a.id.clone()); }
            self.save_now(None);
            self.notify(format!("已删除账号「{}」", acc.name), false);
        }
    }

    fn start_selected_for_account(&mut self, ctx: &egui::Context, account_id: &str) {
        let Some(account) = self.config.account(account_id).cloned() else { return; };
        let Some(st) = self.courses_ui.get(account_id) else { self.toast = Some(Toast { text: "还没有加载课程".into(), error: true, at: Instant::now() }); return; };
        let mut plans: Vec<CoursePlan> = Vec::new();
        for loaded in st.loaded.values() {
            let prefix = format!("{}::", loaded.id);
            let ids: Vec<String> = st.selected.iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_string)).collect();
            if !ids.is_empty() { plans.push(CoursePlan { course: loaded.clone(), task_ids: Some(ids) }); }
        }
        if plans.is_empty() { self.toast = Some(Toast { text: "请先勾选至少一个视频任务".into(), error: true, at: Instant::now() }); return; }
        self.start_plans(ctx, vec![AccountPlan { account, courses: plans }]);
    }

    fn load_failed_course_ids(&self, account_id: &str) -> Vec<String> {
        self.courses_ui.get(account_id).map(|s| s.course_errors.keys().cloned().collect()).unwrap_or_default()
    }
}

// ===========================================================================
// UI
// ===========================================================================

enum CourseAction {
    Load(AccountConfig, Course),
    StartCourse(AccountConfig, Course),
    StartSelected(String),
    StartAccountAll(AccountConfig),
}

fn primary_button(ui: &mut egui::Ui, pal: &Palette, label: &str, enabled: bool) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(pal.white).strong().size(14.0))
        .fill(pal.accent).stroke(Stroke::NONE).rounding(Rounding::same(10.0)).min_size(Vec2::new(96.0, 36.0));
    ui.add_enabled(enabled, button)
}
fn ghost_button(ui: &mut egui::Ui, pal: &Palette, label: &str, enabled: bool) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(pal.text).size(13.5))
        .fill(pal.card_alt).stroke(Stroke::new(1.0, pal.border)).rounding(Rounding::same(10.0)).min_size(Vec2::new(72.0, 34.0));
    ui.add_enabled(enabled, button)
}
fn danger_button(ui: &mut egui::Ui, pal: &Palette, label: &str, enabled: bool) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(pal.white).strong().size(14.0))
        .fill(pal.danger).stroke(Stroke::NONE).rounding(Rounding::same(10.0)).min_size(Vec2::new(96.0, 36.0));
    ui.add_enabled(enabled, button)
}
fn danger_ghost_button(ui: &mut egui::Ui, pal: &Palette, label: &str, enabled: bool) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(pal.danger).size(13.5))
        .fill(pal.danger_soft).stroke(Stroke::new(1.0, pal.danger.gamma_multiply(0.35))).rounding(Rounding::same(10.0)).min_size(Vec2::new(64.0, 34.0));
    ui.add_enabled(enabled, button)
}

fn card_ui<R>(ui: &mut egui::Ui, pal: &Palette, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).rounding(Rounding::same(14.0))
        .inner_margin(Margin::same(18.0)).show(ui, add).inner
}
fn soft_card_ui<R>(ui: &mut egui::Ui, pal: &Palette, fill: Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none().fill(fill).stroke(Stroke::NONE).rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(14.0, 12.0)).show(ui, add).inner
}

fn pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::none().fill(bg).rounding(Rounding::same(20.0)).inner_margin(Margin::symmetric(9.0, 3.0)).show(ui, |ui| {
        ui.label(RichText::new(text).color(fg).size(11.5).strong());
    });
}

fn paint_logo(ui: &mut egui::Ui, pal: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(size * 0.28), pal.accent);
    let c = rect.center();
    let pts = vec![c + Vec2::new(-size * 0.11, -size * 0.18), c + Vec2::new(-size * 0.11, size * 0.18), c + Vec2::new(size * 0.19, 0.0)];
    painter.add(egui::Shape::convex_polygon(pts, pal.white, Stroke::NONE));
}

fn apply_style(ctx: &egui::Context, pal: &Palette, dark: bool) {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = pal.bg;
    v.window_fill = pal.panel;
    v.extreme_bg_color = pal.input;
    v.faint_bg_color = pal.card_alt;
    v.code_bg_color = pal.card_alt;
    v.override_text_color = Some(pal.text);
    v.hyperlink_color = pal.accent;
    v.warn_fg_color = pal.warn;
    v.error_fg_color = pal.danger;
    v.selection.bg_fill = pal.accent;
    v.selection.stroke = Stroke::new(1.0, pal.white);
    v.widgets.noninteractive.bg_fill = pal.card;
    v.widgets.noninteractive.weak_bg_fill = pal.card;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.inactive.bg_fill = pal.card_alt;
    v.widgets.inactive.weak_bg_fill = pal.card_alt;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.hovered.bg_fill = pal.card_alt;
    v.widgets.hovered.weak_bg_fill = pal.card_alt;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.active.bg_fill = pal.accent_soft;
    v.widgets.active.weak_bg_fill = pal.accent_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.open.bg_fill = pal.card_alt;
    v.widgets.open.weak_bg_fill = pal.card_alt;
    v.widgets.open.bg_stroke = Stroke::new(1.0, pal.border);
    v.widgets.open.fg_stroke = Stroke::new(1.0, pal.text);
    v.window_rounding = Rounding::same(16.0);
    v.window_stroke = Stroke::new(1.0, pal.border);
    ctx.set_visuals(v);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 9.0);
    style.spacing.button_padding = Vec2::new(14.0, 8.0);
    style.spacing.interact_size = Vec2::new(40.0, 32.0);
    style.spacing.scroll.bar_width = 8.0;
    ctx.set_style(style);
}

impl eframe::App for WangkeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.selected_account.as_ref().map(|id| self.config.account(id).is_none()).unwrap_or(true) {
            self.selected_account = self.config.accounts.first().map(|a| a.id.clone());
        }
        let dark = self.config.settings.theme != "light";
        let pal = palette(dark);
        apply_style(ctx, &pal, dark);

        self.poll_background();
        self.poll_engine();
        if !self.engines.is_empty() { ctx.request_repaint_after(Duration::from_millis(180)); }
        if let Some(until) = self.request_repaint_until {
            if Instant::now() < until { ctx.request_repaint_after(Duration::from_millis(140)); } else { self.request_repaint_until = None; }
        }

        self.render_sidebar(ctx, &pal);

        egui::CentralPanel::default().frame(egui::Frame::none().fill(pal.bg).inner_margin(Margin::symmetric(28.0, 22.0))).show(ctx, |ui| {
            self.render_header(ui, ctx, &pal);
            match self.page {
                Page::Accounts => self.page_accounts(ui, ctx, &pal),
                Page::Courses => self.page_courses(ui, ctx, &pal),
                Page::Run => self.page_run(ui, ctx, &pal),
                Page::Settings => self.page_settings(ui, ctx, &pal),
                Page::Help => self.page_help(ui, &pal),
            }
        });

        if self.show_add { self.render_add_modal(ctx, &pal); }
        self.render_toast(ctx, &pal);
        if self.toast.is_some() || !self.engines.is_empty() { ctx.request_repaint_after(Duration::from_millis(250)); }
    }
}

impl WangkeApp {
    fn render_sidebar(&mut self, ctx: &egui::Context, pal: &Palette) {
        let mut chosen: Option<Page> = None;
        egui::SidePanel::left("wk_sidebar").resizable(false).exact_width(212.0)
            .frame(egui::Frame::none().fill(pal.sidebar).inner_margin(Margin::symmetric(16.0, 20.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    paint_logo(ui, pal, 38.0);
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.add_space(1.0);
                        ui.label(RichText::new("网课助手").size(19.0).strong().color(pal.text));
                        ui.label(RichText::new("WANGKE HELPER").size(9.0).color(pal.faint));
                    });
                });
                ui.add_space(24.0);
                ui.label(RichText::new("工作台").size(10.5).color(pal.faint).strong());
                ui.add_space(4.0);
                for (page, title, sub) in [
                    (Page::Accounts, "账号管理", "ACCOUNTS"),
                    (Page::Courses, "课程中心", "COURSES"),
                    (Page::Run, "运行控制", "RUN & LOGS"),
                    (Page::Settings, "偏好设置", "SETTINGS"),
                    (Page::Help, "使用帮助", "GUIDE"),
                ] {
                    let selected = self.page == page;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::click());
                    let painter = ui.painter();
                    if selected {
                        painter.rect_filled(rect, Rounding::same(11.0), pal.accent_soft);
                        painter.rect_filled(egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 12.0), Vec2::new(3.0, 26.0)), Rounding::same(2.0), pal.accent);
                    } else if resp.hovered() {
                        painter.rect_filled(rect, Rounding::same(11.0), pal.card);
                    }
                    let color = if selected { pal.accent } else if resp.hovered() { pal.text } else { pal.muted };
                    painter.text(rect.min + Vec2::new(16.0, 8.0), Align2::LEFT_TOP, title, FontId::proportional(15.0), color);
                    painter.text(rect.min + Vec2::new(16.0, 29.0), Align2::LEFT_TOP, sub, FontId::proportional(9.0), if selected { pal.accent } else { pal.faint });
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { chosen = Some(page); }
                    ui.add_space(3.0);
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(RichText::new(format!("版本 {} · 本地便携版", wk_core::VERSION)).size(10.5).color(pal.faint));
                    ui.add_space(6.0);
                    if !self.engines.is_empty() {
                        pill(ui, &format!("运行中 · {} 个活动账号", self.running_accounts.len().max(1)), pal.success, pal.success_soft);
                    } else if let Some(sum) = &self.last_summary {
                        pill(ui, &format!("上次完成 {} · 失败 {}", sum.completed, sum.failed), if sum.failed > 0 || sum.accounts_failed > 0 { pal.warn } else { pal.muted }, pal.card_alt);
                    } else {
                        pill(ui, "空闲 · 等待任务", pal.muted, pal.card_alt);
                    }
                    ui.add_space(10.0);
                    ui.label(RichText::new("数据全部保存在本机").size(10.5).color(pal.faint));
                });
            });
        if let Some(p) = chosen { self.page = p; }
    }

    fn render_header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        let (title, subtitle) = match self.page {
            Page::Accounts => ("账号管理", "导入三个平台的 Cookie；凭据只保存在本机 config.json"),
            Page::Courses => ("课程中心", "拉取课程与章节，勾选要自动播放的视频任务"),
            Page::Run => ("运行控制", "实时查看每个任务的心跳进度与事件日志"),
            Page::Settings => ("偏好设置", "倍速、每日上限、活跃时段与网络设置"),
            Page::Help => ("使用帮助", "Cookie 获取方法、能力边界与常见问题"),
        };
        let mut do_start = false;
        let mut do_stop = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(25.0).strong().color(pal.text));
                ui.add_space(1.0);
                ui.label(RichText::new(subtitle).size(12.5).color(pal.muted));
            });
            let idle_count = self.config.accounts.iter().filter(|a| !self.running_accounts.contains(&a.id)).count();
            let busy_count = self.config.accounts.iter().filter(|a| self.running_accounts.contains(&a.id)).count();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // 只要有空闲账号就允许启动（运行中再点“全部开始”= 启动其余账号）。
                if idle_count > 0 {
                    let label = if busy_count > 0 { "▶  开始其余账号" } else { "▶  全部开始" };
                    if primary_button(ui, pal, label, true).clicked() { do_start = true; }
                }
                if !self.engines.is_empty() {
                    ui.add_space(4.0);
                    if danger_button(ui, pal, "停止全部", true).clicked() { do_stop = true; }
                    ui.add_space(4.0);
                    pill(ui, &format!("运行中 · {busy_count} 个账号"), pal.success, pal.success_soft);
                }
            });
        });
        ui.add_space(14.0);
        if do_start { self.start_all_accounts(ctx); }
        if do_stop { self.stop_run(ctx); }
    }

    fn render_toast(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(t) = &self.toast else { return; };
        if t.at.elapsed() > Duration::from_secs(5) { self.toast = None; return; }
        let (fg, bg, border) = if t.error { (pal.danger, pal.danger_soft, pal.danger) } else { (pal.text, pal.card, pal.border) };
        let text = t.text.chars().take(160).collect::<String>();
        egui::Area::new("wk_toast".into()).order(egui::Order::Foreground).anchor(Align2::RIGHT_BOTTOM, Vec2::new(-24.0, -24.0)).show(ctx, |ui| {
            egui::Frame::none().fill(bg).stroke(Stroke::new(1.0, border)).rounding(Rounding::same(12.0)).inner_margin(Margin::symmetric(16.0, 11.0)).show(ui, |ui| {
                ui.set_max_width(520.0);
                ui.label(RichText::new(text).color(fg).size(13.0));
            });
        });
    }

    fn page_accounts(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        let mut probe_id: Option<String> = None;
        let mut remove_id: Option<String> = None;
        let mut add_clicked = false;

        ui.horizontal(|ui| {
            if primary_button(ui, pal, "＋ 添加账号", true).clicked() { add_clicked = true; }
            ui.add_space(4.0);
            ui.label(RichText::new(format!("已保存 {} 个账号", self.config.accounts.len())).size(12.5).color(pal.muted));
        });
        ui.add_space(12.0);

        if self.config.accounts.is_empty() {
            card_ui(ui, pal, |ui| {
                ui.add_space(26.0);
                ui.vertical_centered(|ui| {
                    paint_logo(ui, pal, 52.0);
                    ui.add_space(12.0);
                    ui.label(RichText::new("还没有账号").size(19.0).strong().color(pal.text));
                    ui.add_space(4.0);
                    ui.label(RichText::new("支持学习通、智慧树共享课与雨课堂。点击下方按钮，粘贴浏览器请求头里的 Cookie 即可开始。").size(13.0).color(pal.muted));
                    ui.add_space(14.0);
                    if primary_button(ui, pal, "添加第一个账号", true).clicked() { add_clicked = true; }
                });
                ui.add_space(26.0);
            });
        } else {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for acc in &self.config.accounts {
                    let probe = self.probe.get(&acc.id);
                    let status = match probe {
                        Some(p) if p.checking => ("检测中…".to_string(), pal.warn, pal.warn_soft),
                        Some(p) => match p.ok {
                            Some(true) => ("登录有效".to_string(), pal.success, pal.success_soft),
                            Some(false) => ("需要处理".to_string(), pal.danger, pal.danger_soft),
                            None => ("未检测".to_string(), pal.muted, pal.card_alt),
                        },
                        None => ("未检测".to_string(), pal.muted, pal.card_alt),
                    };
                    card_ui(ui, pal, |ui| {
                        ui.horizontal(|ui| {
                            let (badge, _) = ui.allocate_exact_size(Vec2::new(50.0, 50.0), Sense::hover());
                            ui.painter().rect_filled(badge, Rounding::same(13.0), platform_color(acc.platform));
                            ui.painter().text(badge.center(), Align2::CENTER_CENTER, acc.platform.short(), FontId::proportional(12.5), pal.white);
                            ui.add_space(2.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&acc.name).size(16.0).strong().color(pal.text));
                                    pill(ui, &status.0, status.1, status.2);
                                });
                                let mut sub = format!("{}", acc.platform.label());
                                if acc.platform == Platform::Yuketang && !acc.school_domain.trim().is_empty() { sub.push_str(&format!(" · {}", acc.school_domain.trim())); }
                                ui.label(RichText::new(sub).size(11.5).color(pal.muted));
                                let masked = mask_cookie_input(&acc.cookies);
                                let short: String = masked.chars().take(88).collect();
                                ui.label(RichText::new(format!("Cookie: {short}{}", if masked.chars().count() > 88 { "…" } else { "" })).size(10.5).color(pal.faint));
                                if let Some(p) = probe {
                                    if !p.message.is_empty() {
                                        let col = if p.ok == Some(false) { pal.danger } else { pal.muted };
                                        ui.label(RichText::new(p.message.chars().take(140).collect::<String>()).size(11.0).color(col));
                                    }
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if danger_ghost_button(ui, pal, "删除", !self.running_accounts.contains(&acc.id)).clicked() { remove_id = Some(acc.id.clone()); }
                                let checking = probe.map(|p| p.checking).unwrap_or(false);
                                if ghost_button(ui, pal, if checking { "检测中…" } else { "检测登录" }, !checking).clicked() { probe_id = Some(acc.id.clone()); }
                            });
                        });
                    });
                    ui.add_space(10.0);
                }
            });
        }
        if add_clicked { self.show_add = true; }
        if let Some(id) = probe_id {
            if let Some(acc) = self.config.account(&id).cloned() { self.spawn_probe(ctx, acc); }
        }
        if let Some(id) = remove_id { self.remove_account(&id); }
    }

    fn render_add_modal(&mut self, ctx: &egui::Context, pal: &Palette) {
        let mut open = self.show_add;
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("添加账号")
            .open(&mut open).collapsible(false).resizable(false).default_width(560.0).anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(egui::Frame::none().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)).rounding(Rounding::same(16.0)).inner_margin(Margin::same(22.0)))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.label(RichText::new("选择平台").size(12.5).color(pal.muted));
                egui::ComboBox::from_id_source("wk_add_platform").selected_text(self.draft.platform.label()).width(320.0).show_ui(ui, |ui| {
                    for p in Platform::ALL { ui.selectable_value(&mut self.draft.platform, p, format!("{}（{}）", p.label(), p.short())); }
                });
                ui.add_space(8.0);
                ui.label(RichText::new("备注名").size(12.5).color(pal.muted));
                ui.add(egui::TextEdit::singleline(&mut self.draft.name).hint_text("例如：我的学习通").desired_width(f32::INFINITY));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Cookie（从浏览器请求头整行复制）").size(12.5).color(pal.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(if self.draft.show_cookie { "隐藏" } else { "显示" }).size(11.5).color(pal.accent)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE)).clicked() {
                            self.draft.show_cookie = !self.draft.show_cookie;
                        }
                    });
                });
                ui.add(egui::TextEdit::multiline(&mut self.draft.cookies).hint_text("粘贴 Cookie: ... 或直接粘贴 a=b; c=d 整串").desired_rows(5).desired_width(f32::INFINITY).password(!self.draft.show_cookie));
                if self.draft.platform == Platform::Yuketang {
                    ui.add_space(8.0);
                    ui.label(RichText::new("雨课堂学校域名 / 服务地址").size(12.5).color(pal.muted));
                    ui.add(egui::TextEdit::singleline(&mut self.draft.school_domain).hint_text("留空默认 pro.yuketang.cn；学校子域如 gsscut.yuketang.cn").desired_width(f32::INFINITY));
                }
                ui.add_space(8.0);
                soft_card_ui(ui, pal, pal.card_alt, |ui| {
                    ui.label(RichText::new("如何获取 Cookie").size(12.0).strong().color(pal.text));
                    ui.label(RichText::new(match self.draft.platform {
                        Platform::Chaoxing => "浏览器登录 i.chaoxing.com → F12 → Network → 刷新 → 点任一请求 → Request Headers → 复制 Cookie 整行。需包含 _uid、UID、_d、vc3 等。",
                        Platform::Zhihuishu => "登录智慧树后 F12 → Network → 点 queryShareCourseInfo 或 queryCourse 请求 → 复制 Cookie 整行。必须包含 CASLOGC、jt-cas、CASTGC；目前仅支持共享课。",
                        Platform::Yuketang => "登录你学校的雨课堂（或 pro.yuketang.cn）→ F12 → Network → 点任一 /v2/api 或 /video-log 请求 → 复制 Cookie 整行（需含 sessionid、csrftoken、uv_id/university_id）。",
                    }).size(11.5).color(pal.muted));
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, pal, "保存并检测", true).clicked() { save = true; }
                    if ghost_button(ui, pal, "取消", true).clicked() { cancel = true; }
                });
            });
        if save { self.show_add = false; self.submit_add(ctx); }
        else if cancel { self.show_add = false; self.draft = AccountDraft::default(); }
        else { self.show_add = open; }
    }

    fn page_courses(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        if self.config.accounts.is_empty() {
            card_ui(ui, pal, |ui| {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("先添加一个账号").size(19.0).strong().color(pal.text));
                    ui.label(RichText::new("课程列表需要登录态，请先在「账号管理」里粘贴 Cookie。").size(13.0).color(pal.muted));
                    ui.add_space(10.0);
                    if primary_button(ui, pal, "去添加账号", true).clicked() { self.page = Page::Accounts; }
                });
                ui.add_space(24.0);
            });
            return;
        }
        if self.selected_account.as_ref().map(|id| self.config.account(id).is_none()).unwrap_or(true) {
            self.selected_account = self.config.accounts.first().map(|a| a.id.clone());
        }
        let mut switch_to: Option<String> = None;
        ScrollArea::horizontal().id_source("wk_courses_chips").show(ui, |ui| {
            ui.horizontal(|ui| {
                for acc in &self.config.accounts {
                    let selected = self.selected_account.as_deref() == Some(acc.id.as_str());
                    let resp = ui.add(egui::Button::new(RichText::new(format!("{} · {}", acc.platform.short(), acc.name)).size(13.0).color(if selected { pal.accent } else { pal.muted }))
                        .fill(if selected { pal.accent_soft } else { pal.card }).stroke(Stroke::new(1.0, if selected { pal.accent } else { pal.border })).rounding(Rounding::same(20.0)));
                    if resp.clicked() && !selected { switch_to = Some(acc.id.clone()); }
                }
            });
        });
        if let Some(id) = switch_to { self.selected_account = Some(id); ctx.request_repaint(); return; }
        let Some(current) = self.selected_account.clone() else { return; };
        let Some(account) = self.config.account(&current).cloned() else { return; };
        // 仅当前账号在跑时禁用本账号的开始/加载/勾选；其他账号可独立启动各自的 run。
        let running = self.running_accounts.contains(&current);
        let need_fetch = {
            let st = self.courses_ui.entry(current.clone()).or_default();
            !st.loaded_once && !st.loading
        };
        if need_fetch { self.spawn_courses(ctx, &current); }
        ui.add_space(10.0);

        let mut actions: Vec<CourseAction> = Vec::new();
        let st = self.courses_ui.entry(current.clone()).or_default();
        let selected_count = st.selected.iter().filter(|k| st.loaded.keys().any(|id| k.starts_with(&format!("{id}::")))).count();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(format!("{} 的课程", account.name)).size(17.0).strong().color(pal.text));
                ui.label(RichText::new(match account.platform {
                    Platform::Chaoxing => "学习通 · 自动读取进行中的课程与章节视频",
                    Platform::Zhihuishu => "智慧树 · 仅支持共享课（知到学分课）；AI 智慧课 / 校内 hike 课不在范围内",
                    Platform::Yuketang => "雨课堂 · 需填写与 Cookie 对应的学校域名",
                }).size(11.5).color(pal.muted));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, pal, &format!("开始所选（{selected_count}）"), selected_count > 0 && !running).clicked() {
                    actions.push(CourseAction::StartSelected(current.clone()));
                }
                if ghost_button(ui, pal, "该账号全部开始", !running).clicked() {
                    actions.push(CourseAction::StartAccountAll(account.clone()));
                }
                if ghost_button(ui, pal, "刷新列表", !st.loading && !running).clicked() {
                    // 重新拉取会清空该账号已加载章节与勾选。
                    st.loaded_once = false;
                    st.error = None;
                    actions.push(CourseAction::StartSelected(String::new())); // placeholder handled below as refresh
                }
            });
        });
        ui.add_space(10.0);

        if st.loading {
            card_ui(ui, pal, |ui| {
                ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new("正在获取课程列表…").size(13.0).color(pal.muted)); });
            });
        } else if let Some(err) = st.error.clone() {
            card_ui(ui, pal, |ui| {
                ui.label(RichText::new("获取课程失败").size(15.0).strong().color(pal.danger));
                ui.add_space(4.0);
                ui.label(RichText::new(err).size(12.5).color(pal.muted));
                ui.add_space(8.0);
                if ghost_button(ui, pal, "重试", true).clicked() { st.loaded_once = false; st.error = None; }
            });
        } else if st.loaded_once && st.courses.is_empty() {
            card_ui(ui, pal, |ui| {
                ui.add_space(12.0);
                ui.label(RichText::new("没有找到可自动播放的课程").size(15.0).strong().color(pal.text));
                ui.label(RichText::new("可能该账号没有已选课程、Cookie 对应的不是学生端，或平台改版。可点「刷新列表」重试。").size(12.5).color(pal.muted));
                ui.add_space(12.0);
            });
        } else {
            ScrollArea::vertical().id_source("wk_courses_scroll").auto_shrink([false, false]).show(ui, |ui| {
                let course_count = st.courses.len();
                for idx in 0..course_count {
                    let c = st.courses[idx].clone();
                    let loaded = st.loaded.get(&c.id).cloned();
                    let loading_this = st.loading_course.as_deref() == Some(c.id.as_str());
                    let cerr = st.course_errors.get(&c.id).cloned();
                    card_ui(ui, pal, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&c.name).size(16.0).strong().color(pal.text));
                                let mut meta = loaded.as_ref().map(|l| l.detail.clone()).unwrap_or_else(|| c.detail.clone());
                                if meta.trim().is_empty() { meta = c.detail.clone(); }
                                if let Some(t) = c.teacher.as_ref().or_else(|| loaded.as_ref().and_then(|l| l.teacher.as_ref())) { meta = format!("教师：{t} · {meta}"); }
                                ui.label(RichText::new(meta).size(11.5).color(pal.muted));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_button(ui, pal, "开始整门课", !running).clicked() {
                                    actions.push(CourseAction::StartCourse(account.clone(), loaded.clone().unwrap_or_else(|| c.clone())));
                                }
                                if ghost_button(ui, pal, if loading_this { "加载中…" } else if loaded.is_some() { "重新加载章节" } else { "加载章节" }, !loading_this && !running).clicked() {
                                    actions.push(CourseAction::Load(account.clone(), c.clone()));
                                }
                                if loading_this { ui.spinner(); }
                            });
                        });
                        if let Some(p) = loaded.as_ref().and_then(|l| l.progress).or(c.progress) {
                            ui.add_space(8.0);
                            ui.add(egui::ProgressBar::new(p.clamp(0.0, 1.0)).desired_width(ui.available_width()).fill(pal.accent).text(format!("平台进度 {:.0}%", p * 100.0)));
                        }
                        if let Some(err) = &cerr {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("加载章节失败：{err}")).size(12.0).color(pal.danger));
                        }
                        if let Some(ld) = loaded.as_ref() {
                            ui.add_space(8.0);
                            if ld.chapters.is_empty() {
                                ui.label(RichText::new("这门课暂无可显示的视频章节（可能已全部完成或目录为空）").size(12.0).color(pal.muted));
                            }
                            for ch in &ld.chapters {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    let bar = egui::Rect::from_min_size(ui.cursor().min + Vec2::new(0.0, 4.0), Vec2::new(3.0, 14.0));
                                    ui.painter().rect_filled(bar, Rounding::same(2.0), pal.accent);
                                    ui.add_space(6.0);
                                    ui.label(RichText::new(&ch.title).size(13.0).strong().color(pal.text));
                                    if let Some(pc) = ch.pending_count { if pc > 0 { pill(ui, &format!("{pc} 个待完成"), pal.warn, pal.warn_soft); } }
                                });
                                for task in &ch.tasks {
                                    let is_video = task.kind == TaskKind::Video && task.video.is_some();
                                    if is_video {
                                        let video = task.video.as_ref().unwrap();
                                        let key = format!("{}::{}", ld.id, task.id);
                                        let mut checked = task.completed || st.selected.contains(&key);
                                        ui.horizontal(|ui| {
                                            let cb = ui.add_enabled(!task.completed && !running, egui::Checkbox::new(&mut checked, ""));
                                            if cb.changed() {
                                                if checked { st.selected.insert(key.clone()); } else { st.selected.remove(&key); }
                                            }
                                            ui.vertical(|ui| {
                                                ui.label(RichText::new(&video.title).size(13.0).color(if task.completed { pal.muted } else { pal.text }));
                                                let d = video.duration_secs;
                                                ui.label(RichText::new(format!("{} · {} 分钟", task.detail, d / 60)).size(10.5).color(pal.faint));
                                            });
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if task.completed { pill(ui, "已完成", pal.success, pal.success_soft); }
                                                else if checked { pill(ui, "已勾选", pal.accent, pal.accent_soft); }
                                                else { pill(ui, "待学习", pal.muted, pal.card_alt); }
                                            });
                                        });
                                    } else {
                                        ui.horizontal(|ui| {
                                            ui.add_space(24.0);
                                            ui.label(RichText::new(format!("{}  ·  {}", task.title, task.detail)).size(11.5).color(pal.faint));
                                            if task.completed { pill(ui, "已完成", pal.success, pal.success_soft); }
                                        });
                                    }
                                }
                            }
                        }
                    });
                    ui.add_space(12.0);
                }
            });
        }
        drop(st);

        // 刷新列表：StartSelected("") 占位由这里区分（仅当 empty id）
        let mut refresh = false;
        for act in actions {
            match act {
                CourseAction::Load(acc, course) => self.spawn_load_course(ctx, &acc.id, course),
                CourseAction::StartCourse(acc, course) => {
                    self.start_plans(ctx, vec![AccountPlan { account: acc, courses: vec![CoursePlan { course, task_ids: None }] }]);
                }
                CourseAction::StartSelected(id) => {
                    if id.is_empty() { refresh = true; } else { self.start_selected_for_account(ctx, &id); }
                }
                CourseAction::StartAccountAll(acc) => self.start_plans(ctx, vec![AccountPlan { account: acc, courses: Vec::new() }]),
            }
        }
        if refresh { self.spawn_courses(ctx, &current); }
    }

    fn page_run(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        let any_running = !self.engines.is_empty();
        let idle_count = self.config.accounts.iter().filter(|a| !self.running_accounts.contains(&a.id)).count();
        let mut do_start = false;
        let mut do_stop = false;
        let completed = self.run_tasks.iter().filter(|t| t.status == RunStatus::Completed).count();
        let failed = self.run_tasks.iter().filter(|t| t.status == RunStatus::Failed).count();
        let skipped = self.run_tasks.iter().filter(|t| t.status == RunStatus::Skipped).count();
        let active = self.run_tasks.iter().filter(|t| t.status == RunStatus::Running).count();
        ui.horizontal(|ui| {
            stat_tile(ui, pal, "进行中", &active.to_string(), pal.accent, pal.accent_soft);
            stat_tile(ui, pal, "已完成", &completed.to_string(), pal.success, pal.success_soft);
            stat_tile(ui, pal, "失败", &failed.to_string(), if failed > 0 { pal.danger } else { pal.muted }, if failed > 0 { pal.danger_soft } else { pal.card });
            stat_tile(ui, pal, "跳过", &skipped.to_string(), pal.muted, pal.card);
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if idle_count > 0 {
                let label = if any_running { format!("▶  开始其余账号（{idle_count}）") } else { "▶  开始全部账号".to_string() };
                if primary_button(ui, pal, &label, true).clicked() { do_start = true; }
                ui.add_space(4.0);
            }
            if any_running {
                if danger_button(ui, pal, "■  停止全部", true).clicked() { do_stop = true; }
                ui.add_space(4.0);
            }
            if let Some(sum) = &self.last_summary {
                let text = format!("上次运行：完成 {} · 失败 {} · 跳过 {} · 账号异常 {}", sum.completed, sum.failed, sum.skipped, sum.accounts_failed);
                ui.label(RichText::new(text).size(12.0).color(pal.muted));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{} 个任务", self.run_tasks.len())).size(11.5).color(pal.faint));
            });
        });
        ui.add_space(10.0);

        let task_area_h = (ui.available_height() - 290.0).clamp(150.0, 390.0);
        ScrollArea::vertical().id_source("wk_run_tasks").max_height(task_area_h).auto_shrink([false, false]).show(ui, |ui| {
            if self.run_tasks.is_empty() {
                soft_card_ui(ui, pal, pal.card, |ui| {
                    ui.add_space(14.0);
                    ui.label(RichText::new("还没有任务").size(14.0).strong().color(pal.text));
                    ui.label(RichText::new("在「课程中心」勾选视频后点开始，或直接点右上角「全部开始」让引擎自动读取每个账号的全部课程。").size(12.0).color(pal.muted));
                    ui.add_space(14.0);
                });
            }
            for t in &self.run_tasks {
                let (status_text, fg, bg) = match t.status {
                    RunStatus::Running => ("进行中", pal.accent, pal.accent_soft),
                    RunStatus::Completed => ("已完成", pal.success, pal.success_soft),
                    RunStatus::Skipped => ("已跳过", pal.warn, pal.warn_soft),
                    RunStatus::Failed => ("失败", pal.danger, pal.danger_soft),
                };
                let acc_name = self.config.account(&t.account_id).map(|a| a.name.clone()).unwrap_or_else(|| t.account_id.clone());
                card_ui(ui, pal, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&t.title).size(14.0).strong().color(pal.text));
                            let course = if t.course_name.is_empty() { String::new() } else { format!(" · {}", t.course_name) };
                            ui.label(RichText::new(format!("{acc_name}{course}")).size(11.0).color(pal.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            pill(ui, status_text, fg, bg);
                            ui.label(RichText::new(format!("{}:{:02} / {}", t.played_secs / 60, t.played_secs % 60, fmt_secs_ui(t.duration_secs))).size(11.5).color(pal.muted));
                        });
                    });
                    ui.add_space(7.0);
                    let (bar_color, p) = match t.status {
                        RunStatus::Completed => (pal.success, 1.0),
                        RunStatus::Failed => (pal.danger, t.progress),
                        RunStatus::Skipped => (pal.warn, t.progress),
                        RunStatus::Running => (pal.accent, t.progress),
                    };
                    ui.add(egui::ProgressBar::new(p.clamp(0.0, 1.0)).desired_width(ui.available_width()).fill(bar_color).text(format!("{:.0}%", p * 100.0)));
                    if !t.message.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(t.message.chars().take(220).collect::<String>()).size(11.0).color(if t.status == RunStatus::Failed { pal.danger } else { pal.muted }));
                    }
                });
                ui.add_space(8.0);
            }
        });
        ui.add_space(8.0);
        card_ui(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("实时日志").size(14.0).strong().color(pal.text));
                ui.label(RichText::new(format!("{} 条", self.logs.len())).size(11.0).color(pal.faint));
            });
            ui.add_space(4.0);
            ScrollArea::vertical().id_source("wk_run_logs").max_height(190.0).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                if self.logs.is_empty() { ui.label(RichText::new("等待任务开始…").size(12.0).color(pal.faint)); }
                for log in self.logs.iter().rev().take(300).collect::<Vec<_>>().into_iter().rev() {
                    let (fg, tag) = match log.level {
                        LogLevel::Info => (pal.muted, "INFO"),
                        LogLevel::Success => (pal.success, " OK "),
                        LogLevel::Warn => (pal.warn, "WARN"),
                        LogLevel::Error => (pal.danger, "ERR "),
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new(&log.time).size(11.0).color(pal.faint).monospace());
                        ui.label(RichText::new(tag).size(11.0).strong().color(fg).monospace());
                        ui.label(RichText::new(&log.text).size(11.5).color(if log.level == LogLevel::Info { pal.text } else { fg }));
                    });
                }
            });
        });
        if do_start { self.start_all_accounts(ctx); }
        if do_stop { self.stop_run(ctx); }
    }

    fn page_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        let mut s = self.config.settings.clone();
        let mut save = false;
        let mut reset = false;
        let mut open_dir = false;
        ScrollArea::vertical().id_source("wk_settings_scroll").auto_shrink([false, false]).show(ui, |ui| {
            card_ui(ui, pal, |ui| {
                ui.label(RichText::new("播放与节奏").size(15.0).strong().color(pal.text));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("播放倍速").size(13.0).color(pal.muted));
                    ui.add(egui::Slider::new(&mut s.speed, 1.0..=2.0).step_by(0.05).show_value(true));
                    ui.label(RichText::new(format!("{:.2}×", s.speed)).size(13.0).strong().color(pal.accent));
                });
                ui.label(RichText::new("平台安全上限 2.0×；建议 1.0×–1.5×。倍速过高可能被平台回滚进度或触发风控。智慧树内部上限 1.8×。").size(11.5).color(pal.faint));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("每日学习上限").size(13.0).color(pal.muted));
                    ui.add(egui::DragValue::new(&mut s.daily_limit_minutes).range(0..=1440).suffix(" 分钟/天"));
                    ui.label(RichText::new(if s.daily_limit_minutes == 0 { "0 = 不限制" } else { "达到后当天剩余任务自动留到明天" }).size(11.5).color(pal.faint));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("活跃时段").size(13.0).color(pal.muted));
                    ui.add(egui::TextEdit::singleline(&mut s.active_hours).desired_width(170.0).hint_text("08:00-23:00"));
                    let hint = if s.active_hours.trim().is_empty() || s.active_hours.trim().eq_ignore_ascii_case("always") {
                        "全天可运行".to_string()
                    } else if wk_core::parse_active_hours(&s.active_hours).is_none() {
                        "格式无效，将按全天处理；应为 HH:MM-HH:MM".to_string()
                    } else {
                        "支持跨午夜，如 22:00-06:00".to_string()
                    };
                    let hint_invalid = hint.contains("无效");
                    ui.label(RichText::new(hint).size(11.5).color(if hint_invalid { pal.danger } else { pal.faint }));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("同时运行账号数").size(13.0).color(pal.muted));
                    ui.add(egui::Slider::new(&mut s.max_concurrency, 1..=8).step_by(1.0));
                });
                ui.label(RichText::new("同一账号内视频串行播放，避免多开检测；不同账号可并行。").size(11.5).color(pal.faint));
            });
            ui.add_space(10.0);
            card_ui(ui, pal, |ui| {
                ui.label(RichText::new("网络与调试").size(15.0).strong().color(pal.text));
                ui.add_space(6.0);
                ui.label(RichText::new("HTTP 代理").size(12.5).color(pal.muted));
                ui.add(egui::TextEdit::singleline(&mut s.proxy).hint_text("http://127.0.0.1:7897（留空 = 直连）").desired_width(f32::INFINITY));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("请求间隔").size(13.0).color(pal.muted));
                    ui.add(egui::Slider::new(&mut s.request_gap_ms, 0..=3000).step_by(100.0).suffix(" ms"));
                });
                ui.label(RichText::new("学习通读取章节、智慧树/雨课堂连续接口之间会等待这个间隔；过低更容易触发风控。").size(11.5).color(pal.faint));
                ui.add_space(8.0);
                let mut custom_hb = s.heartbeat_interval_secs.is_some();
                if ui.checkbox(&mut custom_hb, RichText::new("覆盖平台默认心跳间隔（仅调试 / 回放测试）").size(12.5).color(pal.muted)).changed() {
                    s.heartbeat_interval_secs = if custom_hb { Some(60) } else { None };
                }
                if let Some(v) = s.heartbeat_interval_secs.as_mut() {
                    ui.horizontal(|ui| {
                        ui.add_space(22.0);
                        ui.add(egui::DragValue::new(v).range(1..=600).suffix(" 秒"));
                        ui.label(RichText::new("生产环境请保持不勾选，按各平台真实节奏（学习通 60s / 雨课堂 5s / 智慧树 300s）").size(11.5).color(pal.danger));
                    });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("界面主题").size(13.0).color(pal.muted));
                    egui::ComboBox::from_id_source("wk_theme").selected_text(if s.theme == "light" { "浅色" } else { "深色" }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.theme, "dark".into(), "深色");
                        ui.selectable_value(&mut s.theme, "light".into(), "浅色");
                    });
                });
            });
            ui.add_space(10.0);
            card_ui(ui, pal, |ui| {
                ui.label(RichText::new("数据与配置").size(15.0).strong().color(pal.text));
                ui.add_space(4.0);
                ui.label(RichText::new("所有数据都在程序所在目录（可用 WANKE_HOME 环境变量覆盖）：").size(12.0).color(pal.muted));
                ui.label(RichText::new(format!("配置：{}", self.paths.config_path.display())).size(11.5).color(pal.faint));
                ui.label(RichText::new(format!("进度：{}", self.paths.progress_path.display())).size(11.5).color(pal.faint));
                ui.label(RichText::new(format!("日志：{}", self.paths.log_path.display())).size(11.5).color(pal.faint));
                ui.label(RichText::new("config.json 里保存了 Cookie 明文，请勿把该文件发给别人，也不要提交到公开仓库。").size(11.5).color(pal.warn));
                ui.add_space(8.0);
                if ghost_button(ui, pal, "打开数据目录", true).clicked() { open_dir = true; }
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if primary_button(ui, pal, "保存设置", true).clicked() { save = true; }
                if ghost_button(ui, pal, "恢复默认", true).clicked() { reset = true; }
            });
            ui.add_space(16.0);
        });
        if reset {
            self.config.settings = Settings::default();
            self.save_now(Some("已恢复默认设置"));
        } else {
            self.config.settings = s;
            if save { self.save_now(Some("设置已保存")); }
            if open_dir { let _ = std::process::Command::new("explorer").arg(&self.paths.root).spawn(); }
        }
    }

    fn page_help(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        ui.horizontal_wrapped(|ui| {
            for (sec, label) in [
                (HelpSection::Start, "快速上手"), (HelpSection::Chaoxing, "学习通 Cookie"), (HelpSection::Zhihuishu, "智慧树 Cookie"),
                (HelpSection::Yuketang, "雨课堂 Cookie"), (HelpSection::Limits, "能力边界"), (HelpSection::Faq, "常见问题"),
            ] {
                let selected = self.help_open == sec;
                let resp = ui.add(egui::Button::new(RichText::new(label).size(12.5).color(if selected { pal.accent } else { pal.muted }))
                    .fill(if selected { pal.accent_soft } else { pal.card }).stroke(Stroke::new(1.0, if selected { pal.accent } else { pal.border })).rounding(Rounding::same(18.0)));
                if resp.clicked() { self.help_open = sec; }
            }
        });
        ui.add_space(12.0);
        let (heading, body): (&str, &str) = match self.help_open {
            HelpSection::Start => ("三步开始刷课", "① 在「账号管理」添加账号：选择平台，把从浏览器请求头复制的整段 Cookie 粘贴进去，保存并等待登录检测变绿。\n\n② 在「课程中心」选择账号，等待课程列表拉取完成；点「加载章节」查看视频任务，勾选想看的视频，或直接点「开始整门课」/「该账号全部开始」。\n\n③ 在「运行控制」查看实时进度与日志。停止后再次开始会从上次进度继续；平台已完成的视频自动跳过。\n\n注意：首次运行会在程序旁边生成 config.json、data、logs 三个位置，均请保留在程序目录；搬动程序时连同它们一起复制即可。"),
            HelpSection::Chaoxing => ("学习通（超星）Cookie 获取", "1. 用 Chrome / Edge 登录 https://i.chaoxing.com/ ，进入「我的课程」页面。\n2. 按 F12 打开开发者工具 → Network（网络）→ 刷新页面。\n3. 点任意一个发往 chaoxing.com 的请求 → Headers → Request Headers 里的 cookie 一行，整行复制。\n4. 回到本软件粘贴。必须包含 _uid（也可带 UID、_d、vc3 等）；如果只有部分 Cookie 会提示缺少 _uid。\n\n说明：请勿使用 document.cookie 复制（拿不到 HttpOnly 项）。Cookie 过期后重新登录并复制即可。学习通触发 9010 验证码时程序会停下并提示，先在浏览器中完成验证再重试。"),
            HelpSection::Zhihuishu => ("智慧树 Cookie 获取", "1. 用 Chrome / Edge 登录智慧树并进入任意课程的视频学习页面（studyvideoh5.zhihuishu.com）。\n2. F12 → Network → 筛选 Fetch/XHR，点一个发往 studyservice-api.zhihuishu.com 或 onlineservice-api.zhihuishu.com 的请求（如 queryShareCourseInfo、queryCourse）。\n3. 复制 Request Headers 的整行 cookie，必须包含 CASLOGC、jt-cas、CASTGC 等。\n4. 粘贴到本软件并保存检测。\n\n范围说明：当前只实现智慧树「共享课（知到学分课）」。新形态 AI 智慧课、校内 hike 翻转课、polymas 课程不会出现在课程列表中，也不会被误启动。共享课弹题如果平台接口返回正确选项标记，程序会按真实前端节奏自动提交；遇到 -12 易盾验证码必须人工完成，程序会停止并提示。"),
            HelpSection::Yuketang => ("雨课堂 Cookie 获取", "1. 用 Chrome / Edge 打开你学校实际使用的雨课堂地址（登录后看地址栏：常见是 pro.yuketang.cn 或 xxx.yuketang.cn 学校子域）。\n2. F12 → Network → 点任意一个发往 /v2/api、/mooc-api 或 /video-log 的请求。\n3. 复制 Request Headers 的整行 cookie；必须包含 sessionid、csrftoken、uv_id（或 university_id）。\n4. 回到本软件：平台选「雨课堂」，把地址栏域名填到「雨课堂学校域名 / 服务地址」（如 gsscut.yuketang.cn；留空默认 pro.yuketang.cn），粘贴 Cookie 后保存检测。\n\n注意：不同学校部署的域名不同，Cookie 与域名必须配套；如果课程列表为空或 401，请确认域名与 Cookie 来源一致。"),
            HelpSection::Limits => ("当前能力边界（请先读）", "✓ 已实现：三平台 Cookie 登录检测、课程/章节/视频任务拉取、视频进度按真实时间节奏心跳上报、完成判据以平台明确返回为准、断点续播（本地+服务端）、每日学习上限、活跃时段、多账号并发与单账号串行、停止、本地日志、主题切换。\n\n△ 学习通：自动完成视频任务点；文档/测验任务点只展示，需人工在网页端完成。触发 9010 验证码时不自动过码，需人工处理。\n\n△ 智慧树：仅共享课视频（含弹题按接口答案标记自动提交）。新形态 AI 智慧课、校内 hike 课、考试/作业不在范围内。\n\n△ 雨课堂：仅课程视频（含视频心跳与进度查询）；课件、讨论、作业、考试不在范围内。\n\n× 通用：不提供账号密码或扫码登录（请用浏览器登录后复制 Cookie）；不做考试、不代替人工答题；平台接口或风控随时可能更新，若提示“接口已变化”或一直失败，请更新到新版或提 issue。所有自动化仅用于你自己的账号和学习辅助，请遵守所在学校与平台的规则。"),
            HelpSection::Faq => ("常见问题", "Q：检测登录提示 Cookie 缺少 _uid / CASLOGC / sessionid？\nA：复制到了 document.cookie 或不完整请求头。请从 F12 → Network → 具体请求 → Request Headers 里复制完整 cookie 行。\n\nQ：课程列表为空？\nA：确认账号已选课并进入学生端；雨课堂请确认学校域名与 Cookie 配套；智慧树目前只列共享课。\n\nQ：为什么进度到了 82% 就显示完成？\nA：智慧树共享课服务端完成阈值约为 81%；学习通/雨课堂按各自平台返回的 isPassed / completed 判据。\n\nQ：为什么提示“平台尚未标记完成”？\nA：平台可能有异步复核或风控延迟；稍等片刻再点开始，程序会从服务端进度继续并再次验证。\n\nQ：支持哪些系统？\nA：Windows 10/11 x64 绿色版，exe 解压即用，不需要安装 Rust、Python、Node 或浏览器扩展。\n\nQ：杀毒软件/SmartScreen 提示未知发布者？\nA：本程序未购买代码签名证书，首次运行 SmartScreen 可能询问；可选“更多信息 → 仍要运行”。"),
        };
        card_ui(ui, pal, |ui| {
            ui.label(RichText::new(heading).size(17.0).strong().color(pal.text));
            ui.add_space(8.0);
            for para in body.split("\n\n") {
                ui.label(RichText::new(para).size(13.0).color(if para.starts_with("范围说明") || para.starts_with("注意") || para.starts_with("△") || para.starts_with("×") { pal.muted } else { pal.text }).line_height(Some(21.0)));
                ui.add_space(9.0);
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new(format!("网课助手 v{} · 纯 Rust 本地客户端 · 学习通 / 智慧树 / 雨课堂", wk_core::VERSION)).size(11.5).color(pal.faint));
    }
}

fn stat_tile(ui: &mut egui::Ui, pal: &Palette, label: &str, value: &str, fg: Color32, bg: Color32) {
    egui::Frame::none().fill(bg).rounding(Rounding::same(12.0)).inner_margin(Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
        ui.set_min_width(116.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(label).size(11.0).color(pal.muted));
            ui.label(RichText::new(value).size(21.0).strong().color(fg));
        });
    });
}

fn fmt_secs_ui(secs: u64) -> String {
    if secs >= 3600 { format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60) }
    else { format!("{}:{:02}", secs / 60, secs % 60) }
}
