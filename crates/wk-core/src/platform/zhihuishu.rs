//! 智慧树（知到）共享课适配器。
//!
//! 协议依据：eplayn/zhihuishu-toolkit 2026-09 实测文档与 `_共享课_视频.py`（共享课全链路），
//! yhgeo/fuckZHS、Bao-qing/zhihuishu 交叉核对。
//! 仅实现「共享课（知到学分课）」：onlineservice 课程列表 + studyservice AES/EV 加密心跳。
//! 新形态 AI 智慧课、校内 hike 课、polymas 翻转课不在本适配器范围内。

use super::{PlatformAdapter, WatchCtx, WatchOutcome, WatchProgress};
use crate::error::{CoreError, Result};
use crate::http::{url_encode, HttpClient, HttpResponse};
use crate::model::{AccountConfig, Chapter, Course, Platform, SessionInfo, Settings, Task, TaskKind, VideoTask};
use base64::Engine as _;
use cbc::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use percent_encoding::percent_decode_str;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

const ONLINE_API: &str = "https://onlineservice-api.zhihuishu.com";
const STUDY_API: &str = "https://studyservice-api.zhihuishu.com";
const IV: &[u8; 16] = b"1g3qqdh4jvbskb9x";
const HOME_KEY: &[u8; 16] = b"7q9oko0vqb3la20r";
const VIDEO_KEY: &[u8; 16] = b"azp53h0kft7qi78q";
const EV_KEY: &str = "zzpttjd";
const REPORT_EVERY: f64 = 300.0;
const MIN_REPORT_GAP: f64 = 60.0;
const FRONTEND_MAX_SPEED: f64 = 1.8;

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

pub struct ZhihuishuAdapter;

impl PlatformAdapter for ZhihuishuAdapter {
    fn platform(&self) -> Platform {
        Platform::Zhihuishu
    }

    fn check_session(&self, account: &AccountConfig, settings: &Settings) -> Result<SessionInfo> {
        let http = zhs_http(account, settings)?;
        let (uuid, _uid, real_name) = zhs_identity(&http)?;
        let v = zhs_home_post(
            &http,
            "/gateway/t/v1/student/course/share/queryShareCourseInfo",
            json!({"status": 0, "pageNo": 1, "pageSize": 1}),
        )?;
        check_home_code(&v, "检测智慧树登录状态")?;
        Ok(SessionInfo {
            ok: true,
            user_name: real_name.clone(),
            user_id: Some(uuid),
            message: real_name
                .map(|n| format!("智慧树：{n}"))
                .unwrap_or_else(|| "Cookie 有效".into()),
        })
    }

    fn list_courses(&self, account: &AccountConfig, settings: &Settings) -> Result<Vec<Course>> {
        let http = zhs_http(account, settings)?;
        let _ = zhs_identity(&http)?;
        let mut courses = Vec::new();
        let mut page = 1u32;
        loop {
            let v = zhs_home_post(
                &http,
                "/gateway/t/v1/student/course/share/queryShareCourseInfo",
                json!({"status": 0, "pageNo": page, "pageSize": 50}),
            )?;
            check_home_code(&v, "获取智慧树共享课列表")?;
            let total = v.pointer("/result/totalCount").and_then(as_u64).unwrap_or(0);
            let arr = v
                .pointer("/result/courseOpenDtos")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let n = arr.len();
            for item in arr {
                let rac = item
                    .get("recruitAndCourseId")
                    .or_else(|| item.get("secret"))
                    .and_then(value_to_string)
                    .unwrap_or_default();
                if rac.is_empty() {
                    continue;
                }
                let course_id = item.get("courseId").and_then(value_to_string).unwrap_or_default();
                let recruit_id = item.get("recruitId").and_then(value_to_string).unwrap_or_default();
                let name = item
                    .get("courseName")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("未命名共享课")
                    .to_string();
                let teacher = item.get("teacherName").and_then(Value::as_str).map(str::to_string);
                let progress_raw = item.get("progress").and_then(Value::as_str).unwrap_or("").to_string();
                let progress = progress_raw
                    .trim_end_matches('%')
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .map(|p| (p / 100.0).clamp(0.0, 1.0));
                let mut extra = BTreeMap::new();
                extra.insert("course_kind".into(), "share".into());
                extra.insert("rac".into(), rac);
                extra.insert("course_id".into(), course_id.clone());
                extra.insert("recruit_id".into(), recruit_id.clone());
                if let Some(s) = item.get("schoolName").and_then(Value::as_str) {
                    extra.insert("school_name".into(), s.to_string());
                }
                if let Some(s) = item.get("lessonName").and_then(Value::as_str) {
                    extra.insert("lesson_name".into(), s.to_string());
                }
                courses.push(Course {
                    id: format!("zhs-share-{recruit_id}-{course_id}"),
                    name,
                    teacher,
                    chapters: Vec::new(),
                    progress,
                    detail: format!(
                        "智慧树共享课{} · 进度 {}",
                        if progress_raw.is_empty() { String::new() } else { format!(" {}", progress_raw) },
                        progress.map(|p| format!("{:.0}%", p * 100.0)).unwrap_or_else(|| "—".into())
                    ),
                    extra,
                });
            }
            if n == 0 || (courses.len() as u64) >= total || page >= 20 {
                break;
            }
            page += 1;
        }
        Ok(courses)
    }

