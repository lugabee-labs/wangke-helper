//! 雨课堂（yuketang.cn，含学校子域）适配器。
//!
//! 协议依据（2026-12 采集）：
//! - hotwords123/yuketang-auto-study：`/v/course_meta/user_info`、`/v2/api/web/classrooms/{id}`、
//!   `/mooc-api/v1/lms/learn/course/chapter`、`/mooc-api/v1/lms/learn/leaf_info/...`、
//!   `/video-log/get_video_watch_progress/`、`/video-log/heartbeat/` 的完整可运行实现。
//! - thuhollow2/yuketang、MuWinds/yuketangHelperBUU、RytterMohn/XDU-Course-Pass：交叉核对
//!   Cookie/CSRF 头、批量心跳字段与旧版课程列表接口。
//!
//! 只处理视频（leaf_type=0）任务点；课件/讨论/作业不自动完成。

use super::{PlatformAdapter, WatchCtx, WatchOutcome, WatchProgress};
use crate::error::{CoreError, Result};
use crate::http::{url_encode, HttpClient, HttpResponse};
use crate::model::{AccountConfig, Chapter, Course, Platform, SessionInfo, Settings, Task, TaskKind, VideoTask};
use rand::Rng;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::time::Duration;

const DEFAULT_DOMAIN: &str = "pro.yuketang.cn";
/// 当学校部署既无 duration、也无法从 mp4/ size 推得时长时的保守兜底（秒）。
const YKT_FALLBACK_DURATION: f64 = 900.0;

pub struct YuketangAdapter;

impl PlatformAdapter for YuketangAdapter {
    fn platform(&self) -> Platform {
        Platform::Yuketang
    }

