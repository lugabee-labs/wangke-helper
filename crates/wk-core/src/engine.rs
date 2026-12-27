use crate::cancel::CancelToken;
use crate::error::{CoreError, Result};
use crate::model::*;
use crate::platform::{adapter_for, WatchCtx, WatchProgress};
use crate::storage::{Paths, ProgressStore};
use chrono::{Local, Timelike};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// 后台引擎句柄：界面持有它来收取事件和停止任务。
pub struct EngineHandle {
    pub run_id: String,
    rx: Receiver<EngineEvent>,
    cancel: CancelToken,
    coordinator: Option<JoinHandle<()>>,
}

impl EngineHandle {
    pub fn receiver(&self) -> &Receiver<EngineEvent> {
        &self.rx
    }

    pub fn stop(&self) {
        self.cancel.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// 等待后台线程结束（停止后调用；界面通常不需要阻塞等待）。
    pub fn join(mut self) {
        if let Some(h) = self.coordinator.take() {
            let _ = h.join();
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub struct Engine;

impl Engine {
    /// 启动一次运行。立即返回，事件通过 `handle.receiver()` 到达并以 `RunFinished` 结束。
    pub fn start(paths: &Paths, request: RunRequest, settings: Settings) -> EngineHandle {
        let settings = settings.sanitized();
        let run_id = format!(
            "run-{:x}-{:04x}",
            chrono::Utc::now().timestamp_millis(),
            rand::random::<u16>()
        );
        let (tx, rx) = mpsc::channel::<EngineEvent>();
        let cancel = CancelToken::new();
        let accounts_total = request.accounts.len();
        let _ = tx.send(EngineEvent::RunStarted {
            run_id: run_id.clone(),
            accounts: accounts_total,
        });
        let store = Arc::new(Mutex::new(ProgressStore::open(&paths.progress_path)));
        let queue: Arc<Mutex<VecDeque<AccountPlan>>> =
            Arc::new(Mutex::new(request.accounts.into_iter().collect()));
        let summary = Arc::new(Mutex::new(RunSummary {
            accounts_total,
            ..Default::default()
        }));
        let workers = settings.max_concurrency.min(accounts_total.max(1));
        let mut handles = Vec::new();
        for idx in 0..(if accounts_total == 0 { 0 } else { workers.max(1) }) {
            let worker_tx = tx.clone();
            let cancel = cancel.clone();
            let store = store.clone();
            let queue = queue.clone();
            let summary = summary.clone();
            let settings = settings.clone();
            let paths = paths.clone();
            let handle = thread::Builder::new()
                .name(format!("wk-worker-{idx}"))
                .spawn(move || {
                    worker_loop(worker_tx, cancel, store, queue, summary, settings, paths);
                });
            match handle {
                Ok(h) => handles.push(h),
                Err(e) => {
                    let _ = tx.send(EngineEvent::AccountNotice {
                        account_id: String::new(),
                        level: LogLevel::Error,
                        message: format!("无法启动后台线程：{e}"),
                    });
                }
            }
        }
        let coord_tx = tx.clone();
        drop(tx);
        let coord_run_id = run_id.clone();
        let coord_cancel = cancel.clone();
        let coordinator = thread::Builder::new()
            .name("wk-coordinator".into())
            .spawn(move || {
                for h in handles {
                    let _ = h.join();
                }
                let sum = summary
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or_default();
                let _ = coord_tx.send(EngineEvent::RunFinished {
                    run_id: coord_run_id,
                    summary: sum,
                    cancelled: coord_cancel.is_cancelled(),
                });
            })
            .ok();
        EngineHandle {
            run_id,
            rx,
            cancel,
            coordinator,
        }
    }
}

#[derive(Default)]
struct AccountStats {
    completed: usize,
    failed: usize,
    skipped: usize,
    cancelled: bool,
    account_error: bool,
}

fn worker_loop(
    tx: Sender<EngineEvent>,
    cancel: CancelToken,
    store: Arc<Mutex<ProgressStore>>,
    queue: Arc<Mutex<VecDeque<AccountPlan>>>,
    summary: Arc<Mutex<RunSummary>>,
    settings: Settings,
    paths: Paths,
) {
    loop {
        if cancel.is_cancelled() {
            break;
        }
        let plan = match queue.lock() {
            Ok(mut q) => q.pop_front(),
            Err(_) => None,
        };
        let Some(plan) = plan else { break };
        let account_id = plan.account.id.clone();
        let stats = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_account(plan, &settings, &tx, &cancel, &store)
        }))
        .unwrap_or_else(|_| {
            let _ = tx.send(EngineEvent::AccountError {
                account_id: account_id.clone(),
                account_name: String::new(),
                error: "后台任务发生内部错误，已跳过该账号".into(),
            });
            AccountStats {
                account_error: true,
                ..Default::default()
            }
        });
        if let Ok(mut s) = summary.lock() {
            s.completed += stats.completed;
            s.failed += stats.failed;
            s.skipped += stats.skipped;
            if stats.account_error {
                s.accounts_failed += 1;
            }
        }
        let _ = paths;
    }
}

fn run_account(
    plan: AccountPlan,
    settings: &Settings,
    tx: &Sender<EngineEvent>,
    cancel: &CancelToken,
    store: &Arc<Mutex<ProgressStore>>,
) -> AccountStats {
    let account = &plan.account;
    let _ = tx.send(EngineEvent::AccountStarted {
        account_id: account.id.clone(),
        account_name: account.name.clone(),
        platform: account.platform,
    });
    let mut stats = AccountStats::default();
    let inner = run_account_inner(plan.clone(), settings, tx, cancel, store, &mut stats);
    if let Err(e) = inner {
        match e {
            CoreError::Cancelled => {
                stats.cancelled = true;
            }
            other => {
                if !matches!(other, CoreError::Cancelled) {
                    stats.account_error = true;
                    let _ = tx.send(EngineEvent::AccountError {
                        account_id: account.id.clone(),
                        account_name: account.name.clone(),
                        error: other.to_string(),
                    });
                }
            }
        }
    }
    let _ = tx.send(EngineEvent::AccountFinished {
        account_id: account.id.clone(),
        account_name: account.name.clone(),
        completed: stats.completed,
        failed: stats.failed,
        skipped: stats.skipped,
        cancelled: stats.cancelled || cancel.is_cancelled(),
    });
    stats
}

fn run_account_inner(
    plan: AccountPlan,
    settings: &Settings,
    tx: &Sender<EngineEvent>,
    cancel: &CancelToken,
    store: &Arc<Mutex<ProgressStore>>,
    stats: &mut AccountStats,
) -> Result<()> {
    let account = &plan.account;
    if !wait_until_active(settings, cancel, tx, &account.id) {
        stats.cancelled = true;
        return Err(CoreError::Cancelled);
    }
    let adapter = adapter_for(account.platform);
    let session = adapter.check_session(account, settings)?;
    let _ = tx.send(EngineEvent::AccountNotice {
        account_id: account.id.clone(),
        level: LogLevel::Success,
        message: format!("登录有效：{}", session.message),
    });

    let plans: Vec<CoursePlan> = if plan.courses.is_empty() {
        let courses = adapter.list_courses(account, settings)?;
        if courses.is_empty() {
            let _ = tx.send(EngineEvent::AccountNotice {
                account_id: account.id.clone(),
                level: LogLevel::Warn,
                message: "账号下没有找到课程".into(),
            });
            return Ok(());
        }
        courses
            .into_iter()
            .map(|course| CoursePlan {
                course,
                task_ids: None,
            })
            .collect()
    } else {
        plan.courses
    };

    'courses: for cp in plans {
        if cancel.is_cancelled() {
            stats.cancelled = true;
            return Ok(());
        }
        let loaded = adapter.load_course(account, settings, &cp.course)?;
        let video_count: usize = loaded
            .chapters
            .iter()
            .flat_map(|c| c.tasks.iter())
            .filter(|t| t.video.is_some())
            .count();
        let _ = tx.send(EngineEvent::AccountNotice {
            account_id: account.id.clone(),
            level: LogLevel::Info,
            message: format!(
                "课程《{}》：{} 个章节，{} 个视频任务",
                loaded.name,
                loaded.chapters.len(),
                video_count
            ),
        });
        for chapter in &loaded.chapters {
            for task in &chapter.tasks {
                let Some(video) = task.video.as_ref() else {
                    continue;
                };
                if task.kind != TaskKind::Video {
                    continue;
                }
                let selected = match &cp.task_ids {
                    None => true,
                    Some(ids) => ids.iter().any(|id| id == &task.id || id == &video.id),
                };
                if !selected {
                    continue;
                }
                if cancel.is_cancelled() {
                    stats.cancelled = true;
                    return Ok(());
                }
                let duration = if video.duration_secs > 0 {
                    video.duration_secs
                } else {
                    task.extra
                        .get("duration_secs")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0)
                };
                // 平台已判定完成，或本地已记录完成：跳过。
                let platform_done = task.completed || video.completed;
                let local_done = store
                    .lock()
                    .map(|mut s| {
                        if platform_done && !s.is_completed(&account.id, &task.id) {
                            s.mark_completed(&account.id, &task.id, duration);
                            let _ = s.save();
                        }
                        s.is_completed(&account.id, &task.id)
                    })
                    .unwrap_or(platform_done);
                if platform_done || local_done {
                    let _ = tx.send(EngineEvent::TaskSkipped {
                        account_id: account.id.clone(),
                        task_id: task.id.clone(),
                        title: video.title.clone(),
                        reason: if platform_done {
                            "平台已完成".into()
                        } else {
                            "本地记录已完成".into()
                        },
                    });
                    stats.skipped += 1;
                    continue;
                }

                // 每日学习上限（分钟；0 = 不限）。
                let limit_secs = settings.daily_limit_minutes as u64 * 60;
                let used = store
                    .lock()
                    .map(|s| s.daily_used_secs(&account.id))
                    .unwrap_or(0);
                let remaining_budget = if limit_secs > 0 {
                    Some(limit_secs.saturating_sub(used))
                } else {
                    None
                };
                if matches!(remaining_budget, Some(0)) {
                    let _ = tx.send(EngineEvent::AccountNotice {
                        account_id: account.id.clone(),
                        level: LogLevel::Warn,
                        message: format!(
                            "今日学习时长已达上限（{} 分钟），剩余任务明天继续",
                            settings.daily_limit_minutes
                        ),
                    });
                    let _ = tx.send(EngineEvent::TaskSkipped {
                        account_id: account.id.clone(),
                        task_id: task.id.clone(),
                        title: video.title.clone(),
                        reason: "达到每日学习上限".into(),
                    });
                    stats.skipped += 1;
                    break 'courses;
                }

                let saved = store
                    .lock()
                    .ok()
                    .and_then(|s| s.get(&account.id, &task.id).cloned());
                let mut start_secs = saved.as_ref().map(|e| e.played_secs).unwrap_or(0);
                if duration > 0 && start_secs >= duration {
                    start_secs = 0;
                }
                if let Some(budget) = remaining_budget {
                    if budget == 0 {
                        continue;
                    }
                }
                let _ = tx.send(EngineEvent::TaskStarted {
                    account_id: account.id.clone(),
                    course_name: loaded.name.clone(),
                    task_id: task.id.clone(),
                    title: video.title.clone(),
                    duration_secs: duration,
                    start_secs,
                });

                let mut last_reported = start_secs;
                let account_id = account.id.clone();
                let task_id = task.id.clone();
                let title = video.title.clone();
                let store_for_cb = store.clone();
                let tx_for_cb = tx.clone();
                let mut on_progress = |p: WatchProgress| {
                    let effective_duration = if p.duration_secs > 0 {
                        p.duration_secs
                    } else {
                        duration
                    };
                    let delta = p.played_secs.saturating_sub(last_reported);
                    last_reported = last_reported.max(p.played_secs);
                    if let Ok(mut s) = store_for_cb.lock() {
                        s.update(&account_id, &task_id, p.played_secs, effective_duration);
                        if delta > 0 {
                            s.add_daily_secs(&account_id, delta);
                        }
                        let _ = s.save();
                    }
                    let prog = if effective_duration > 0 {
                        (p.played_secs as f32 / effective_duration as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let _ = tx_for_cb.send(EngineEvent::TaskProgress {
                        account_id: account_id.clone(),
                        task_id: task_id.clone(),
                        title: title.clone(),
                        progress: prog,
                        played_secs: p.played_secs,
                        duration_secs: effective_duration,
                        message: p.message,
                    });
                };
                let mut wctx = WatchCtx {
                    account,
                    settings,
                    course: &loaded,
                    video,
                    start_secs,
                    max_additional_secs: remaining_budget,
                    cancel,
                    on_progress: &mut on_progress,
                };
                let result = adapter.watch_video(&mut wctx);
                drop(on_progress);
                match result {
                    Ok(outcome) => {
                        let effective_duration = if duration > 0 {
                            duration
                        } else {
                            outcome.played_secs
                        };
                        let delta = outcome.played_secs.saturating_sub(last_reported);
                        if let Ok(mut s) = store.lock() {
                            s.update(&account_id, &task_id, outcome.played_secs, effective_duration);
                            if delta > 0 {
                                s.add_daily_secs(&account_id, delta);
                            }
                            if outcome.completed {
                                s.mark_completed(&account_id, &task_id, effective_duration);
                            }
                            let _ = s.save();
                        }
                        if outcome.completed {
                            stats.completed += 1;
                            let _ = tx.send(EngineEvent::TaskCompleted {
                                account_id: account_id.clone(),
                                task_id: task_id.clone(),
                                title: title.clone(),
                            });
                        } else if outcome.paused {
                            stats.skipped += 1;
                            let _ = tx.send(EngineEvent::TaskSkipped {
                                account_id: account_id.clone(),
                                task_id: task_id.clone(),
                                title: title.clone(),
                                reason: outcome.message.clone(),
                            });
                            if cancel.is_cancelled() {
                                stats.cancelled = true;
                                return Ok(());
                            }
                            // 被每日上限打断时，剩余任务留给明天。
                            let exhausted = store
                                .lock()
                                .map(|s| {
                                    limit_secs > 0
                                        && s.daily_used_secs(&account_id) >= limit_secs
                                })
                                .unwrap_or(false);
                            if exhausted || outcome.message.contains("上限") {
                                let _ = tx.send(EngineEvent::AccountNotice {
                                    account_id: account_id.clone(),
                                    level: LogLevel::Warn,
                                    message: format!(
                                        "今日学习时长已达上限（{} 分钟），剩余任务明天继续",
                                        settings.daily_limit_minutes
                                    ),
                                });
                                break 'courses;
                            }
                        } else {
                            stats.failed += 1;
                            let _ = tx.send(EngineEvent::TaskFailed {
                                account_id: account_id.clone(),
                                task_id: task_id.clone(),
                                title: title.clone(),
                                error: if outcome.message.is_empty() {
                                    "平台未确认该任务点完成".into()
                                } else {
                                    outcome.message.clone()
                                },
                            });
                        }
                    }
                    Err(e) => {
                        if matches!(e, CoreError::Cancelled) || cancel.is_cancelled() {
                            stats.cancelled = true;
                            return Ok(());
                        }
                        stats.failed += 1;
                        let fatal = e.is_fatal_for_account();
                        let msg = e.to_string();
                        let _ = tx.send(EngineEvent::TaskFailed {
                            account_id: account_id.clone(),
                            task_id: task_id.clone(),
                            title: title.clone(),
                            error: msg.clone(),
                        });
                        if fatal {
                            return Err(CoreError::Api(msg));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn wait_until_active(
    settings: &Settings,
    cancel: &CancelToken,
    tx: &Sender<EngineEvent>,
    account_id: &str,
) -> bool {
    let window = settings.active_window();
    let mut announced = false;
    loop {
        if cancel.is_cancelled() {
            return false;
        }
        let now = Local::now();
        if in_active_window(window, now) {
            if announced {
                let _ = tx.send(EngineEvent::AccountNotice {
                    account_id: account_id.to_string(),
                    level: LogLevel::Info,
                    message: "已进入活跃时段，继续运行".into(),
                });
            }
            return true;
        }
        if !announced {
            announced = true;
            let _ = tx.send(EngineEvent::AccountNotice {
                account_id: account_id.to_string(),
                level: LogLevel::Info,
                message: format!(
                    "当前不在活跃时段（{}），等待到时段开始后自动继续",
                    settings.active_hours
                ),
            });
        }
        let mins = minutes_until_active(window, now).max(1);
        let sleep_secs = (mins * 60).min(60);
        if !cancel.sleep(Duration::from_secs(sleep_secs)) {
            return false;
        }
    }
}

fn minutes_until_active(window: Option<(u16, u16)>, now: chrono::DateTime<Local>) -> u64 {
    let Some((start, _end)) = window else {
        return 0;
    };
    let m = (now.hour() * 60 + now.minute()) as u16;
    if m < start {
        (start - m) as u64
    } else {
        (24 * 60 - m + start) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn active_window_handles_midnight() {
        let w = parse_active_hours("22:00-06:00");
        let at = |h, m| Local.with_ymd_and_hms(2026, 12, 27, h, m, 0).single().unwrap();
        assert!(in_active_window(w, at(23, 0)));
        assert!(in_active_window(w, at(5, 59)));
        assert!(!in_active_window(w, at(12, 0)));
        assert_eq!(minutes_until_active(w, at(21, 0)), 60);
        assert_eq!(minutes_until_active(w, at(6, 0)), 16 * 60);
    }

    #[test]
    fn settings_are_clamped() {
        let mut s = Settings::default();
        s.speed = 99.0;
        s.max_concurrency = 0;
        let s = s.sanitized();
        assert_eq!(s.speed, 2.0);
        assert_eq!(s.max_concurrency, 1);
    }

    #[test]
    fn empty_run_finishes() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("wangke-engine-test-{}", std::process::id()));
        let paths = Paths::from_root(&root);
        paths.ensure().unwrap();
        let handle = Engine::start(
            &paths,
            RunRequest { accounts: Vec::new() },
            Settings::default(),
        );
        let mut finished = false;
        for ev in handle.receiver().try_iter() {
            if matches!(ev, EngineEvent::RunFinished { .. }) {
                finished = true;
            }
        }
        // 异步协调线程可能还没发完，短暂等一下。
        for _ in 0..50 {
            if finished {
                break;
            }
            match handle.receiver().recv_timeout(Duration::from_millis(50)) {
                Ok(EngineEvent::RunFinished { .. }) => {
                    finished = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(finished);
        let _ = std::fs::remove_dir_all(&root);
    }
}