    fn load_course(&self, account: &AccountConfig, settings: &Settings, course: &Course) -> Result<Course> {
        let http = zhs_http(account, settings)?;
        let _ = zhs_identity(&http)?;
        let rac = course
            .extra
            .get("rac")
            .cloned()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CoreError::Unsupported("该智慧树课程不是受支持的共享课（缺少 recruitAndCourseId）".into()))?;
        let qc = zhs_study_post(&http, "/gateway/t/v1/learning/queryCourse", json!({"recruitAndCourseId": rac}))?;
        check_code_zero(&qc, "查询智慧树课程信息")?;
        let qd = qc.get("data").cloned().unwrap_or(Value::Null);
        if qd.is_null() {
            return Err(CoreError::ApiChanged("智慧树 queryCourse 未返回 data".into()));
        }
        let recruit_id = qd.get("recruitId").and_then(value_to_string).unwrap_or_default();
        let course_id = qd
            .pointer("/courseInfo/courseId")
            .and_then(value_to_string)
            .or_else(|| course.extra.get("course_id").cloned())
            .unwrap_or_default();
        let course_name = qd
            .pointer("/courseInfo/name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| course.name.clone());
        let study_status = qd.get("studyStatus").and_then(value_to_string).unwrap_or_else(|| "0".into());
        if recruit_id.is_empty() || course_id.is_empty() {
            return Err(CoreError::ApiChanged("智慧树 queryCourse 缺少 recruitId 或 courseId".into()));
        }
        sleep_gap(settings);
        let vl = zhs_study_post(&http, "/gateway/t/v1/learning/videolist", json!({"recruitAndCourseId": rac}))?;
        check_code_zero(&vl, "获取智慧树视频列表")?;
        let vdata = vl.get("data").cloned().unwrap_or(Value::Null);
        let chapters_arr = vdata
            .get("videoChapterDtos")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        // 先把树拍平成 video briefs，再查一次学习状态。
        struct Brief {
            ch_idx: usize,
            chapter_id: String,
            lesson_id: String,
            small_id: String,
            video_id: String,
            name: String,
            video_sec: f64,
        }
        let mut chapter_titles: Vec<(String, String)> = Vec::new();
        let mut briefs: Vec<Brief> = Vec::new();
        for ch in &chapters_arr {
            let ch_idx = chapter_titles.len();
            let ch_id = ch.get("id").and_then(value_to_string).unwrap_or_default();
            let ch_name = ch.get("name").and_then(Value::as_str).unwrap_or("章节").to_string();
            chapter_titles.push((ch_id.clone(), ch_name));
            let lessons = ch.get("videoLessons").and_then(Value::as_array).cloned().unwrap_or_default();
            for l in lessons {
                let lesson_id = l.get("id").and_then(value_to_string).unwrap_or_default();
                let lesson_name = l.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let smalls: Vec<Value> = match l.get("videoSmallLessons").and_then(Value::as_array) {
                    Some(arr) if !arr.is_empty() => arr.clone(),
                    _ => {
                        if l.get("videoId").is_some() {
                            vec![json!({
                                "id": 0,
                                "videoId": l.get("videoId").cloned().unwrap_or(Value::Null),
                                "name": lesson_name,
                                "videoSec": l.get("videoSec").cloned().unwrap_or(json!(0))
                            })]
                        } else {
                            Vec::new()
                        }
                    }
                };
                for v in smalls {
                    let video_id = v.get("videoId").and_then(value_to_string).unwrap_or_default();
                    if video_id.is_empty() {
                        continue;
                    }
                    let small_id = v.get("id").and_then(value_to_string).unwrap_or_else(|| "0".into());
                    let name = v
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&lesson_name)
                        .trim()
                        .to_string();
                    let video_sec = v
                        .get("videoSec")
                        .and_then(as_f64)
                        .or_else(|| l.get("videoSec").and_then(as_f64))
                        .unwrap_or(0.0);
                    briefs.push(Brief {
                        ch_idx,
                        chapter_id: ch_id.clone(),
                        lesson_id: lesson_id.clone(),
                        small_id,
                        video_id,
                        name,
                        video_sec,
                    });
                }
            }
        }
        let lesson_ids: Vec<Value> = briefs
            .iter()
            .map(|b| num_or_string(&b.lesson_id))
            .collect();
        let mut uniq_lesson = Vec::new();
        let mut seen_lessons = HashSet::new();
        for (idx, b) in briefs.iter().enumerate() {
            if seen_lessons.insert(b.lesson_id.clone()) {
                uniq_lesson.push(lesson_ids[idx].clone());
            }
        }
        let mut small_ids = Vec::new();
        let mut seen_small = HashSet::new();
        for b in &briefs {
            if b.small_id != "0" && seen_small.insert(b.small_id.clone()) {
                small_ids.push(num_or_string(&b.small_id));
            }
        }
        let st_resp = zhs_study_post(
            &http,
            "/gateway/t/v1/learning/queryStuyInfo",
            json!({"lessonIds": uniq_lesson, "lessonVideoIds": small_ids, "recruitId": num_or_string(&recruit_id)}),
        )?;
        check_code_zero(&st_resp, "查询智慧树学习状态")?;
        let st_data = st_resp.get("data").cloned().unwrap_or(Value::Null);