    fn check_session(&self, http: &HttpClient, account: &AccountConfig, _settings: &Settings) -> Result<SessionInfo> {
        require_ykt_cookie(&http)?;
        let base = ykt_base(account);
        let url = format!("{base}/v/course_meta/user_info");
        let v = ykt_get_json(&http, &url, &ykt_headers(&http, None))?;
        let ok = v.get("success").and_then(Value::as_bool) == Some(true)
            || v.get("errcode").and_then(as_i64) == Some(0);
        if !ok {
            return Err(classify_ykt(&v, "检测雨课堂登录状态"));
        }
        let profile = v
            .pointer("/data/user_profile")
            .or_else(|| v.pointer("/data/userInfo"))
            .cloned()
            .unwrap_or(Value::Null);
        let uid = profile
            .get("user_id")
            .or_else(|| profile.get("id"))
            .and_then(value_to_string);
        let name = ["nickname", "name", "realname"]
            .iter()
            .find_map(|k| {
                profile
                    .get(k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
        Ok(SessionInfo {
            ok: true,
            message: name
                .as_ref()
                .map(|n| format!("雨课堂：{n}"))
                .unwrap_or_else(|| "Cookie 有效".into()),
            user_name: name,
            user_id: uid,
        })
    }

    fn list_courses(&self, http: &HttpClient, account: &AccountConfig, _settings: &Settings) -> Result<Vec<Course>> {
        require_ykt_cookie(&http)?;
        let base = ykt_base(account);

        // 1) 新版课程列表（/v2/api/web/courses/list?identity=2）
        let mut new_err: Option<CoreError> = None;
        let new_url = format!("{base}/v2/api/web/courses/list?identity=2");
        let mut headers = ykt_headers(&http, None);
        headers.push(("Referer".into(), format!("{base}/v2/web/index")));
        match ykt_get_json(&http, &new_url, &headers) {
            Ok(v) => {
                let ok = v.get("errcode").and_then(as_i64) == Some(0)
                    || v.get("success").and_then(Value::as_bool) == Some(true)
                    || v.pointer("/data/list").is_some();
                if ok {
                    let list = v
                        .pointer("/data/list")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if !list.is_empty() {
                        return Ok(parse_ykt_new_courses(&list, ykt_uv_id(&http, account).as_deref().unwrap_or("")));
                    }
                    // 列表为空：可能确实没课，也可能是该域名的空壳；继续试旧接口。
                } else {
                    let err = classify_ykt(&v, "获取雨课堂课程列表");
                    if matches!(err, CoreError::AuthExpired(_) | CoreError::CaptchaRequired(_)) {
                        return Err(err);
                    }
                    new_err = Some(err);
                }
            }
            Err(e) => {
                if matches!(e, CoreError::AuthExpired(_) | CoreError::CaptchaRequired(_)) {
                    return Err(e);
                }
                new_err = Some(e);
            }
        }

        // 2) 旧版课程列表（需要 uv_id / university_id Cookie）
        let uv = ykt_uv_id(&http, account).unwrap_or_default();
        let old_url = format!(
            "{base}/mooc-api/v1/lms/user/user-courses/?status=1&page=1&no_page=1&term=latest&uv_id={}",
            url_encode(&uv)
        );
        match ykt_get_json(&http, &old_url, &ykt_headers(&http, None)) {
            Ok(v) => {
                let list = v
                    .pointer("/data/product_list")
                    .and_then(Value::as_array)
                    .cloned();
                if let Some(list) = list {
                    return Ok(parse_ykt_old_courses(&list, &http, &uv));
                }
                if v.get("success").and_then(Value::as_bool) == Some(true) {
                    return Ok(Vec::new());
                }
                let err = classify_ykt(&v, "获取雨课堂课程列表（旧接口）");
                if matches!(err, CoreError::AuthExpired(_) | CoreError::CaptchaRequired(_)) {
                    return Err(err);
                }
                match new_err {
                    Some(e) => Err(e),
                    None => Ok(Vec::new()),
                }
            }
            Err(e) => {
                if matches!(e, CoreError::AuthExpired(_) | CoreError::CaptchaRequired(_)) {
                    return Err(e);
                }
                match new_err {
                    Some(e) => Err(e),
                    None => Ok(Vec::new()),
                }
            }
        }
    }

    fn load_course(&self, http: &HttpClient, account: &AccountConfig, settings: &Settings, course: &Course) -> Result<Course> {
        require_ykt_cookie(&http)?;
        let base = ykt_base(account);
        let classroom_id = course
            .extra
            .get("classroom_id")
            .cloned()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CoreError::ApiChanged("雨课堂课程缺少 classroom_id".into()))?;

        // 班级详情：course_sign / uv_id / 教师名
        let class_url = format!("{base}/v2/api/web/classrooms/{classroom_id}?role=5");
        let mut class_info = Value::Null;
        match ykt_get_json(&http, &class_url, &ykt_headers(&http, Some(&classroom_id))) {
            Ok(v) if v.get("errcode").and_then(as_i64) == Some(0) || v.get("success").and_then(Value::as_bool) == Some(true) => {
                class_info = v.get("data").cloned().unwrap_or(Value::Null);
            }
            Ok(v) => {
                let err = classify_ykt(&v, "获取雨课堂班级信息");
                if matches!(err, CoreError::AuthExpired(_) | CoreError::CaptchaRequired(_)) {
                    return Err(err);
                }
            }
            Err(e) if matches!(e, CoreError::AuthExpired(_) | CoreError::CaptchaRequired(_)) => return Err(e),
            Err(_) => {}
        }
        let course_sign = class_info
            .get("course_sign")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| course.extra.get("course_sign").cloned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                CoreError::ApiChanged(format!(
                    "雨课堂课程 {classroom_id} 没有 course_sign（可能需要在学校子域打开课程或 Cookie 不完整）"
                ))
            })?;
        let uv_id = class_info
            .get("uv_id")
            .and_then(value_to_string)
            .or_else(|| course.extra.get("uv_id").cloned())
            .or_else(|| ykt_uv_id(&http, account))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                CoreError::AuthExpired("缺少 uv_id：请从雨课堂请求 Cookie 中完整复制 uv_id/university_id".into())
            })?;
        let course_name = class_info
            .get("course_name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| course.name.clone());
        let class_name = class_info.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let teacher = class_info
            .get("teacher_name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty());
        sleep_gap(settings);

        // 章节树
        let chapter_url = format!(
            "{base}/mooc-api/v1/lms/learn/course/chapter?cid={}&term=latest&uv_id={}&sign={}&classroom_id={}",
            url_encode(&classroom_id),
            url_encode(&uv_id),
            url_encode(&course_sign),
            url_encode(&classroom_id)
        );
        let chapter_v = ykt_get_json(&http, &chapter_url, &ykt_headers(&http, Some(&classroom_id)))?;
        if chapter_v.get("success").and_then(Value::as_bool) != Some(true) {
            return Err(classify_ykt(&chapter_v, "获取雨课堂章节目录"));
        }
        let chapter_arr = chapter_v
            .pointer("/data/course_chapter")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut chapters: Vec<Chapter> = Vec::new();
        for ch in &chapter_arr {
            let ch_id = ch.get("id").and_then(value_to_string).unwrap_or_default();
            let ch_name = ch.get("name").and_then(Value::as_str).unwrap_or("章节").to_string();
            let mut leaves: Vec<Value> = Vec::new();
            if let Some(sections) = ch.get("section_leaf_list").and_then(Value::as_array) {
                for sec in sections {
                    if let Some(inner) = sec.get("leaf_list").and_then(Value::as_array) {
                        leaves.extend(inner.iter().cloned());
                    } else if sec.get("id").is_some() {
                        leaves.push(sec.clone());
                    }
                }
            }
            let mut tasks = Vec::new();
            let mut ch_extra = BTreeMap::new();
            ch_extra.insert("section".into(), "1".into());
            for leaf in leaves {
                let leaf_type = leaf.get("leaf_type").and_then(as_i64).unwrap_or(-1);
                if leaf_type != 0 {
                    continue;
                }
                let leaf_id = leaf.get("id").and_then(value_to_string).unwrap_or_default();
                if leaf_id.is_empty() {
                    continue;
                }
                let leaf_name = leaf
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("未命名视频")
                    .trim()
                    .to_string();
                sleep_gap(settings);
                let info_url = format!("{base}/mooc-api/v1/lms/learn/leaf_info/{classroom_id}/{leaf_id}/");
                let info_v = ykt_get_json(&http, &info_url, &ykt_headers(&http, Some(&classroom_id)))?;
                if info_v.get("success").and_then(Value::as_bool) != Some(true) {
                    return Err(classify_ykt(&info_v, "读取雨课堂视频信息"));
                }
                let info = info_v.get("data").cloned().unwrap_or(Value::Null);
                let user_id = info.get("user_id").and_then(value_to_string).unwrap_or_default();
                let course_id = info.get("course_id").and_then(value_to_string).unwrap_or_default();
                let cid_actual = info
                    .get("classroom_id")
                    .and_then(value_to_string)
                    .unwrap_or_else(|| classroom_id.clone());
                let sku_id = info.get("sku_id").and_then(value_to_string).unwrap_or_default();
                let media = info.pointer("/content_info/media").cloned().unwrap_or(Value::Null);
                let ccid = media.get("ccid").and_then(value_to_string).unwrap_or_default();
                let mut duration = media.get("duration").and_then(as_f64).unwrap_or(0.0);
                let mut media_url = media.get("playurl").and_then(Value::as_str).unwrap_or("").to_string();
                let mut duration_source = if duration > 0.0 { "api" } else { "" };
                sleep_gap(settings);
                // 一些课程在首次访问前没有进度记录，不视为错误。
                let progress_lookup = ykt_get_progress(
                    &http,
                    &base,
                    &user_id,
                    &course_id,
                    &cid_actual,
                    &leaf_id,
                    &uv_id,
                )?;
                let progress = match progress_lookup {
                    ProgressLookup::Entry(v) => v,
                    ProgressLookup::Empty | ProgressLookup::Unavailable(_) => Value::Null,
                };
                let completed = progress.get("completed").map(json_truthy).unwrap_or(false);
                let progress_len = progress.get("video_length").and_then(as_f64).unwrap_or(0.0);
                if progress_len > 0.0 {
                    duration = progress_len;
                    duration_source = "progress";
                }
                // 学校部署常不给 duration（leaf_info 无、进度接口 SYSTEM USER NOT FOUND）：
                // 退而求其次——取 playurl / 已有 media_url，Range 读 mp4 前 1MiB 解析 moov/mvhd；
                // 再退按 media.size 粗估；都拿不到时给保守兜底（与 watch 阶段一致）。
                if duration <= 0.0 {
                    let probe_url = if !media_url.is_empty() {
                        Some(media_url.clone())
                    } else if !ccid.is_empty() {
                        ykt_playurl(&http, &base, &classroom_id, &ccid, account).ok()
                    } else {
                        None
                    };
                    if let Some(u) = probe_url {
                        if let Some(d) = ykt_mp4_duration(&http, &u, &ykt_headers(&http, Some(&classroom_id))) {
                            duration = d;
                            duration_source = "mvhd";
                            if media_url.is_empty() {
                                media_url = u;
                            }
                        }
                    }
                }
                if duration <= 0.0 {
                    if let Some(sz) = media.get("size").and_then(as_f64).filter(|s| *s > 0.0) {
                        duration = (sz / 100_000.0).clamp(60.0, 7200.0);
                        duration_source = "size_estimate";
                    }
                }
                if duration <= 0.0 {
                    duration = YKT_FALLBACK_DURATION;
                    duration_source = "fallback";
                }
                let duration_estimated = matches!(duration_source, "size_estimate" | "fallback");
                let duration_secs = duration.max(0.0).round() as u64;
                let cdn_domain = url::Url::parse(&media_url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_string))
                    .unwrap_or_default();
                let mut context = BTreeMap::new();
                context.insert("user_id".into(), user_id);
                context.insert("course_id".into(), course_id);
                context.insert("classroom_id".into(), cid_actual);
                context.insert("sku_id".into(), sku_id);
                context.insert("video_id".into(), leaf_id.clone());
                context.insert("ccid".into(), ccid);
                context.insert("duration_secs".into(), duration_secs.to_string());
                context.insert("duration".into(), format!("{duration:.3}"));
                context.insert("duration_source".into(), duration_source.into());
                if duration_estimated {
                    context.insert("duration_estimated".into(), "1".into());
                }
                context.insert("cdn_domain".into(), cdn_domain);
                context.insert("uv_id".into(), uv_id.clone());
                context.insert("media_url".into(), media_url);
                let video = VideoTask {
                    id: format!("ykt-video-{leaf_id}"),
                    title: leaf_name.clone(),
                    duration_secs,
                    completed,
                    context,
                };
                let mut extra = BTreeMap::new();
                extra.insert("duration_secs".into(), duration_secs.to_string());
                tasks.push(Task {
                    id: video.id.clone(),
                    title: leaf_name,
                    kind: TaskKind::Video,
                    completed,
                    detail: if duration_estimated {
                        format!("雨课堂视频 · 约 {}（估算时长）", fmt_duration(duration_secs))
                    } else {
                        format!("雨课堂视频 · {}", fmt_duration(duration_secs))
                    },
                    video: Some(video),
                    extra,
                });
            }
            chapters.push(Chapter {
                id: ch_id,
                title: ch_name,
                tasks,
                pending_count: None,
                extra: ch_extra,
            });
        }

        let total_videos: usize = chapters.iter().map(|c| c.tasks.len()).sum();
        let done_videos: usize = chapters
            .iter()
            .flat_map(|c| c.tasks.iter())
            .filter(|t| t.completed)
            .count();
        let mut result = course.clone();
        result.name = course_name;
        result.teacher = teacher;
        result.chapters = chapters;
        result.progress = if total_videos > 0 {
            Some(done_videos as f32 / total_videos as f32)
        } else {
            None
        };
        result.detail = format!(
            "雨课堂{} · {} 个视频",
            if class_name.is_empty() { String::new() } else { format!(" · {class_name}") },
            total_videos
        );
        result.extra.insert("classroom_id".into(), classroom_id);
        result.extra.insert("course_sign".into(), course_sign);
        result.extra.insert("uv_id".into(), uv_id);
        Ok(result)
    }

    fn watch_video(&self, http: &HttpClient, ctx: &mut WatchCtx<'_>) -> Result<WatchOutcome> {
        let settings = ctx.settings;
        require_ykt_cookie(&http)?;
        let base = ykt_base(ctx.account);
        let video = ctx.video;
        let field = |key: &str| -> Result<String> {
            video
                .ctx(key)
                .map(str::to_string)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| CoreError::ApiChanged(format!("雨课堂视频任务缺少上下文字段 `{key}`，请重新刷新课程")))
        };
        let user_id = field("user_id")?;
        let course_id = field("course_id")?;
        let classroom_id = field("classroom_id")?;
        let sku_id = video.ctx("sku_id").unwrap_or("").to_string();
        let video_id = field("video_id")?;
        let uv_id = video.ctx("uv_id").unwrap_or("").to_string();
        let ccid = video.ctx("ccid").unwrap_or("").to_string();
        let ctx_duration = video
            .ctx("duration")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(video.duration_secs as f64);
        let cdn_domain = {
            let d = video.ctx("cdn_domain").unwrap_or("");
            if d.is_empty() { "ali-cdn.xuetangx.com".to_string() } else { d.to_string() }
        };
        let estimated_duration = video.ctx("duration_estimated").map(|v| v == "1").unwrap_or(false);

        // 1) 读服务端进度，决定续播起点与是否已完成。
        let progress_lookup = ykt_get_progress(&http, &base, &user_id, &course_id, &classroom_id, &video_id, &uv_id)?;
        let mut progress_unavailable: Option<String> = None;
        let progress_entry = match progress_lookup {
            ProgressLookup::Entry(v) => Some(v),
            ProgressLookup::Empty => None,
            ProgressLookup::Unavailable(reason) => {
                progress_unavailable = Some(reason);
                None
            }
        };
        let mut duration = ctx_duration;
        let mut start = 0.0f64;
        if let Some(entry) = progress_entry.as_ref().filter(|v| !v.is_null()) {
            let completed = entry.get("completed").map(json_truthy).unwrap_or(false);
            let rate = entry.get("rate").and_then(as_f64).unwrap_or(0.0);
            let vlen = entry.get("video_length").and_then(as_f64).unwrap_or(0.0);
            if vlen > 0.0 {
                duration = vlen;
            }
            if completed || rate > 0.95 {
                return Ok(WatchOutcome {
                    completed: true,
                    paused: false,
                    played_secs: duration.round() as u64,
                    message: "平台记录已完成".into(),
                });
            }
            start = entry
                .get("last_point")
                .and_then(as_f64)
                .or_else(|| entry.get("watch_length").and_then(as_f64))
                .unwrap_or(0.0);
        } else if progress_unavailable.is_some() {
            // 进度接口不可用（如 ecut 学校域返回 SYSTEM USER NOT FOUND）：用本地已保存进度续播。
            start = ctx.start_secs as f64;
        }
        if duration <= 0.0 {
            let saved_media_url = video.ctx("media_url").unwrap_or("").to_string();
            let probe_url = if !saved_media_url.is_empty() {
                Some(saved_media_url)
            } else if !ccid.is_empty() {
                ykt_playurl(&http, &base, &classroom_id, &ccid, ctx.account).ok()
            } else {
                None
            };
            if let Some(u) = probe_url {
                if let Some(d) = ykt_mp4_duration(&http, &u, &ykt_headers(&http, Some(&classroom_id))) {
                    duration = d;
                }
            }
        }
        if duration <= 0.0 {
            // 时长实在拿不到也照播：心跳仍上报，完成与否交平台判定，不再硬错中断整门课。
            duration = YKT_FALLBACK_DURATION;
        }
        if start >= duration {
            start = 0.0;
        }
        // 本地记录的进度可比服务端稍靠前（上一轮心跳可能丢失）；取较小值更稳妥。
        if ctx.start_secs > 0 && (ctx.start_secs as f64) < start {
            start = ctx.start_secs as f64;
        }
        let budget_end = match ctx.max_additional_secs {
            Some(b) => (start + b as f64).min(duration),
            None => duration,
        };
        let pause_for_budget = budget_end + 0.001 < duration;
        if budget_end <= start + 0.001 {
            return Ok(WatchOutcome {
                completed: false,
                paused: true,
                played_secs: start.floor() as u64,
                message: "达到每日学习上限，进度已保存".into(),
            });
        }

        // 2) 心跳节奏：默认 5 秒一拍，每批最多 6 拍；测试/排障可用 settings.heartbeat_interval_secs 覆盖。
        let override_interval = settings.heartbeat_interval_secs.is_some();
        let interval = settings.heartbeat_interval_secs.unwrap_or(5).clamp(1, 60) as f64;
        let batch_size: usize = if override_interval { 2 } else { 6 };
        let rate = settings.speed.clamp(1.0, 2.0) as f64;
        let interval_ms = (interval * 1000.0) as i64;
        let page_id = format!("{video_id}_{}", random_suffix());
        let cancel = ctx.cancel;
        let on_progress = &mut *ctx.on_progress;
        let mut seq: u64 = 0;
        let mut progress = start;
        let mut prev_last_ts: i64 = 0;
        let mut first_batch = true;
        let mut ratechange_sent = false;

        on_progress(WatchProgress {
            played_secs: progress.floor() as u64,
            duration_secs: duration.round() as u64,
            message: format!("从 {:.0}s 继续（雨课堂）", progress),
        });

        while progress < budget_end - 0.001 {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let extra_event = usize::from(!ratechange_sent && (rate - 1.0).abs() > 0.001);
            let remain_beats = ((budget_end - progress) / (interval * rate)).ceil().max(1.0) as usize;
            let m = remain_beats.min(batch_size);
            let total_events = m + extra_event;
            let first_ts = if first_batch {
                now_ms() - ((total_events.saturating_sub(1)) as i64) * interval_ms
            } else {
                prev_last_ts + interval_ms
            };
            let mut batch: Vec<Value> = Vec::with_capacity(total_events);
            if extra_event == 1 {
                seq += 1;
                batch.push(build_heartbeat_event(
                    "ratechange",
                    0.0,
                    first_ts,
                    seq,
                    interval,
                    rate,
                    &page_id,
                    &cdn_domain,
                    &user_id,
                    &course_id,
                    &classroom_id,
                    &sku_id,
                    &video_id,
                    &ccid,
                    duration,
                ));
                ratechange_sent = true;
            }
            for k in 0..m {
                progress = (progress + interval * rate).min(budget_end);
                seq += 1;
                let ts = first_ts + ((extra_event + k) as i64) * interval_ms;
                batch.push(build_heartbeat_event(
                    "heartbeat",
                    progress,
                    ts,
                    seq,
                    interval,
                    rate,
                    &page_id,
                    &cdn_domain,
                    &user_id,
                    &course_id,
                    &classroom_id,
                    &sku_id,
                    &video_id,
                    &ccid,
                    duration,
                ));
            }
            let last_ts = first_ts + ((total_events.saturating_sub(1)) as i64) * interval_ms;
            prev_last_ts = last_ts;
            if !first_batch {
                let wait_ms = last_ts - now_ms();
                if wait_ms > 0 {
                    if !cancel.sleep(Duration::from_millis(wait_ms as u64)) {
                        return Err(CoreError::Cancelled);
                    }
                }
            } else {
                first_batch = false;
            }
            // 发送并处理限流提示（Expected available in N second）
            let mut attempt = 0;
            loop {
                match ykt_send_heartbeats(&http, &base, &classroom_id, &batch) {
                    Ok(()) => break,
                    Err(CoreError::RateLimited(msg)) if attempt < 3 => {
                        attempt += 1;
                        let wait_secs = parse_wait_seconds(&msg).unwrap_or(15.0).clamp(1.0, 120.0);
                        on_progress(WatchProgress {
                            played_secs: progress.floor() as u64,
                            duration_secs: duration.round() as u64,
                            message: format!("雨课堂限流，等待 {:.0} 秒后重发本批心跳", wait_secs),
                        });
                        if !cancel.sleep(Duration::from_secs_f64(wait_secs + 0.5)) {
                            return Err(CoreError::Cancelled);
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
            on_progress(WatchProgress {
                played_secs: progress.floor() as u64,
                duration_secs: duration.round() as u64,
                message: format!("雨课堂观看中 {:.0}s / {:.0}s", progress, duration),
            });
        }

        if pause_for_budget {
            return Ok(WatchOutcome {
                completed: false,
                paused: true,
                played_secs: progress.floor() as u64,
                message: "达到每日学习上限，进度已保存".into(),
            });
        }

        // 3) 平台进度确认：completed==1 或 rate>0.95 才算完成。
        //    学校部署若没有可用进度接口，不硬错也不假装完成：返回 paused + 明确说明，交用户网页核对。
        let mut last_rate = 0.0f64;
        let mut last_completed = false;
        let mut last_len = duration;
        let polls = 4;
        for i in 0..polls {
            if !cancel.sleep(Duration::from_millis(if override_interval { 300 } else { 1200 })) {
                return Err(CoreError::Cancelled);
            }
            match ykt_get_progress(&http, &base, &user_id, &course_id, &classroom_id, &video_id, &uv_id)? {
                ProgressLookup::Entry(entry) => {
                    last_rate = entry.get("rate").and_then(as_f64).unwrap_or(0.0);
                    last_completed = entry.get("completed").map(json_truthy).unwrap_or(false);
                    if let Some(l) = entry.get("video_length").and_then(as_f64) {
                        if l > 0.0 {
                            last_len = l;
                        }
                    }
                    if last_completed || last_rate > 0.95 {
                        on_progress(WatchProgress {
                            played_secs: last_len.round() as u64,
                            duration_secs: last_len.round() as u64,
                            message: "平台已确认完成".into(),
                        });
                        return Ok(WatchOutcome {
                            completed: true,
                            paused: false,
                            played_secs: last_len.round() as u64,
                            message: format!("平台已确认完成（completed={}, rate={last_rate:.2}）", if last_completed { 1 } else { 0 }),
                        });
                    }
                    if i + 1 == polls {
                        break;
                    }
                }
                ProgressLookup::Unavailable(reason) => {
                    progress_unavailable = Some(reason);
                    break;
                }
                ProgressLookup::Empty => {
                    if i + 1 == polls {
                        break;
                    }
                }
            }
        }
        if let Some(reason) = progress_unavailable {
            on_progress(WatchProgress {
                played_secs: progress.floor() as u64,
                duration_secs: duration.round() as u64,
                message: "心跳已全部发送；该部署进度查询接口不可用，无法自动确认完成".into(),
            });
            return Ok(WatchOutcome {
                completed: false,
                paused: true,
                played_secs: progress.floor() as u64,
                message: format!(
                    "心跳已全部发送（{:.0}s{}），但该学校部署的进度查询接口不可用（{}），无法自动确认完成；请在雨课堂网页端核对是否已完成",
                    progress,
                    if estimated_duration { "，时长为估算值" } else { "" },
                    reason
                ),
            });
        }
        Ok(WatchOutcome {
            completed: false,
            paused: false,
            played_secs: progress.floor() as u64,
            message: format!(
                "心跳已发送完，但平台尚未标记完成（completed={last_completed}, rate={last_rate:.2}）；可稍后重试继续补进度"
            ),
        })
    }
}

// ---------------------------------------------------------------------------
// HTTP / JSON 辅助
// ---------------------------------------------------------------------------

fn ykt_domain(account: &AccountConfig) -> String {
    let mut d = account.school_domain.trim().to_string();
    if d.is_empty() {
        return DEFAULT_DOMAIN.to_string();
    }
    if let Some(rest) = d.strip_prefix("https://") {
        d = rest.to_string();
    } else if let Some(rest) = d.strip_prefix("http://") {
        d = rest.to_string();
    }
    d.trim_end_matches('/').split('/').next().unwrap_or(DEFAULT_DOMAIN).to_string()
}

fn ykt_base(account: &AccountConfig) -> String {
    format!("https://{}", ykt_domain(account))
}

fn require_ykt_cookie(http: &HttpClient) -> Result<()> {
    if http.cookie("sessionid").map(|v| !v.is_empty()).unwrap_or(false) {
        Ok(())
    } else {
        Err(CoreError::AuthExpired(
            "雨课堂 Cookie 缺少 sessionid；请登录雨课堂后从网络请求里复制完整 Cookie（需包含 sessionid、csrftoken、uv_id 等）".into(),
        ))
    }
}

fn ykt_uv_id(http: &HttpClient, account: &AccountConfig) -> Option<String> {
    http.cookie("uv_id")
        .or_else(|| http.cookie("university_id"))
        .or_else(|| http.cookie("university-id"))
        .or_else(|| http.cookie("uv-id"))
        .or_else(|| account.unknown.get("uv_id").and_then(Value::as_str).map(str::to_string))
}

fn ykt_headers(http: &HttpClient, classroom_id: Option<&str>) -> Vec<(String, String)> {
    let mut h = vec![
        ("Accept".into(), "application/json, text/plain, */*".into()),
        ("Xt-Agent".into(), "web".into()),
        ("X-Client".into(), "web".into()),
        ("xtbz".into(), "ykt".into()),
        ("Referer".into(), "https://www.yuketang.cn/".into()),
    ];
    if let Some(v) = http.cookie("university_id").or_else(|| http.cookie("university-id")) {
        h.push(("university-id".into(), v));
    }
    if let Some(v) = http.cookie("uv_id").or_else(|| http.cookie("uv-id")) {
        h.push(("uv-id".into(), v));
    }
    if let Some(v) = http.cookie("csrftoken") {
        h.push(("X-CSRFToken".into(), v));
    }
    if let Some(cid) = classroom_id {
        h.push(("classroom-id".into(), cid.to_string()));
    }
    h
}

fn header_refs(h: &[(String, String)]) -> Vec<(&str, &str)> {
    h.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

fn ykt_get_json(http: &HttpClient, url: &str, headers: &[(String, String)]) -> Result<Value> {
    let refs = header_refs(headers);
    let resp = http.get_retry(url, &refs, 3)?;
    handle_ykt_response(resp, "雨课堂接口")
}

fn handle_ykt_response(resp: HttpResponse, what: &str) -> Result<Value> {
    if resp.status == 401 || resp.status == 403 {
        return Err(CoreError::AuthExpired(format!("{what}：HTTP {}", resp.status)));
    }
    if resp.status == 429 {
        return Err(CoreError::RateLimited(extract_rate_msg(&resp.text).unwrap_or_else(|| "15".into())));
    }
    if looks_like_ykt_login(&resp.text) {
        return Err(CoreError::AuthExpired(format!("{what}：Cookie 已过期或缺少 sessionid")));
    }
    if !resp.ok() {
        return Err(CoreError::Api(format!("{what}：HTTP {} {}", resp.status, resp.snippet())));
    }
    match resp.json() {
        Ok(v) => Ok(v),
        Err(_) => {
            if let Some(secs) = extract_rate_msg(&resp.text) {
                return Err(CoreError::RateLimited(secs));
            }
            Err(CoreError::ApiChanged(format!("{what} 返回了非 JSON 内容：{}", resp.snippet())))
        }
    }
}

fn looks_like_ykt_login(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("cookie has no sessionid")
        || lower.contains("sessionid")
        || lower.contains("请登录") && lower.contains("登录")
        || lower.contains("id=\"login")
}

fn classify_ykt(v: &Value, what: &str) -> CoreError {
    let msg = v
        .get("errmsg")
        .or_else(|| v.get("msg"))
        .or_else(|| v.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let errcode = v.get("errcode").and_then(as_i64).or_else(|| v.get("code").and_then(as_i64));
    let lower = msg.to_ascii_lowercase();
    if errcode == Some(401002) || errcode == Some(401) || errcode == Some(403) || lower.contains("sessionid") || msg.contains("未登录") || msg.contains("登录过期") || msg.contains("登录失效") {
        return CoreError::AuthExpired(format!("{what}：{}", if msg.is_empty() { "登录状态失效" } else { &msg }));
    }
    if lower.contains("expected available") {
        return CoreError::RateLimited(extract_rate_msg(&msg).unwrap_or_else(|| "15".into()));
    }
    if lower.contains("anomaly") {
        return CoreError::Api(format!("{what}：平台判定心跳异常（{msg}）"));
    }
    CoreError::Api(format!(
        "{what}失败（errcode={}）：{}",
        errcode.map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
        if msg.is_empty() { v.to_string() } else { msg }
    ))
}

fn extract_rate_msg(text: &str) -> Option<String> {
    let re = regex::Regex::new(r"(?i)Expected available in\s*([0-9]+(?:\.[0-9]+)?)\s*second").ok()?;
    re.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
}

fn parse_wait_seconds(msg: &str) -> Option<f64> {
    let re = regex::Regex::new(r"[0-9]+(?:\.[0-9]+)?").ok()?;
    re.find(msg).and_then(|m| m.as_str().parse().ok())
}

fn parse_ykt_new_courses(list: &[Value], uv: &str) -> Vec<Course> {
    list.iter()
        .filter_map(|item| {
            let classroom_id = item.get("classroom_id").and_then(value_to_string)?;
            // 外层 name 常是班级组编号串（"2026秋-2623607,2623606"），真课名在内嵌 course.name。
            let name = item
                .pointer("/course/name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    item.get("name")
                        .or_else(|| item.get("course_name"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("未命名课程")
                .to_string();
            let mut extra = BTreeMap::new();
            extra.insert("classroom_id".into(), classroom_id.clone());
            for key in ["course_sign", "sku_id", "course_id", "uv_id"] {
                if let Some(v) = item.get(key).and_then(value_to_string) {
                    extra.insert(key.into(), v);
                }
            }
            if !uv.is_empty() {
                extra.entry("uv_id".into()).or_insert_with(|| uv.to_string());
            }
            let teacher = item
                .get("teacher_name")
                .or_else(|| item.pointer("/course/teacher_name"))
                .and_then(Value::as_str)
                .map(str::to_string);
            Some(Course {
                id: format!("ykt-{classroom_id}"),
                name,
                teacher,
                chapters: Vec::new(),
                progress: None,
                detail: "雨课堂 · 进入课程后加载章节".into(),
                extra,
            })
        })
        .collect()
}

fn parse_ykt_old_courses(list: &[Value], http: &HttpClient, uv: &str) -> Vec<Course> {
    let _ = http;
    list.iter()
        .filter_map(|item| {
            let classroom_id = item.get("classroom_id").and_then(value_to_string)?;
            let name = item
                .get("course_name")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("未命名课程")
                .to_string();
            let mut extra = BTreeMap::new();
            extra.insert("classroom_id".into(), classroom_id.clone());
            for key in ["course_sign", "sku_id", "course_id", "uv_id"] {
                if let Some(v) = item.get(key).and_then(value_to_string) {
                    extra.insert(key.into(), v);
                }
            }
            if !uv.is_empty() {
                extra.entry("uv_id".into()).or_insert_with(|| uv.to_string());
            }
            let teacher = item.get("teacher_name").and_then(Value::as_str).map(str::to_string);
            Some(Course {
                id: format!("ykt-{classroom_id}"),
                name,
                teacher,
                chapters: Vec::new(),
                progress: None,
                detail: "雨课堂 · 进入课程后加载章节".into(),
                extra,
            })
        })
        .collect()
}

fn ykt_playurl(http: &HttpClient, base: &str, classroom_id: &str, ccid: &str, account: &AccountConfig) -> Result<String> {
    let domain = ykt_domain(account);
    let url = format!(
        "{base}/api/open/audiovideo/playurl?video_id={}&provider=cc&file_type=1&is_single=0&domain={}",
        url_encode(ccid),
        url_encode(&domain)
    );
    let v = ykt_get_json(http, &url, &ykt_headers(http, Some(classroom_id)))?;
    if v.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(classify_ykt(&v, "获取雨课堂视频播放地址"));
    }
    let playurl = v.pointer("/data/playurl").cloned().unwrap_or(Value::Null);
    let sources = playurl.get("sources").and_then(Value::as_object);
    if let Some(sources) = sources {
        for (_k, arr) in sources {
            if let Some(first) = arr.as_array().and_then(|a| a.first()).and_then(Value::as_str) {
                if !first.is_empty() {
                    return Ok(first.to_string());
                }
            }
        }
    }
    Err(CoreError::ApiChanged("雨课堂 playurl 响应结构无法识别".into()))
}

/// 雨课堂进度查询的三种结果：有记录 / 接口正常但无该视频记录 / 该部署不提供进度查询。
#[derive(Debug)]
enum ProgressLookup {
    Entry(Value),
    Empty,
    Unavailable(String),
}

#[allow(clippy::too_many_arguments)]
fn ykt_get_progress(
    http: &HttpClient,
    base: &str,
    user_id: &str,
    course_id: &str,
    classroom_id: &str,
    video_id: &str,
    uv_id: &str,
) -> Result<ProgressLookup> {
    let url = format!(
        "{base}/video-log/get_video_watch_progress/?cid={}&user_id={}&classroom_id={}&video_type=video&vtype=rate&video_id={}&snapshot=1&term=latest&uv_id={}",
        url_encode(course_id),
        url_encode(user_id),
        url_encode(classroom_id),
        url_encode(video_id),
        url_encode(uv_id)
    );
    let v = match ykt_get_json(http, &url, &ykt_headers(http, Some(classroom_id))) {
        Ok(v) => v,
        Err(e @ CoreError::AuthExpired(_)) | Err(e @ CoreError::CaptchaRequired(_)) => return Err(e),
        // 有些学校部署直接 4xx/非 JSON（如 SYSTEM USER NOT FOUND）：视为该部署不提供进度查询，
        // 不把整门课判死；鉴权/网络错误仍向上抛。
        Err(CoreError::Api(m)) | Err(CoreError::ApiChanged(m)) => return Ok(ProgressLookup::Unavailable(m)),
        Err(e) => return Err(e),
    };
    let code = v.get("code").and_then(as_i64);
    let msg = v
        .get("errmsg")
        .or_else(|| v.get("msg"))
        .or_else(|| v.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(code) = code {
        if code != 0 {
            if code == 401 || code == 403 || msg.contains("登录") || msg.to_ascii_lowercase().contains("sessionid") {
                return Err(CoreError::AuthExpired(format!("读取雨课堂视频进度：{msg}")));
            }
            return Ok(ProgressLookup::Unavailable(format!("code={code} {msg}")));
        }
    } else if let Some(err_code) = v.get("error_code").and_then(as_i64) {
        // 例如 ecut：{"msg":"SYSTEM USER NOT FOUND","error_code":40000}
        return Ok(ProgressLookup::Unavailable(format!("error_code={err_code} {msg}")));
    } else if v.get("data").is_none() {
        return Ok(ProgressLookup::Unavailable(format!(
            "响应缺少 data/code{}",
            if msg.is_empty() { String::new() } else { format!("：{msg}") }
        )));
    }
    let entry = v.get("data").and_then(|d| d.get(video_id)).cloned().unwrap_or(Value::Null);
    if entry.is_null() {
        Ok(ProgressLookup::Empty)
    } else {
        Ok(ProgressLookup::Entry(entry))
    }
}

fn ykt_send_heartbeats(http: &HttpClient, base: &str, classroom_id: &str, batch: &[Value]) -> Result<()> {
    let url = format!("{base}/video-log/heartbeat/");
    let headers = ykt_headers(http, Some(classroom_id));
    let refs = header_refs(&headers);
    let body = json!({ "heart_data": batch });
    let resp = http.post_json(&url, &body, &refs)?;
    if resp.status == 401 || resp.status == 403 {
        return Err(CoreError::AuthExpired(format!("雨课堂心跳被拒绝（HTTP {}）", resp.status)));
    }
    let mut parsed: Option<Value> = resp.json().ok();
    if let Some(text) = extract_rate_msg(&resp.text) {
        return Err(CoreError::RateLimited(text));
    }
    if resp.status == 429 {
        let secs = parsed
            .as_ref()
            .and_then(|v| v.get("message").or_else(|| v.get("errmsg")).and_then(Value::as_str))
            .and_then(|m| parse_wait_seconds(m))
            .unwrap_or(15.0);
        return Err(CoreError::RateLimited(format!("{secs}")));
    }
    if !resp.ok() {
        return Err(CoreError::Api(format!("雨课堂心跳失败（HTTP {}）：{}", resp.status, resp.snippet())));
    }
    let Some(v) = parsed.take() else {
        return Err(CoreError::ApiChanged(format!("雨课堂心跳返回非 JSON：{}", resp.snippet())));
    };
    if v.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(classify_ykt(&v, "雨课堂心跳上报"));
    }
    let msg = v
        .get("message")
        .or_else(|| v.get("errmsg"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if msg.to_ascii_lowercase().contains("anomaly") || msg.contains("异常") {
        return Err(CoreError::Api(format!("雨课堂心跳被判定异常：{msg}")));
    }
    if let Some(code) = v.get("errcode").and_then(as_i64) {
        if code != 0 {
            return Err(classify_ykt(&v, "雨课堂心跳上报"));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_heartbeat_event(
    et: &str,
    progress: f64,
    ts_ms: i64,
    seq: u64,
    interval: f64,
    rate: f64,
    page_id: &str,
    cdn_domain: &str,
    user_id: &str,
    course_id: &str,
    classroom_id: &str,
    sku_id: &str,
    video_id: &str,
    ccid: &str,
    duration: f64,
) -> Value {
    let mut m = Map::new();
    m.insert("i".into(), json!(interval.round() as i64));
    m.insert("et".into(), json!(et));
    m.insert("p".into(), json!("web"));
    m.insert("n".into(), json!(cdn_domain));
    m.insert("lob".into(), json!("ykt"));
    m.insert("cp".into(), json!((progress * 10.0).round() / 10.0));
    m.insert("fp".into(), json!(0));
    m.insert("tp".into(), json!(0));
    m.insert("sp".into(), json!(rate));
    m.insert("ts".into(), json!(ts_ms.to_string()));
    m.insert("u".into(), json_num_or_str(user_id));
    m.insert("uip".into(), json!(""));
    m.insert("c".into(), json_num_or_str(course_id));
    m.insert("v".into(), json_num_or_str(video_id));
    m.insert("skuid".into(), json_num_or_str(sku_id));
    m.insert("classroomid".into(), json_num_or_str(classroom_id));
    m.insert("cc".into(), json!(if ccid.is_empty() { video_id } else { ccid }));
    m.insert("d".into(), json!((duration * 10.0).round() / 10.0));
    m.insert("pg".into(), json!(page_id));
    m.insert("sq".into(), json!(seq));
    m.insert("t".into(), json!("video"));
    m.insert("cards_id".into(), json!(0));
    m.insert("slide".into(), json!(0));
    m.insert("v_url".into(), json!(""));
    Value::Object(m)
}

fn json_num_or_str(s: &str) -> Value {
    if let Ok(n) = s.parse::<u64>() {
        json!(n)
    } else if let Ok(n) = s.parse::<i64>() {
        json!(n)
    } else {
        json!(s)
    }
}

fn random_suffix() -> String {
    const CHARS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut rng = rand::thread_rng();
    (0..4)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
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

fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_i64().map(|i| i as f64))
        .or_else(|| v.as_u64().map(|u| u as f64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn read_u32_be(bytes: &[u8], off: usize) -> Option<u64> {
    let b: [u8; 4] = bytes.get(off..off.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(b) as u64)
}

fn read_u64_be(bytes: &[u8], off: usize) -> Option<u64> {
    let b: [u8; 8] = bytes.get(off..off.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_be_bytes(b))
}

/// 读一个 ISO BMFF box 头：返回 (头长度, 整 box 长度, 类型)。
fn mp4_box_at(bytes: &[u8], offset: usize, end: usize) -> Option<(usize, u64, [u8; 4])> {
    if offset.checked_add(8)? > end {
        return None;
    }
    let typ: [u8; 4] = bytes.get(offset + 4..offset + 8)?.try_into().ok()?;
    let size32 = read_u32_be(bytes, offset)?;
    let (header_len, size) = match size32 {
        1 => {
            if offset.checked_add(16)? > end {
                return None;
            }
            (16usize, read_u64_be(bytes, offset + 8)?)
        }
        0 => (8usize, (end - offset) as u64),
        n => (8usize, n),
    };
    if size < header_len as u64 {
        return None;
    }
    Some((header_len, size, typ))
}

fn parse_mvhd(payload: &[u8]) -> Option<f64> {
    let version = *payload.first()?;
    let (timescale, duration) = match version {
        0 => (read_u32_be(payload, 12)?, read_u32_be(payload, 16)? as f64),
        1 => (read_u32_be(payload, 20)?, read_u64_be(payload, 24)? as f64),
        _ => return None,
    };
    if timescale == 0 {
        return None;
    }
    let secs = duration / timescale as f64;
    if secs.is_finite() && secs > 0.0 { Some(secs) } else { None }
}

/// 按 ISO BMFF box 结构解析 `ftyp → moov → mvhd`（支持 version 0/1 与 64 位 box size）。
/// 只解析头部 Range 拿到的前缀；若 `mdat` 在 `moov` 之前（非 faststart）或 box 被截断返回 None，
/// 不会因为 `mvhd` 字样偶然出现在媒体数据里而给出假时长，也不会越界 panic。
fn mp4_duration_from_bytes(bytes: &[u8]) -> Option<f64> {
    let end = bytes.len();
    let mut offset = 0usize;
    while offset.checked_add(8)? <= end {
        let (header_len, size, typ) = mp4_box_at(bytes, offset, end)?;
        let box_end_u64 = (offset as u64).checked_add(size)?;
        if box_end_u64 > end as u64 {
            return None; // 前缀被截断（moov 太大 / mdat 在前）
        }
        let box_end = box_end_u64 as usize;
        if &typ == b"moov" {
            let mut child = offset + header_len;
            while child.checked_add(8)? <= box_end {
                let (child_hdr, child_size, child_typ) = mp4_box_at(bytes, child, box_end)?;
                let child_end_u64 = (child as u64).checked_add(child_size)?;
                if child_end_u64 > box_end as u64 {
                    return None;
                }
                let child_end = child_end_u64 as usize;
                if &child_typ == b"mvhd" {
                    return parse_mvhd(bytes.get(child + child_hdr..child_end)?);
                }
                child = child_end;
            }
            return None;
        }
        offset = box_end;
    }
    None
}

fn looks_like_mp4_url(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .map(|u| u.path().to_ascii_lowercase().ends_with(".mp4"))
        .unwrap_or(false)
}

/// Range 取 mp4 前 1 MiB 解析时长；学校部署 leaf_info/playurl 常不给 duration，靠这里补。
/// 只对路径以 `.mp4` 结尾的地址探测；请求不携带账号 Cookie，且硬上限 1MiB，CDN 忽略 Range 也不会拉整片。
fn ykt_mp4_duration(http: &HttpClient, playurl: &str, hdrs: &[(String, String)]) -> Option<f64> {
    if !looks_like_mp4_url(playurl) {
        return None;
    }
    let mut h: Vec<(&str, &str)> = hdrs
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("range"))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    h.push(("Range", "bytes=0-1048575"));
    let resp = http.get_public_limited(playurl, &h, 1_048_576).ok()?;
    if !resp.ok() {
        return None;
    }
    mp4_duration_from_bytes(&resp.bytes)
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

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn fmt_duration(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_domains() {
        let mut a = AccountConfig::new(Platform::Yuketang, "x", "");
        assert_eq!(ykt_domain(&a), "pro.yuketang.cn");
        a.school_domain = "https://gsscut.yuketang.cn/".into();
        assert_eq!(ykt_domain(&a), "gsscut.yuketang.cn");
        assert_eq!(ykt_base(&a), "https://gsscut.yuketang.cn");
    }

    #[test]
    fn rate_limit_parser() {
        assert_eq!(extract_rate_msg("{\"message\":\"Expected available in 15 second.\"}").as_deref(), Some("15"));
        assert_eq!(parse_wait_seconds("15"), Some(15.0));
    }

    #[test]
    fn heartbeat_event_shape() {
        let ev = build_heartbeat_event("heartbeat", 10.0, 1791625805000, 2, 5.0, 2.0, "3001001_ab12",
            "cdn.example.invalid", "1000001", "5001001", "12345678", "9001", "3001001", "cc_demo_001", 600.0,
        );
        assert_eq!(ev["u"], 1000001);
        assert_eq!(ev["c"], 5001001);
        assert_eq!(ev["v"], 3001001);
        assert_eq!(ev["skuid"], 9001);
        assert_eq!(ev["classroomid"], 12345678);
        assert_eq!(ev["sp"], 2.0);
        assert_eq!(ev["cp"], 10.0);
        assert_eq!(ev["i"], 5);
        assert_eq!(ev["cc"], "cc_demo_001");
        assert_eq!(ev["pg"], "3001001_ab12");
    }

    fn box_bytes(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(8 + payload.len());
        v.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        v.extend_from_slice(typ);
        v.extend_from_slice(payload);
        v
    }

    fn mvhd_v0(timescale: u32, duration: u32) -> Vec<u8> {
        let mut p = vec![0u8; 4 + 4 + 4 + 4 + 4 + 80]; // version/flags + creation + mod + timescale + duration + rest
        p[12..16].copy_from_slice(&timescale.to_be_bytes());
        p[16..20].copy_from_slice(&duration.to_be_bytes());
        box_bytes(b"mvhd", &p)
    }

    fn mvhd_v1(timescale: u32, duration: u64) -> Vec<u8> {
        let mut p = vec![0u8; 4 + 8 + 8 + 4 + 8 + 80];
        p[0] = 1;
        p[20..24].copy_from_slice(&timescale.to_be_bytes());
        p[24..32].copy_from_slice(&duration.to_be_bytes());
        box_bytes(b"mvhd", &p)
    }

    #[test]
    fn mp4_mvhd_parser_v0_v1_and_faststart() {
        let ftyp = box_bytes(b"ftyp", b"isom\0\0\0\0isom");
        let mut file = ftyp.clone();
        file.extend(box_bytes(b"moov", &mvhd_v0(1000, 891_000)));
        file.extend(box_bytes(b"mdat", &[0u8; 32]));
        assert_eq!(mp4_duration_from_bytes(&file), Some(891.0));

        let mut file_v1 = ftyp;
        file_v1.extend(box_bytes(b"moov", &mvhd_v1(90_000, 80_100_000)));
        assert_eq!(mp4_duration_from_bytes(&file_v1), Some(890.0));
    }

    #[test]
    fn mp4_parser_rejects_non_faststart_bogus_and_truncated() {
        // mdat 在 moov 之前、但整个文件仍在探测窗口内：按 box 遍历仍能找到 moov；
        // 若探测前缀在 moov 之前被截断（真正的大文件非 faststart 情况），返回 None。
        let mut moov_at_end = box_bytes(b"ftyp", b"isom\0\0\0\0isom");
        moov_at_end.extend(box_bytes(b"mdat", &[0u8; 64]));
        moov_at_end.extend(box_bytes(b"moov", &mvhd_v0(1000, 600_000)));
        assert_eq!(mp4_duration_from_bytes(&moov_at_end), Some(600.0));
        let prefix_before_moov = &moov_at_end[..moov_at_end.len() - 110];
        assert_eq!(mp4_duration_from_bytes(prefix_before_moov), None);
        // mdat 里偶然出现 "mvhd" 字样不能误判
        let mut bogus = box_bytes(b"ftyp", b"isom\0\0\0\0isom");
        bogus.extend(box_bytes(b"mdat", b"junk mvhd junk"));
        assert_eq!(mp4_duration_from_bytes(&bogus), None);
        // 截断：不能 panic，返回 None
        let mut full = box_bytes(b"ftyp", b"isom\0\0\0\0isom");
        full.extend(box_bytes(b"moov", &mvhd_v0(1000, 600_000)));
        for cut in 0..full.len() {
            assert_eq!(mp4_duration_from_bytes(&full[..cut]), None, "cut={cut}");
        }
        // timescale = 0 无效
        let bad = box_bytes(b"moov", &mvhd_v0(0, 1000));
        assert_eq!(mp4_duration_from_bytes(&bad), None);
    }

    #[test]
    fn only_mp4_urls_are_probed() {
        assert!(looks_like_mp4_url("https://cdn.example.com/a/b.mp4?sign=abc"));
        assert!(looks_like_mp4_url("https://cdn.example.com/a/b.MP4"));
        assert!(!looks_like_mp4_url("https://cdn.example.com/a/b.m3u8?sign=.mp4"));
        assert!(!looks_like_mp4_url("not a url"));
    }
}