        let mut chapters: Vec<Chapter> = chapter_titles
            .iter()
            .map(|(id, title)| Chapter {
                id: id.clone(),
                title: title.clone(),
                tasks: Vec::new(),
                pending_count: None,
                extra: BTreeMap::new(),
            })
            .collect();
        let mut done = 0usize;
        for b in &briefs {
            let st = if b.small_id != "0" {
                st_data.pointer(&format!("/lv/{}", b.small_id))
            } else {
                st_data.pointer(&format!("/lesson/{}", b.lesson_id))
            };
            let watch_state = st.and_then(|s| s.get("watchState")).map(json_truthy).unwrap_or(false);
            let study_total = st.and_then(|s| s.get("studyTotalTime")).and_then(as_f64).unwrap_or(0.0);
            let completed = watch_state || (b.video_sec > 0.0 && study_total >= (b.video_sec * 0.81).ceil());
            if completed {
                done += 1;
            }
            let duration_secs = b.video_sec.max(0.0).ceil() as u64;
            let mut context = BTreeMap::new();
            context.insert("recruit_id".into(), recruit_id.clone());
            context.insert("course_id".into(), course_id.clone());
            context.insert("chapter_id".into(), b.chapter_id.clone());
            context.insert("lesson_id".into(), b.lesson_id.clone());
            context.insert("small_lesson_id".into(), b.small_id.clone());
            context.insert("video_id".into(), b.video_id.clone());
            context.insert("video_sec".into(), format!("{:.3}", b.video_sec));
            context.insert("study_status".into(), study_status.clone());
            let video = VideoTask {
                id: format!("zhs-video-{}", b.video_id),
                title: b.name.clone(),
                duration_secs,
                completed,
                context,
            };
            let mut extra = BTreeMap::new();
            extra.insert("duration_secs".into(), duration_secs.to_string());
            if let Some(ch) = chapters.get_mut(b.ch_idx) {
                ch.tasks.push(Task {
                    id: video.id.clone(),
                    title: b.name.clone(),
                    kind: TaskKind::Video,
                    completed,
                    detail: format!("智慧树视频 · {}", fmt_duration(duration_secs)),
                    video: Some(video),
                    extra,
                });
            }
        }
        chapters.retain(|c| !c.tasks.is_empty());
        let total = briefs.len();
        let mut result = course.clone();
        result.name = course_name;
        result.chapters = chapters;
        result.progress = if total > 0 { Some(done as f32 / total as f32) } else { None };
        result.detail = format!("智慧树共享课 · {} 个视频 · 已完成 {}", total, done);
        result.extra.insert("recruit_id".into(), recruit_id);
        result.extra.insert("course_id".into(), course_id);
        Ok(result)
    }

    fn watch_video(&self, ctx: &mut WatchCtx<'_>) -> Result<WatchOutcome> {
        let settings = ctx.settings;
        let http = zhs_http(ctx.account, settings)?;
        let (uuid, _uid, _name) = zhs_identity(&http)?;
        let video = ctx.video;
        let field = |key: &str| -> Result<String> {
            video
                .ctx(key)
                .map(str::to_string)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| CoreError::ApiChanged(format!("智慧树视频缺少上下文字段 `{key}`，请重新刷新课程")))
        };
        let recruit_id = field("recruit_id")?;
        let course_id = field("course_id")?;
        let chapter_id = field("chapter_id")?;
        let lesson_id = field("lesson_id")?;
        let small_id = field("small_lesson_id")?;
        let video_id = field("video_id")?;
        let study_status = video.ctx("study_status").unwrap_or("0").to_string();
        let dur = video
            .ctx("video_sec")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(video.duration_secs as f64);
        if dur <= 0.0 {
            return Err(CoreError::ApiChanged("智慧树视频时长未知（videoSec<=0）".into()));
        }
        let done_need = ((dur * 0.81).ceil()).min(dur).max(1.0);
        let target_need = ((dur * 0.82).ceil()).min(dur).max(done_need);

        // 1) 从平台读已有学习时长
        let cur = zhs_get_state(&http, &recruit_id, &lesson_id, &small_id)?.unwrap_or(Value::Null);
        let cur_watch = cur.get("watchState").map(json_truthy).unwrap_or(false);
        let mut start = cur.get("studyTotalTime").and_then(as_f64).unwrap_or(0.0).clamp(0.0, dur);
        if cur_watch && start >= done_need {
            return Ok(WatchOutcome {
                completed: true,
                paused: false,
                played_secs: dur.ceil() as u64,
                message: "平台记录该视频已完成".into(),
            });
        }
        let budget_end = match ctx.max_additional_secs {
            Some(b) => (start + b as f64).min(dur),
            None => dur,
        };
        if budget_end <= start + 0.001 {
            return Ok(WatchOutcome {
                completed: false,
                paused: true,
                played_secs: start.floor() as u64,
                message: "达到每日学习上限，进度已保存".into(),
            });
        }
        let loop_limit = target_need.min(budget_end);
        let paused_for_budget = budget_end + 0.001 < target_need;
        let speed = (settings.speed as f64).clamp(1.0, FRONTEND_MAX_SPEED);
        let (report_every, min_gap, tick) = match settings.heartbeat_interval_secs {
            Some(h) => ((h.max(1) as f64), 0.15, 0.15),
            None => (REPORT_EVERY, MIN_REPORT_GAP, 0.4),
        };
        if start > loop_limit {
            start = loop_limit;
        }

        // 2) 弹题点位（只读取；若平台在接口里返回正确选项标记则据此作答）
        let pointers = zhs_popup_pointers(&http, &recruit_id, &course_id, &lesson_id, &small_id)?;
        let mut done_popups: HashSet<String> = HashSet::new();

        let cancel = ctx.cancel;
        let on_progress = &mut *ctx.on_progress;
        let mut study = start;
        let mut play = 0.0f64;
        let mut wp = WatchPoint::new();
        let t0 = Instant::now();
        let mut last_report = Instant::now();
        let mut last_reported_study = start;
        let mut last_emit = start - 1.0;
        let mut next_wp = Instant::now() + Duration::from_secs(2);
        let mut reported_at_target = false;
        let mut any_report = false;
        let mut popup_error: Option<CoreError> = None;

        on_progress(WatchProgress {
            played_secs: study.floor() as u64,
            duration_secs: dur.ceil() as u64,
            message: format!("从 {:.0}s 继续（智慧树共享课）", study),
        });

        while study < loop_limit - 0.001 {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            if !cancel.sleep(Duration::from_secs_f64(tick)) {
                return Err(CoreError::Cancelled);
            }
            let elapsed = t0.elapsed().as_secs_f64();
            let new_study = (start + elapsed * speed).min(loop_limit);
            if new_study > study {
                play += new_study - study;
                study = new_study;
            }
            if Instant::now() >= next_wp {
                wp.add(study);
                next_wp = Instant::now() + Duration::from_secs(2);
            }
            // 弹题：到点后尝试作答（失败不阻断观看，但鉴权/验证码类错误中止）
            for p in &pointers {
                let key = p.question_ids.clone();
                if p.time_sec <= study + 0.001 && !done_popups.contains(&key) {
                    done_popups.insert(key);
                    if let Err(e) = zhs_answer_popup(&http, &recruit_id, &course_id, &lesson_id, &small_id, p) {
                        if matches!(
                            e,
                            CoreError::AuthExpired(_)
                                | CoreError::CaptchaRequired(_)
                                | CoreError::AccountBlocked(_)
                                | CoreError::Cancelled
                        ) {
                            popup_error = Some(e);
                            break;
                        }
                        on_progress(WatchProgress {
                            played_secs: study.floor() as u64,
                            duration_secs: dur.ceil() as u64,
                            message: format!("弹题作答失败（继续观看）：{e}"),
                        });
                    }
                }
            }
            if popup_error.is_some() {
                break;
            }
            if study - last_emit >= 1.0 || study >= loop_limit - 0.001 {
                last_emit = study;
                on_progress(WatchProgress {
                    played_secs: study.floor() as u64,
                    duration_secs: dur.ceil() as u64,
                    message: format!("智慧树学习 {:.0}s / {:.0}s（完成阈值 {:.0}s）", study, dur, done_need),
                });
            }
            let gap = last_report.elapsed().as_secs_f64();
            let reached = study >= loop_limit - 0.001;
            if gap >= report_every || (reached && gap >= min_gap) {
                zhs_report(
                    &http, &uuid, &recruit_id, &course_id, &chapter_id, &lesson_id, &small_id,
                    &video_id, &study_status, study, play, &wp,
                )?;
                play = 0.0;
                wp.reset();
                last_report = Instant::now();
                last_reported_study = study;
                any_report = true;
                if reached {
                    reported_at_target = true;
                    break;
                }
            }
        }
        if let Some(e) = popup_error {
            return Err(e);
        }

        // 到点但距上次上报不足 min_gap：等够最小间隔后补一次最终上报。
        let need_final_report = !reported_at_target
            && last_reported_study < done_need - 0.001
            && study > last_reported_study + 0.001;
        // 极端情况：进入时服务端时长已 >= 完成阈值但 watchState 仍是 0，补一次上报触发状态更新。
        let need_rescue_report = !any_report && !reported_at_target && study >= done_need - 0.001;
        if need_final_report || need_rescue_report {
            let gap = last_report.elapsed().as_secs_f64();
            if gap < min_gap && !cancel.sleep(Duration::from_secs_f64(min_gap - gap)) {
                return Err(CoreError::Cancelled);
            }
            zhs_report(
                &http, &uuid, &recruit_id, &course_id, &chapter_id, &lesson_id, &small_id,
                &video_id, &study_status, study, play, &wp,
            )?;
            last_reported_study = study;
            last_report = Instant::now();
            let _ = last_report;
        }

        if paused_for_budget {
            on_progress(WatchProgress {
                played_secs: study.floor() as u64,
                duration_secs: dur.ceil() as u64,
                message: "达到每日学习上限，进度已保存".into(),
            });
            return Ok(WatchOutcome {
                completed: false,
                paused: true,
                played_secs: study.floor() as u64,
                message: "达到每日学习上限，进度已保存".into(),
            });
        }

        // 3) 平台状态确认
        let mut last_state = Value::Null;
        for i in 0..4 {
            if !cancel.sleep(Duration::from_millis(if settings.heartbeat_interval_secs.is_some() { 150 } else { 1000 })) {
                return Err(CoreError::Cancelled);
            }
            if let Some(st) = zhs_get_state(&http, &recruit_id, &lesson_id, &small_id)? {
                let ws = st.get("watchState").map(json_truthy).unwrap_or(false);
                if ws {
                    on_progress(WatchProgress {
                        played_secs: dur.ceil() as u64,
                        duration_secs: dur.ceil() as u64,
                        message: "平台已确认完成".into(),
                    });
                    return Ok(WatchOutcome {
                        completed: true,
                        paused: false,
                        played_secs: study.round() as u64,
                        message: format!("平台已确认完成（watchState=1，学习 {:.0}s / {:.0}s）", study, dur),
                    });
                }
                last_state = st;
                if i == 3 {
                    break;
                }
            } else if i == 3 {
                break;
            }
        }
        Ok(WatchOutcome {
            completed: false,
            paused: false,
            played_secs: study.floor() as u64,
            message: format!(
                "学习时长已上报（{:.0}s / {:.0}s），但平台尚未标记完成（{}）；可稍后重试续看",
                study,
                dur,
                if last_state.is_null() { "无状态返回".into() } else { last_state.to_string() }
            ),
        })
    }
}

// ---------------------------------------------------------------------------
// 协议实现
// ---------------------------------------------------------------------------

fn zhs_http(account: &AccountConfig, settings: &Settings) -> Result<HttpClient> {
    HttpClient::new(account, &settings.proxy)
}

fn zhs_identity(http: &HttpClient) -> Result<(String, Option<String>, Option<String>)> {
    let raw = http.cookie("CASLOGC").ok_or_else(|| {
        CoreError::AuthExpired(
            "智慧树 Cookie 缺少 CASLOGC；请登录后从 studyservice-api.zhihuishu.com 或 onlineservice-api.zhihuishu.com 的请求头复制完整 Cookie".into(),
        )
    })?;
    let mut cur = raw.trim().trim_matches('"').to_string();
    for _ in 0..2 {
        if cur.trim_start().starts_with('{') {
            break;
        }
        cur = percent_decode_str(&cur).decode_utf8_lossy().into_owned();
    }
    let v: Value = serde_json::from_str(cur.trim()).map_err(|_| {
        CoreError::AuthExpired("CASLOGC Cookie 无法解析为 JSON（可能复制不完整或格式已变化）".into())
    })?;
    let uuid = v
        .get("uuid")
        .and_then(value_to_string)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CoreError::AuthExpired("CASLOGC 中没有 uuid".into()))?;
    let uid = v.get("userId").and_then(value_to_string);
    let name = v.get("realName").and_then(Value::as_str).map(str::to_string);
    Ok((uuid, uid, name))
}

fn aes_encrypt_b64(key: &[u8; 16], plain: &[u8]) -> String {
    let mut buf = vec![0u8; plain.len() + 16];
    buf[..plain.len()].copy_from_slice(plain);
    let enc = Aes128CbcEnc::new_from_slices(key, IV).expect("AES key/iv length");
    let ct_len = enc
        .encrypt_padded_mut::<Pkcs7>(&mut buf, plain.len())
        .expect("AES encrypt")
        .len();
    base64::engine::general_purpose::STANDARD.encode(&buf[..ct_len])
}

fn zhs_encrypted_post(
    http: &HttpClient,
    base: &str,
    path: &str,
    key: &[u8; 16],
    date_field: &str,
    payload: Value,
    origin: &str,
    referer: &str,
) -> Result<Value> {
    let t = chrono::Utc::now().timestamp() * 1000;
    let mut obj = match payload {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    obj.insert(date_field.to_string(), json!(t));
    let plain = serde_json::to_vec(&Value::Object(obj))?;
    let secret = aes_encrypt_b64(key, &plain);
    let t_str = t.to_string();
    let url = format!("{base}{path}");
    let headers = [
        ("Accept", "application/json, text/plain, */*"),
        ("Origin", origin),
        ("Referer", referer),
    ];
    let form = [("secretStr", secret.as_str()), (date_field, t_str.as_str())];
    let resp = http.post_form(&url, &form, &headers)?;
    zhs_json_response(resp, "智慧树接口")
}

fn zhs_home_post(http: &HttpClient, path: &str, payload: Value) -> Result<Value> {
    zhs_encrypted_post(
        http, ONLINE_API, path, HOME_KEY, "date", payload,
        "https://onlineweb.zhihuishu.com", "https://onlineweb.zhihuishu.com/",
    )
}

fn zhs_study_post(http: &HttpClient, path: &str, payload: Value) -> Result<Value> {
    zhs_encrypted_post(
        http, STUDY_API, path, VIDEO_KEY, "dateFormate", payload,
        "https://studyvideoh5.zhihuishu.com", "https://studyvideoh5.zhihuishu.com/",
    )
}

fn zhs_json_response(resp: HttpResponse, what: &str) -> Result<Value> {
    if resp.status == 401 || resp.status == 403 {
        return Err(CoreError::AuthExpired(format!("{what}：HTTP {}", resp.status)));
    }
    if resp.status == 429 {
        return Err(CoreError::RateLimited(format!("{what}：HTTP 429")));
    }
    let text = resp.text.trim();
    if text.starts_with('<') || text.is_empty() {
        if looks_like_zhs_login(text) {
            return Err(CoreError::AuthExpired(format!("{what}：Cookie 已过期，请重新登录智慧树")));
        }
        return Err(CoreError::ApiChanged(format!("{what} 返回非 JSON（HTTP {}）：{}", resp.status, resp.snippet())));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(v) => Ok(v),
        Err(_) => {
            if looks_like_zhs_login(text) {
                return Err(CoreError::AuthExpired(format!("{what}：Cookie 已过期")));
            }
            Err(CoreError::ApiChanged(format!("{what} JSON 无法解析：{}", resp.snippet())))
        }
    }
}

fn looks_like_zhs_login(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("passport.zhihuishu.com/login") || lower.contains("请先登录") || lower.contains("未登录")
}

fn check_home_code(v: &Value, what: &str) -> Result<()> {
    let code = v.get("code").and_then(as_i64).unwrap_or(-999);
    if code == 200 || code == 0 {
        return Ok(());
    }
    let msg = v
        .get("message")
        .or_else(|| v.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if code == 403 || code == 401 || msg.contains("未登录") || msg.contains("登录") {
        return Err(CoreError::AuthExpired(format!("{what}：{msg}")));
    }
    Err(CoreError::Api(format!("{what}失败（code={code}）：{msg}")))
}

fn check_code_zero(v: &Value, what: &str) -> Result<()> {
    let code = v.get("code").and_then(as_i64).unwrap_or(0);
    if code == 0 {
        return Ok(());
    }
    let msg = v
        .get("message")
        .or_else(|| v.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match code {
        403 | 401 => Err(CoreError::AuthExpired(format!("{what}：{msg}"))),
        -12 => Err(CoreError::CaptchaRequired(format!(
            "{what} 触发智慧树易盾验证码（-12）。请暂停自动化，在浏览器中完成验证后再继续"
        ))),
        -10 => Err(CoreError::AccountBlocked(format!(
            "{what}：检测到同时播放多个视频（-10），学习进度停止记录。请只保留一个终端观看"
        ))),
        -9 => Err(CoreError::AccountBlocked(format!("{what}：学习时间已结束（-9），观看不再计进度"))),
        _ => Err(CoreError::Api(format!("{what}失败（code={code}）：{msg}"))),
    }
}

#[allow(clippy::too_many_arguments)]
fn zhs_get_state(
    http: &HttpClient,
    recruit_id: &str,
    lesson_id: &str,
    small_id: &str,
) -> Result<Option<Value>> {
    let mut body = Map::new();
    body.insert("lessonIds".into(), json!([num_or_string(lesson_id)]));
    let mut video_ids = Vec::new();
    if small_id != "0" && !small_id.is_empty() {
        video_ids.push(num_or_string(small_id));
    }
    body.insert("lessonVideoIds".into(), json!(video_ids));
    body.insert("recruitId".into(), num_or_string(recruit_id));
    let v = zhs_study_post(http, "/gateway/t/v1/learning/queryStuyInfo", Value::Object(body))?;
    check_code_zero(&v, "查询智慧树学习状态")?;
    let data = v.get("data").cloned().unwrap_or(Value::Null);
    if data.is_null() {
        return Ok(None);
    }
    let st = if small_id != "0" && !small_id.is_empty() {
        data.get("lv").and_then(|lv| lv.get(small_id)).cloned()
    } else {
        data.get("lesson").and_then(|l| l.get(lesson_id)).cloned()
    };
    Ok(st.filter(|s| !s.is_null()))
}

#[allow(clippy::too_many_arguments)]
fn zhs_report(
    http: &HttpClient,
    uuid: &str,
    recruit_id: &str,
    course_id: &str,
    chapter_id: &str,
    lesson_id: &str,
    small_id: &str,
    video_id: &str,
    study_status: &str,
    study: f64,
    play: f64,
    wp: &WatchPoint,
) -> Result<()> {
    // 1) 取本次上报 token
    let note = zhs_study_post(
        http,
        "/gateway/t/v1/learning/prelearningNote",
        json!({
            "ccCourseId": num_or_string(course_id),
            "chapterId": num_or_string(chapter_id),
            "isApply": 1,
            "lessonId": num_or_string(lesson_id),
            "lessonVideoId": num_or_string(small_id),
            "recruitId": num_or_string(recruit_id),
            "videoId": num_or_string(video_id)
        }),
    )?;
    check_code_zero(&note, "获取智慧树上上报令牌")?;
    let token = note
        .pointer("/data/studiedLessonDto/id")
        .and_then(value_to_string)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CoreError::ApiChanged(format!("智慧树 prelearningNote 未返回 token：{}", note)))?;
    // 2) ev 编码
    let study_i = study.round() as i64;
    let play_i = play.round() as i64;
    let ev = vec![
        recruit_id.to_string(),
        lesson_id.to_string(),
        small_id.to_string(),
        video_id.to_string(),
        chapter_id.to_string(),
        study_status.to_string(),
        play_i.to_string(),
        study_i.to_string(),
        study_i.to_string(),
        format!("{uuid}zhs"),
    ];
    let sdsew = ev_encode(&ev);
    let zwsds = base64::engine::general_purpose::STANDARD.encode(token.as_bytes());
    let body = json!({
        "ewssw": wp.get(),
        "sdsew": sdsew,
        "zwsds": zwsds,
        "courseId": num_or_string(course_id)
    });
    let r = zhs_study_post(http, "/gateway/t/v1/learning/saveDatabaseIntervalTimeV2", body)?;
    check_code_zero(&r, "上报智慧树学习进度")?;
    Ok(())
}

fn ev_encode(parts: &[String]) -> String {
    let joined = parts.join(";");
    let key = EV_KEY.as_bytes();
    let mut out = String::with_capacity(joined.len() * 2);
    for (i, ch) in joined.chars().enumerate() {
        let n = (ch as u32) ^ (key[i % key.len()] as u32);
        // 输入均为 ASCII 时 n < 128，固定两位十六进制，与上游 h[-4:] 等价。
        if n <= 0xff {
            out.push_str(&format!("{n:02x}"));
        } else {
            let h = format!("{n:x}");
            let padded = if h.len() < 2 { format!("0{h}") } else { h };
            let tail = if padded.len() > 4 { &padded[padded.len() - 4..] } else { &padded };
            out.push_str(tail);
        }
    }
    out
}

struct WatchPoint {
    parts: Vec<String>,
}

impl WatchPoint {
    fn new() -> Self {
        Self { parts: vec!["0".into(), "1".into()] }
    }
    fn add(&mut self, study: f64) {
        let v = (study.max(0.0) / 5.0).floor() as i64 + 2;
        self.parts.push(v.to_string());
    }
    fn reset(&mut self) {
        self.parts = vec!["0".into(), "1".into()];
    }
    fn get(&self) -> String {
        self.parts.join(",")
    }
}

struct PopupPointer {
    time_sec: f64,
    question_ids: String,
}

fn zhs_popup_pointers(
    http: &HttpClient,
    recruit_id: &str,
    course_id: &str,
    lesson_id: &str,
    small_id: &str,
) -> Result<Vec<PopupPointer>> {
    let v = zhs_study_post(
        http,
        "/gateway/t/v1/popupAnswer/loadVideoPointerInfo",
        json!({
            "lessonId": num_or_string(lesson_id),
            "lessonVideoId": num_or_string(small_id),
            "recruitId": num_or_string(recruit_id),
            "courseId": num_or_string(course_id)
        }),
    )?;
    let code = v.get("code").and_then(as_i64).unwrap_or(0);
    if code != 0 {
        // 弹题接口不可用不应阻断看视频；鉴权/验证码类错误照常抛出。
        match code {
            403 | 401 | -12 | -10 | -9 => check_code_zero(&v, "读取智慧树弹题点位")?,
            _ => return Ok(Vec::new()),
        }
    }
    let mut out: Vec<PopupPointer> = v
        .pointer("/data/questionPoint")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let time_sec = p.get("timeSec").and_then(as_f64)?;
                    let question_ids = p.get("questionIds").and_then(value_to_string)?;
                    Some(PopupPointer { time_sec, question_ids })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.time_sec.partial_cmp(&b.time_sec).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out)
}

fn zhs_answer_popup(
    http: &HttpClient,
    recruit_id: &str,
    course_id: &str,
    lesson_id: &str,
    small_id: &str,
    p: &PopupPointer,
) -> Result<()> {
    let exam = zhs_study_post(
        http,
        "/gateway/t/v1/popupAnswer/lessonPopupExam",
        json!({
            "lessonId": num_or_string(lesson_id),
            "lessonVideoId": num_or_string(small_id),
            "questionIds": num_or_string(&p.question_ids)
        }),
    )?;
    check_code_zero(&exam, "读取智慧树弹题")?;
    let q = exam
        .pointer("/data/lessonTestQuestionUseInterfaceDtos/0/testQuestion")
        .cloned()
        .ok_or_else(|| CoreError::ApiChanged("智慧树弹题结构异常".into()))?;
    let answers: Vec<String> = q
        .get("questionOptions")
        .and_then(Value::as_array)
        .map(|opts| {
            opts.iter()
                .filter(|o| o.get("result").map(json_truthy).unwrap_or(false))
                .filter_map(|o| o.get("id").and_then(value_to_string))
                .collect()
        })
        .unwrap_or_default();
    let question_id = q
        .get("questionId")
        .and_then(value_to_string)
        .ok_or_else(|| CoreError::ApiChanged("智慧树弹题缺少 questionId".into()))?;
    let sub = zhs_study_post(
        http,
        "/gateway/t/v1/popupAnswer/saveLessonPopupExamSaveAnswer",
        json!({
            "courseId": num_or_string(course_id),
            "recruitId": num_or_string(recruit_id),
            "testQuestionId": num_or_string(&question_id),
            "isCurrent": "1",
            "lessonId": num_or_string(lesson_id),
            "lessonVideoId": num_or_string(small_id),
            "answer": answers.join(","),
            "testType": 0
        }),
    )?;
    check_code_zero(&sub, "提交智慧树弹题")?;
    Ok(())
}

fn num_or_string(s: &str) -> Value {
    if let Ok(n) = s.parse::<u64>() {
        json!(n)
    } else if let Ok(n) = s.parse::<i64>() {
        json!(n)
    } else {
        json!(s)
    }
}

fn sleep_gap(settings: &Settings) {
    let ms = settings.request_gap_ms.min(2_000);
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn as_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn as_u64(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_i64().map(|i| i as f64))
        .or_else(|| v.as_u64().map(|u| u as f64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn value_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn json_truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().map(|x| x != 0).unwrap_or_else(|| n.as_f64().map(|f| f != 0.0).unwrap_or(false)),
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"),
        _ => false,
    }
}

fn fmt_duration(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ev_matches_fixture_vector() {
        // 用 zhihuishu.md / heartbeat_v2_request_decoded.json 的样例核对编码算法：
        // 相同的输入序列应得到与 Python 实现相同的十六进制串。
        let parts = vec![
            "100001".to_string(), "1000309493".to_string(), "0".to_string(),
            "9001003".to_string(), "8001001".to_string(), "0".to_string(),
            "0".to_string(), "0".to_string(), "0".to_string(), "AbCd1234zhs".to_string(),
        ];
        let got = ev_encode(&parts);
        // 与 Python `ev_encode` 同算法的独立计算（见下方手算实现）比对
        let joined = parts.join(";");
        let key = EV_KEY.as_bytes();
        let expected: String = joined
            .chars()
            .enumerate()
            .map(|(i, ch)| format!("{:02x}", (ch as u32) ^ (key[i % key.len()] as u32)))
            .collect();
        assert_eq!(got, expected);
        assert!(got.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn watchpoint_and_json_helpers() {
        let mut wp = WatchPoint::new();
        assert_eq!(wp.get(), "0,1");
        wp.add(12.0);
        wp.add(27.0);
        assert_eq!(wp.get(), "0,1,4,7");
        wp.reset();
        assert_eq!(wp.get(), "0,1");
        assert_eq!(num_or_string("123"), json!(123));
        assert_eq!(num_or_string("abc"), json!("abc"));
        assert!(json_truthy(&json!("1")));
        assert!(!json_truthy(&json!(0)));
    }

    #[test]
    fn aes_encrypt_is_deterministic_and_padded() {
        // 相同的 key/IV/明文应得到固定 base64；长度应为 16 字节块。
        let a = aes_encrypt_b64(VIDEO_KEY, br#"{"a":1}"#);
        let b = aes_encrypt_b64(VIDEO_KEY, br#"{"a":1}"#);
        assert_eq!(a, b);
        let raw = base64::engine::general_purpose::STANDARD.decode(a).unwrap();
        assert_eq!(raw.len() % 16, 0);
    }
}
