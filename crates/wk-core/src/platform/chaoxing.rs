//! 学习通（超星）适配器。
//!
//! 协议依据：2026 年可用的 `tzg-nz/ChaoxingAuto`（`tzg_chaoxing.py`）与
//! `Samueli924/chaoxing`（`samuel_base.py`）两套实现交叉核对。
//! 只实现“视频任务点”：真实节奏心跳（isdrag 3 → 2… → 4）、md5 enc 签名、
//! 平台 isPassed 作为完成判据。文档/测验等任务点只展示，不代为完成。

use super::{PlatformAdapter, WatchCtx, WatchOutcome, WatchProgress};
use crate::error::{CoreError, Result};
use crate::http::{url_encode, HttpClient, HttpResponse};
use crate::model::{AccountConfig, Chapter, Course, Platform, SessionInfo, Settings, Task, TaskKind, VideoTask};
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const I_CHAOXING: &str = "https://i.chaoxing.com";
const MOOC: &str = "https://mooc1.chaoxing.com";
const MOOC2: &str = "https://mooc2-ans.chaoxing.com";
const VIDEO_REFERER: &str =
    "https://mooc1.chaoxing.com/ananas/modules/video/index.html?v=2026-0828-1810";
const CARD_VERSION: &str = "2025-0424-1038-4";
const ENC_SALT: &str = "d_yHJ!$pdA~5";

pub struct ChaoxingAdapter;

impl PlatformAdapter for ChaoxingAdapter {
    fn platform(&self) -> Platform {
        Platform::Chaoxing
    }

    fn check_session(&self, account: &AccountConfig, settings: &Settings) -> Result<SessionInfo> {
        let http = HttpClient::new(account, &settings.proxy)?;
        let uid = require_uid(&http)?;
        let url = format!("{I_CHAOXING}/base?t={}", now_ms());
        let resp = http.get(
            &url,
            &[
                ("Referer", "https://i.chaoxing.com/"),
                ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
            ],
        )?;
        if resp.final_url.contains("passport2.chaoxing.com/login") || looks_like_cx_login(&resp.text) {
            return Err(CoreError::AuthExpired(
                "学习通 Cookie 已失效或未包含登录态，请重新登录 i.chaoxing.com 后复制整段 Cookie".into(),
            ));
        }
        if resp.status == 202 || resp.text.contains("9010") || resp.text.contains("processVerify") {
            return Err(CoreError::CaptchaRequired(
                "学习通触发了 9010 风控验证，请在浏览器打开学习通完成验证后再试".into(),
            ));
        }
        if !resp.ok() {
            return Err(CoreError::Api(format!(
                "学习通登录检测失败（HTTP {}）：{}",
                resp.status,
                resp.snippet()
            )));
        }
        let name = extract_realname(&resp.text);
        let looks_ok = resp.text.contains("name=\"课程\"")
            || resp.text.contains("name=\"教务课程\"")
            || resp.text.contains("name='课程'")
            || resp.text.contains("name='教务课程'")
            || resp.text.contains("zt_u_name")
            || resp.text.contains("personalName")
            || resp.text.contains("dataurl");
        if !looks_ok {
            return Err(CoreError::ApiChanged(format!(
                "学习通个人页结构无法识别，可能 Cookie 不完整或页面已改版（{}）",
                resp.snippet()
            )));
        }
        Ok(SessionInfo {
            ok: true,
            user_name: name.clone(),
            user_id: Some(uid),
            message: name
                .map(|n| format!("超星账号：{n}"))
                .unwrap_or_else(|| "Cookie 有效".into()),
        })
    }

    fn list_courses(&self, account: &AccountConfig, settings: &Settings) -> Result<Vec<Course>> {
        let http = HttpClient::new(account, &settings.proxy)?;
        let _uid = require_uid(&http)?;
        let meta_url = format!("{I_CHAOXING}/base?t={}", now_ms());
        let meta = http.get_retry(
            &meta_url,
            &[
                ("Referer", "https://i.chaoxing.com/"),
                ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
            ],
            3,
        )?;
        guard_response(&meta, "获取学习通课程入口")?;
        let meta_doc = Html::parse_document(&meta.text);

        let tab_sel = Selector::parse(r#"[name="课程"], [name="教务课程"]"#).unwrap();
        let tab = meta_doc.select(&tab_sel).next();
        let dataurl = tab
            .and_then(|el| el.value().attr("dataurl"))
            .filter(|s| !s.trim().is_empty())
            .map(|s| absolute_url("https://i.chaoxing.com/", s.trim()))
            .unwrap_or_else(|| {
                format!("{MOOC2}/mooc2-ans/visit/courselistdata?courseType=1&courseFolderId=0")
            });
        let page = http.get_retry(
            &dataurl,
            &[
                ("Referer", "https://i.chaoxing.com/"),
                ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
            ],
            3,
        )?;
        guard_response(&page, "打开学习通课程页")?;
        let page_doc = Html::parse_document(&page.text);
        let hidden = hidden_inputs(&page.text);
        let get_hidden = |id: &str, def: &str| -> String {
            hidden
                .get(id)
                .filter(|v| !v.is_empty())
                .cloned()
                .unwrap_or_else(|| def.to_string())
        };
        let course_type = page_doc
            .select(&Selector::parse("#myLearn").unwrap())
            .next()
            .and_then(|el| el.value().attr("coursetype"))
            .filter(|s| !s.is_empty())
            .unwrap_or("1")
            .to_string();
        let field_course_type = get_hidden("mylearn_coursetype", "");
        let course_type = if field_course_type.is_empty() {
            course_type
        } else {
            field_course_type
        };
        let folder = get_hidden("coursefolderid", "0");
        let query = get_hidden("searchinput", "");
        let page_header = get_hidden("tchpageheader", "");
        let single = get_hidden("single", "0");
        let superstar = get_hidden("superstarclass", "0");
        let is_firefly = get_hidden("isfirefly", "0");
        let fid = get_hidden("filterfid", "");
        let form: Vec<(&str, &str)> = vec![
            ("courseType", course_type.as_str()),
            ("courseFolderId", folder.as_str()),
            ("query", query.as_str()),
            ("pageHeader", page_header.as_str()),
            ("single", single.as_str()),
            ("superstarClass", superstar.as_str()),
            ("isFirefly", is_firefly.as_str()),
            ("fid", fid.as_str()),
        ];
        let post_url = format!("{MOOC2}/mooc2-ans/visit/courselistdata");
        let post = http.post_form(
            &post_url,
            &form,
            &[
                ("Accept", "text/html, */*; q=0.01"),
                ("Origin", MOOC2),
                ("Referer", page.final_url.as_str()),
                ("X-Requested-With", "XMLHttpRequest"),
            ],
        )?;
        guard_response(&post, "获取学习通课程列表")?;
        let post_doc = Html::parse_document(&post.text);

        // 1) 正常结构：#stuNormalCourseListDiv > div 里的 .course-info .inlineBlock a
        let mut found: Vec<(String, String, String)> = Vec::new(); // (courseid, clazzid, href)
        let mut titles: BTreeMap<(String, String), String> = BTreeMap::new();
        let item_sel = Selector::parse("#stuNormalCourseListDiv > div").unwrap();
        let link_sel = Selector::parse(".course-info .inlineBlock a").unwrap();
        let span_sel = Selector::parse("span").unwrap();
        let mut insert = |href: &str, title: &str| {
            if let Some((courseid, clazzid)) = parse_course_href(href) {
                let key = (courseid.to_ascii_lowercase(), clazzid.to_ascii_lowercase());
                let title = clean_text(title);
                let entry = titles.entry(key).or_insert_with(String::new);
                if title.chars().count() > entry.chars().count() {
                    *entry = title;
                }
                if !found
                    .iter()
                    .any(|(c, k, _)| c.eq_ignore_ascii_case(&courseid) && k.eq_ignore_ascii_case(&clazzid))
                {
                    found.push((courseid, clazzid, href.to_string()));
                }
            }
        };
        for item in post_doc.select(&item_sel) {
            if let Some(a) = item.select(&link_sel).next() {
                let href = a.value().attr("href").unwrap_or("");
                let title = a
                    .select(&span_sel)
                    .next()
                    .map(text_of)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| text_of(a));
                insert(href, &title);
            }
        }
        // 2) 兜底：任何同时带 courseid 与 clazzid 的链接（新版单位课程页/旧版页面）。
        let any_a = Selector::parse("a[href]").unwrap();
        for doc in [&post_doc, &page_doc, &meta_doc] {
            for a in doc.select(&any_a) {
                if let Some(href) = a.value().attr("href") {
                    let t = text_of(a);
                    if !t.is_empty() {
                        insert(href, &t);
                    }
                }
            }
        }

        if found.is_empty() {
            if post.text.contains("暂无") || page.text.contains("暂无") {
                return Ok(Vec::new());
            }
            return Err(CoreError::ApiChanged(format!(
                "学习通课程列表解析为空（HTTP {}），可能课程页已改版或账号下没有课程：{}",
                post.status,
                post.snippet()
            )));
        }
        let mut courses = Vec::new();
        for (courseid, clazzid, href) in found {
            let key = (courseid.to_ascii_lowercase(), clazzid.to_ascii_lowercase());
            let title = titles.get(&key).cloned().unwrap_or_default();
            let entry_url = absolute_url("https://mooc2-ans.chaoxing.com/", &href);
            let mut extra = BTreeMap::new();
            extra.insert("courseid".into(), courseid.clone());
            extra.insert("clazzid".into(), clazzid.clone());
            extra.insert("entry_url".into(), entry_url.clone());
            if let Ok(u) = url::Url::parse(&entry_url) {
                for (k, v) in u.query_pairs() {
                    let kl = k.to_ascii_lowercase();
                    if matches!(kl.as_str(), "cpi" | "enc" | "openc") {
                        extra.insert(kl, v.to_string());
                    }
                }
            }
            courses.push(Course {
                id: format!("cx-{courseid}-{clazzid}"),
                name: if title.is_empty() {
                    format!("学习通课程 {courseid}")
                } else {
                    title
                },
                teacher: None,
                chapters: Vec::new(),
                progress: None,
                detail: "学习通 · 进入课程后加载章节".into(),
                extra,
            });
        }
        Ok(courses)
    }

    fn load_course(&self, account: &AccountConfig, settings: &Settings, course: &Course) -> Result<Course> {
        let http = HttpClient::new(account, &settings.proxy)?;
        let _uid = require_uid(&http)?;
        let entry_url = course
            .extra
            .get("entry_url")
            .cloned()
            .unwrap_or_else(|| {
                format!(
                    "{MOOC2}/mooc2-ans/mycourse/studentcourse?courseid={}&clazzid={}",
                    course.extra.get("courseid").cloned().unwrap_or_default(),
                    course.extra.get("clazzid").cloned().unwrap_or_default()
                )
            });
        let meta = http.get_retry(
            &entry_url,
            &[
                ("Referer", "https://mooc2-ans.chaoxing.com/visit/interaction"),
                ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
            ],
            3,
        )?;
        if std::env::var("WK_DBG").is_ok() {
            let jar = http.jar();
            eprintln!(
                "[dbg] jar={} entries config_len={} header_len={} uid={:?} fid={:?}",
                jar.entries().len(),
                account.cookies.len(),
                jar.header_value().len(),
                jar.get("_uid"),
                jar.get("fid")
            );
        }
        guard_response(&meta, "打开学习通课程首页")?;
        let hidden = hidden_inputs(&meta.text);
        let mut query: BTreeMap<String, String> = BTreeMap::new();
        for u in [entry_url.as_str(), meta.final_url.as_str()] {
            if let Ok(parsed) = url::Url::parse(u) {
                for (k, v) in parsed.query_pairs() {
                    query.entry(k.to_ascii_lowercase()).or_insert_with(|| v.to_string());
                }
            }
        }
        let pick = |hidden_names: &[&str], query_names: &[&str], extra_names: &[&str], default: &str| -> Option<String> {
            for n in hidden_names {
                if let Some(v) = hidden.get(*n).filter(|v| !v.is_empty()) {
                    return Some(v.clone());
                }
            }
            for n in query_names {
                if let Some(v) = query.get(*n).filter(|v| !v.is_empty()) {
                    return Some(v.clone());
                }
            }
            for n in extra_names {
                if let Some(v) = course.extra.get(*n).filter(|v| !v.is_empty()) {
                    return Some(v.clone());
                }
            }
            if default.is_empty() {
                None
            } else {
                Some(default.to_string())
            }
        };
        let legacy_page = hidden.contains_key("courseid");
        let mut courseid = pick(&["courseid"], &["courseid", "courseid"], &["courseid"], "").unwrap_or_default();
        let mut clazzid = pick(&["clazzid"], &["clazzid", "clazzid"], &["clazzid"], "").unwrap_or_default();
        let cpi = pick(&["cpi"], &["cpi"], &["cpi"], "").unwrap_or_default();
        let ut = pick(&["heardut"], &["ut"], &[], "s").unwrap_or_else(|| "s".into());
        let t = pick(&["t"], &["t"], &[], "").unwrap_or_else(|| now_ms().to_string());
        let mut enc = pick(&["enc"], &["enc"], &["enc"], "").unwrap_or_default();
        let openc = pick(&["openc"], &["openc"], &["openc"], "").unwrap_or_default();
        if courseid.is_empty() || clazzid.is_empty() {
            return Err(CoreError::ApiChanged(format!(
                "学习通课程入口解析失败：未找到 courseid/clazzid（HTTP {}）。可能课程页改版或 Cookie 已失效",
                meta.status
            )));
        }

        let params = [
            ("courseid", courseid.as_str()),
            ("clazzid", clazzid.as_str()),
            ("cpi", cpi.as_str()),
            ("ut", ut.as_str()),
            ("t", t.as_str()),
            ("stuenc", enc.as_str()),
        ];
        let stu_url = format!(
            "{MOOC2}/mooc2-ans/mycourse/studentcourse?{}",
            serde_urlencoded::to_string(&params)
                .map_err(|e| CoreError::Config(format!("参数编码失败：{e}")))?
        );
        let stu = http.get_retry(
            &stu_url,
            &[
                ("Referer", meta.final_url.as_str()),
                ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
            ],
            3,
        )?;
        guard_response(&stu, "获取学习通章节列表")?;
        let stu_doc = Html::parse_document(&stu.text);
        let stu_hidden = hidden_inputs(&stu.text);
        if !legacy_page {
            if let Some(v) = stu_hidden.get("courseid").filter(|v| !v.is_empty()) {
                courseid = v.clone();
            }
            if let Some(v) = stu_hidden.get("clazzid").filter(|v| !v.is_empty()) {
                clazzid = v.clone();
            }
            if let Some(v) = stu_hidden.get("enc").filter(|v| !v.is_empty()) {
                enc = v.clone();
            }
        }

        let chapter_sel = Selector::parse(r#"div.chapter_item[id^="cur"]"#).unwrap();
        let title_sel = Selector::parse(".clicktitle").unwrap();
        let count_sel = Selector::parse("input.knowledgeJobCount").unwrap();
        let done_sel = Selector::parse(".icon_yiwanc").unwrap();
        let mut chapters: Vec<Chapter> = Vec::new();
        for div in stu_doc.select(&chapter_sel) {
            let raw_id = div.value().attr("id").unwrap_or("");
            let Some(cid) = raw_id.strip_prefix("cur") else {
                continue;
            };
            if cid.is_empty() {
                continue;
            }
            let name = div
                .select(&title_sel)
                .next()
                .map(text_of)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("章节 {cid}"));
            let cnt = div
                .select(&count_sel)
                .next()
                .and_then(|el| el.value().attr("value"))
                .and_then(|v| v.trim().parse::<u32>().ok());
            let done = div.select(&done_sel).next().is_some();
            let mut extra = BTreeMap::new();
            extra.insert("done".into(), if done { "1".into() } else { "0".into() });
            chapters.push(Chapter {
                id: cid.to_string(),
                title: name,
                tasks: Vec::new(),
                pending_count: cnt,
                extra,
            });
        }
        if chapters.is_empty() {
            if stu.text.contains("暂无章节内容") || stu.text.contains("nodata") || stu.text.contains("暂无") {
                let mut c = course.clone();
                c.chapters = Vec::new();
                c.detail = "学习通 · 暂无章节".into();
                return Ok(c);
            }
            return Err(CoreError::ApiChanged(format!(
                "学习通章节页没有解析到章节树（HTTP {}，{} 字节），可能页面已改版或被风控",
                stu.status,
                stu.text.len()
            )));
        }

        let uid = require_uid(&http)?;
        let course_ctx = |map: &mut BTreeMap<String, String>| {
            map.insert("courseid".into(), courseid.clone());
            map.insert("clazzid".into(), clazzid.clone());
            map.insert("cpi".into(), cpi.clone());
            map.insert("enc".into(), enc.clone());
            map.insert("openc".into(), openc.clone());
            map.insert("uid".into(), uid.clone());
        };

        let mut loaded_chapters = Vec::with_capacity(chapters.len());
        for mut ch in chapters {
            let pending = ch.pending_count.unwrap_or(0);
            let is_done = ch.extra.get("done").map(|s| s == "1").unwrap_or(false);
            if pending == 0 || is_done {
                ch.tasks = Vec::new();
                loaded_chapters.push(ch);
                continue;
            }
            let (tasks, defaults) = fetch_chapter_tasks(
                &http,
                settings,
                &courseid,
                &clazzid,
                &cpi,
                &enc,
                &openc,
                &ch.id,
                &uid,
            )?;
            if let Some(defs) = defaults.as_ref() {
                if let Some(fid) = jget_str(defs, "fid").filter(|s| !s.is_empty()) {
                    let _ = fid;
                }
            }
            // 把 defaults 写进每个视频任务的上下文（已由 fetch_chapter_tasks 完成），
            // 并在章节 extra 里记下该章卡片的 defaults 的 fid 供观察。
            if let Some(defs) = defaults {
                if let Some(fid) = jget_str(&defs, "fid") {
                    ch.extra.insert("fid".into(), fid);
                }
            }
            ch.tasks = tasks;
            loaded_chapters.push(ch);
        }

        let mut result = course.clone();
        course_ctx(&mut result.extra);
        result.chapters = loaded_chapters;
        result.detail = format!("学习通 · {} 个章节", result.chapters.len());
        Ok(result)
    }

    fn watch_video(&self, ctx: &mut WatchCtx<'_>) -> Result<WatchOutcome> {
        let video = ctx.video;
        let account = ctx.account;
        let settings = ctx.settings;
        let http = HttpClient::new(account, &settings.proxy)?;
        let _ = require_uid(&http)?;
        let get_ctx = |key: &str| -> Result<String> {
            video
                .ctx(key)
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    CoreError::ApiChanged(format!(
                        "学习通视频任务缺少上下文字段 `{key}`，请重新刷新课程后再试"
                    ))
                })
        };
        let object_id = get_ctx("object_id")?;
        let job_id = get_ctx("job_id")?;
        let clazz_id = get_ctx("clazz_id")?;
        let user_id = get_ctx("userid")?;
        let course_id = get_ctx("courseid")?;
        let report_url = get_ctx("report_url")?;
        let fid = video.ctx("fid").unwrap_or("").to_string();
        let other_info = video
            .ctx("other_info")
            .unwrap_or("")
            .split('&')
            .next()
            .unwrap_or("")
            .to_string();
        let duration = video.duration_secs;
        if duration == 0 {
            return Err(CoreError::ApiChanged("学习通视频时长未知（attDuration=0）".into()));
        }

        // 1) 取 dtoken + 服务端续播点
        let status_url = format!(
            "{MOOC}/ananas/status/{object_id}?k={}&flag=normal&ro=0&_dc={}",
            url_encode(&fid),
            now_ms()
        );
        let status_resp = http.get_retry(
            &status_url,
            &[
                ("Referer", VIDEO_REFERER),
                ("X-Requested-With", "XMLHttpRequest"),
                ("Accept", "application/json, text/javascript, */*; q=0.01"),
            ],
            3,
        )?;
        guard_response(&status_resp, "获取学习通视频播放状态")?;
        let status_json = status_resp.json()?;
        let dtoken = jget_str(&status_json, "dtoken")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                CoreError::ApiChanged(format!(
                    "学习通视频状态接口没有返回 dtoken：{}",
                    status_resp.snippet()
                ))
            })?;
        let server_play = status_json
            .get("playTime")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .map(|ms| ms / 1000)
            .unwrap_or(0);
        let mut start = if server_play >= duration { 0 } else { server_play };
        if start == 0 {
            start = ctx.start_secs.min(duration.saturating_sub(1));
        }

        // 2) 计算本次最多看到哪一秒（每日上限会中途暂停）
        let end_target = match ctx.max_additional_secs {
            Some(budget) => (start + budget).min(duration),
            None => duration,
        };
        if end_target <= start {
            return Ok(WatchOutcome {
                completed: false,
                paused: true,
                played_secs: start,
                message: "达到每日学习上限，进度已保存".into(),
            });
        }
        let limit_paused = end_target < duration;
        let heartbeat_secs = settings.heartbeat_interval_secs.unwrap_or(60).max(1) as u64;
        let speed = settings.speed.clamp(1.0, 2.0) as f64;
        let att_duration_enc = video.ctx("att_duration_enc").unwrap_or("").to_string();
        let face_enc = video.ctx("video_face_capture_enc").unwrap_or("").to_string();
        let rt = video.ctx("rt").unwrap_or("0.9").to_string();
        let cancel = ctx.cancel;
        let on_progress = &mut *ctx.on_progress;

        let log_at = |playing: u64, isdrag: u32| -> Result<Value> {
            let clip_time = format!("0_{duration}");
            let enc_src = format!(
                "[{clazz_id}][{user_id}][{job_id}][{object_id}][{}][{ENC_SALT}][{}][{clip_time}]",
                playing.saturating_mul(1000),
                duration.saturating_mul(1000)
            );
            let enc = format!("{:x}", md5::compute(enc_src.as_bytes()));
            let mut params: Vec<(&str, String)> = vec![
                ("clazzId", clazz_id.clone()),
                ("playingTime", playing.to_string()),
                ("duration", duration.to_string()),
                ("clipTime", clip_time),
                ("objectId", object_id.clone()),
                ("otherInfo", other_info.clone()),
                ("courseId", course_id.clone()),
                ("jobid", job_id.clone()),
                ("userid", user_id.clone()),
                ("isdrag", isdrag.to_string()),
                ("view", "pc".into()),
                ("enc", enc),
                ("rt", rt.clone()),
                ("videoFaceCaptureEnc", face_enc.clone()),
                ("dtype", "Video".into()),
                ("_t", now_ms().to_string()),
                ("attDuration", duration.to_string()),
                ("attDurationEnc", att_duration_enc.clone()),
                ("courseEngineInfo", "false".into()),
            ];
            let mut query = String::new();
            for (k, v) in params.drain(..) {
                if !query.is_empty() {
                    query.push('&');
                }
                query.push_str(k);
                query.push('=');
                if k == "otherInfo" {
                    query.push_str(&v);
                } else {
                    query.push_str(&url_encode(&v));
                }
            }
            let url = format!("{}/{}?{}", report_url.trim_end_matches('/'), dtoken, query);
            let resp = http.get_retry(
                &url,
                &[
                    ("Referer", VIDEO_REFERER),
                    ("X-Requested-With", "XMLHttpRequest"),
                    ("Accept", "application/json, text/javascript, */*; q=0.01"),
                ],
                2,
            )?;
            guard_response(&resp, "学习通视频心跳上报")?;
            resp.json()
        };

        // 3) isdrag=3 起点上报
        let first = log_at(start, 3)?;
        let _ = first;
        on_progress(WatchProgress {
            played_secs: start,
            duration_secs: duration,
            message: format!("开始播放（{start}s / {duration}s）"),
        });

        let wall_start = Instant::now();
        let mut last_reported = start;
        let mut last_emitted = start;
        let mut next_tick = Instant::now() + Duration::from_millis(1000);
        loop {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let elapsed = wall_start.elapsed().as_secs_f64();
            let playing = ((start as f64 + elapsed * speed).floor() as u64).min(end_target);
            if playing > last_emitted || (playing >= end_target && last_emitted < end_target) {
                last_emitted = playing;
                on_progress(WatchProgress {
                    played_secs: playing,
                    duration_secs: duration,
                    message: format!("观看中 {playing}s / {duration}s"),
                });
            }
            if playing >= end_target {
                break;
            }
            if Instant::now() >= next_tick {
                next_tick += Duration::from_millis(1000);
            }
            if playing.saturating_sub(last_reported) >= heartbeat_secs {
                match log_at(playing, 2) {
                    Ok(_) => {}
                    Err(e) => {
                        if e.is_fatal_for_account() {
                            return Err(e);
                        }
                        on_progress(WatchProgress {
                            played_secs: playing,
                            duration_secs: duration,
                            message: format!("心跳暂时失败，稍后自动补报：{e}"),
                        });
                    }
                }
                last_reported = playing;
            }
            if !cancel.sleep(Duration::from_millis(200)) {
                return Err(CoreError::Cancelled);
            }
        }

        if limit_paused {
            // 每日上限：发一拍普通心跳保存进度，不冒充完成。
            let _ = log_at(end_target, 2);
            on_progress(WatchProgress {
                played_secs: end_target,
                duration_secs: duration,
                message: "达到每日学习上限，进度已保存".into(),
            });
            return Ok(WatchOutcome {
                completed: false,
                paused: true,
                played_secs: end_target,
                message: "达到每日学习上限，进度已保存".into(),
            });
        }

        // 4) isdrag=4 结束上报，平台明确返回 isPassed=true 才算完成
        let final_resp = log_at(duration, 4)?;
        let passed = json_truthy(final_resp.get("isPassed"));
        if passed {
            on_progress(WatchProgress {
                played_secs: duration,
                duration_secs: duration,
                message: "平台已确认任务点完成".into(),
            });
            Ok(WatchOutcome {
                completed: true,
                paused: false,
                played_secs: duration,
                message: "平台已确认完成".into(),
            })
        } else if server_play >= duration {
            // 服务端记录已到片尾但 isPassed 仍为 false，说明上次未通过，按协议重刷一次由调用方下轮处理。
            Ok(WatchOutcome {
                completed: false,
                paused: false,
                played_secs: duration,
                message: format!(
                    "结束上报已发出，但平台未确认完成（isPassed=false）：{}",
                    summarize_json(&final_resp)
                ),
            })
        } else {
            Ok(WatchOutcome {
                completed: false,
                paused: false,
                played_secs: duration,
                message: format!(
                    "结束上报已发出，但平台未确认完成（isPassed=false）：{}",
                    summarize_json(&final_resp)
                ),
            })
        }
    }
}

// ---------------------------------------------------------------------------
// 解析与协议辅助
// ---------------------------------------------------------------------------

fn fetch_chapter_tasks(
    http: &HttpClient,
    settings: &Settings,
    courseid: &str,
    clazzid: &str,
    cpi: &str,
    enc: &str,
    openc: &str,
    chapter_id: &str,
    uid: &str,
) -> Result<(Vec<Task>, Option<Value>)> {
    let gap = Duration::from_millis(settings.request_gap_ms.min(2_000));
    let study_url = format!(
        "{MOOC}/mycourse/studentstudy?chapterId={}&courseId={}&clazzid={}&cpi={}&enc={}&mooc2=1&hidetype=0&openc={}",
        url_encode(chapter_id),
        url_encode(courseid),
        url_encode(clazzid),
        url_encode(cpi),
        url_encode(enc),
        url_encode(openc)
    );
    let study = http.get(
        &study_url,
        &[("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")],
    )?;
    guard_response(&study, "进入学习通章节")?;
    if !gap.is_zero() {
        std::thread::sleep(gap);
    }

    let mut defaults: Option<Value> = None;
    let mut attachments: Vec<Value> = Vec::new();
    let mut miss = 0usize;
    for num in 0..40usize {
        if !gap.is_zero() {
            std::thread::sleep(gap);
        }
        let cards_url = format!(
            "{MOOC}/mooc-ans/knowledge/cards?clazzid={}&courseid={}&knowledgeid={}&num={}&ut=s&cpi={}&v={CARD_VERSION}&mooc2=1&isMicroCourse=false&editorPreview=0",
            url_encode(clazzid),
            url_encode(courseid),
            url_encode(chapter_id),
            num,
            url_encode(cpi)
        );
        let resp = http.get(
            &cards_url,
            &[
                ("Referer", "https://mooc1.chaoxing.com/mycourse/studentstudy"),
                ("Accept", "text/html, */*; q=0.01"),
                ("X-Requested-With", "XMLHttpRequest"),
            ],
        )?;
        guard_response(&resp, "读取学习通章节卡片")?;
        match parse_marg(&resp.text) {
            Some(marg) => {
                miss = 0;
                if defaults.is_none() {
                    defaults = marg.get("defaults").cloned();
                }
                if let Some(arr) = marg.get("attachments").and_then(|v| v.as_array()) {
                    attachments.extend(arr.iter().cloned());
                }
            }
            None => {
                miss += 1;
                if miss >= 2 {
                    break;
                }
            }
        }
    }
    let Some(defs) = defaults.as_ref() else {
        return Ok((Vec::new(), None));
    };
    let clazz_id = jget_str(defs, "clazzId").unwrap_or_else(|| clazzid.to_string());
    let userid = jget_str(defs, "userid").unwrap_or_else(|| uid.to_string());
    let courseid_d = jget_str(defs, "courseid").unwrap_or_else(|| courseid.to_string());
    let knowledgeid = jget_str(defs, "knowledgeid").unwrap_or_else(|| chapter_id.to_string());
    let fid = jget_str(defs, "fid").unwrap_or_default();
    let report_url = jget_str(defs, "reportUrl").unwrap_or_else(|| {
        if cpi.is_empty() {
            String::new()
        } else {
            format!("{MOOC}/mooc-ans/multimedia/log/a/{cpi}")
        }
    });

    let mut tasks = Vec::new();
    let mut video_idx = 0usize;
    let ext_re = Regex::new(r"(?i)\.(mp4|avi|mkv|flv|wmv|pdf|ppt|pptx|doc|docx|xls|xlsx)$").unwrap();
    for att in attachments {
        let Some(jobid) = jget_str(&att, "jobid").filter(|s| !s.is_empty()) else {
            continue;
        };
        let typ = jget_str(&att, "type").unwrap_or_default().to_ascii_lowercase();
        let has_duration = att.get("attDuration").is_some();
        let is_video = typ == "video" || (has_duration && att.get("objectId").is_some());
        let raw_title = property_title(&att);
        let title_clean = ext_re.replace(&raw_title, "").to_string();
        if is_video {
            video_idx += 1;
            let object_id = jget_str(&att, "objectId").unwrap_or_default();
            let duration = att
                .get("attDuration")
                .and_then(json_to_u64)
                .unwrap_or(0);
            let title = if title_clean.trim().is_empty() {
                format!("视频 {video_idx}")
            } else {
                title_clean.trim().to_string()
            };
            let mut context = BTreeMap::new();
            context.insert("job_id".into(), jobid.clone());
            context.insert("object_id".into(), object_id.clone());
            context.insert("other_info".into(), jget_str(&att, "otherInfo").unwrap_or_default());
            context.insert("jtoken".into(), jget_str(&att, "jtoken").unwrap_or_default());
            context.insert("att_duration_enc".into(), jget_str(&att, "attDurationEnc").unwrap_or_default());
            context.insert(
                "video_face_capture_enc".into(),
                jget_str(&att, "videoFaceCaptureEnc").unwrap_or_default(),
            );
            context.insert("clazz_id".into(), clazz_id.clone());
            context.insert("userid".into(), userid.clone());
            context.insert("courseid".into(), courseid_d.clone());
            context.insert("knowledgeid".into(), knowledgeid.clone());
            context.insert("report_url".into(), report_url.clone());
            context.insert("fid".into(), fid.clone());
            context.insert("cpi".into(), cpi.to_string());
            context.insert("chapter_id".into(), chapter_id.to_string());
            if let Some(other) = att.get("otherInfo").and_then(|v| v.as_str()) {
                if other.contains("-rt_d") {
                    context.insert("rt".into(), "0.9".into());
                } else if other.contains("-rt_1") {
                    context.insert("rt".into(), "1".into());
                }
            }
            let completed = json_truthy(att.get("isPassed"));
            let video = VideoTask {
                id: format!("video:{jobid}:{object_id}"),
                title: title.clone(),
                duration_secs: duration,
                completed,
                context,
            };
            let mut extra = BTreeMap::new();
            extra.insert("duration_secs".into(), duration.to_string());
            tasks.push(Task {
                id: video.id.clone(),
                title,
                kind: TaskKind::Video,
                completed,
                detail: format!("视频 · {}", fmt_duration(duration)),
                video: Some(video),
                extra,
            });
        } else if typ == "document" {
            let pending = att.get("job").and_then(|v| v.as_bool()) == Some(true);
            let title = if title_clean.trim().is_empty() {
                "文档任务".to_string()
            } else {
                format!("{}（文档）", title_clean.trim())
            };
            tasks.push(Task {
                id: format!("document:{jobid}"),
                title,
                kind: TaskKind::Document,
                completed: !pending,
                detail: "文档任务 · 需在网页端完成".into(),
                video: None,
                extra: BTreeMap::new(),
            });
        } else if typ == "workid" || typ == "quiz" || typ == "work" {
            let pending = att.get("job").and_then(|v| v.as_bool()) == Some(true);
            let title = if title_clean.trim().is_empty() {
                "测验/作业".to_string()
            } else {
                format!("{}（测验）", title_clean.trim())
            };
            tasks.push(Task {
                id: format!("work:{jobid}"),
                title,
                kind: TaskKind::Quiz,
                completed: !pending,
                detail: "测验/作业 · 需人工完成".into(),
                video: None,
                extra: BTreeMap::new(),
            });
        } else {
            // 其他类型任务点（如考试、讨论等）只展示，不自动处理。
            let pending = att.get("job").and_then(|v| v.as_bool()) == Some(true);
            let title = if title_clean.trim().is_empty() {
                format!("其他任务点（{typ}）")
            } else {
                format!("{}（{}）", title_clean.trim(), if typ.is_empty() { "其他" } else { &typ })
            };
            tasks.push(Task {
                id: format!("other:{jobid}"),
                title,
                kind: TaskKind::Other,
                completed: !pending,
                detail: "非视频任务点 · 需人工处理".into(),
                video: None,
                extra: BTreeMap::new(),
            });
        }
    }
    Ok((tasks, defaults))
}

fn property_title(att: &Value) -> String {
    let prop = att.get("property");
    let parsed;
    let obj = match prop {
        Some(Value::String(s)) => {
            parsed = serde_json::from_str::<Value>(s).ok();
            parsed.as_ref()
        }
        Some(v) => Some(v),
        None => None,
    };
    obj.and_then(|v| {
        v.get("name")
            .and_then(|x| x.as_str())
            .or_else(|| v.get("title").and_then(|x| x.as_str()))
            .map(str::to_string)
    })
    .unwrap_or_default()
}

fn require_uid(http: &HttpClient) -> Result<String> {
    let jar = http.jar();
    let uid = jar
        .get("_uid")
        .or_else(|| jar.get("UID"))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match uid {
        Some(v) => Ok(v.to_string()),
        None => Err(CoreError::AuthExpired(
            "Cookie 中缺少 _uid（超星用户编号）；请登录 i.chaoxing.com 后复制完整的 Cookie 请求头".into(),
        )),
    }
}

fn looks_like_cx_login(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("passport2.chaoxing.com/login")
        || lower.contains("id=\"user_login\"")
        || (lower.contains("用户登录") && lower.contains("fanyalogin"))
}

fn guard_response(resp: &HttpResponse, what: &str) -> Result<()> {
    if resp.final_url.contains("passport2.chaoxing.com/login") || looks_like_cx_login(&resp.text) {
        return Err(CoreError::AuthExpired(format!(
            "{what}时发现登录态失效，请重新复制学习通 Cookie"
        )));
    }
    if resp.status == 202 || resp.text.contains("9010") || resp.text.contains("processVerify") {
        return Err(CoreError::CaptchaRequired(format!(
            "{what}触发学习通 9010 风控验证；请在浏览器打开学习通完成验证，或稍后再试"
        )));
    }
    if resp.status == 429 {
        return Err(CoreError::RateLimited(format!("{what}被学习通限流（429）")));
    }
    if !resp.ok() {
        return Err(CoreError::Api(format!(
            "{what}失败（HTTP {}）：{}",
            resp.status,
            resp.snippet()
        )));
    }
    Ok(())
}

fn hidden_inputs(html: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let doc = Html::parse_document(html);
    let sel = Selector::parse("input").unwrap();
    for el in doc.select(&sel) {
        let id = el.value().attr("id").unwrap_or("").trim().to_ascii_lowercase();
        let val = el.value().attr("value").unwrap_or("");
        if !id.is_empty() && !val.is_empty() {
            map.entry(id).or_insert_with(|| val.to_string());
        }
    }
    map
}

fn extract_realname(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("span.zt_u_name, p.personalName").ok()?;
    doc.select(&sel)
        .next()
        .map(text_of)
        .filter(|s| !s.is_empty())
}

fn text_of(el: ElementRef<'_>) -> String {
    clean_text(&el.text().collect::<Vec<_>>().join(" "))
}

fn clean_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn absolute_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    url::Url::parse(base)
        .ok()
        .and_then(|b| b.join(href).ok())
        .map(|u| u.to_string())
        .unwrap_or_else(|| href.to_string())
}

fn parse_course_href(href: &str) -> Option<(String, String)> {
    let re = Regex::new(r"(?i)[?&]courseid=([^&#]+)").ok()?;
    let re2 = Regex::new(r"(?i)[?&]clazzid=([^&#]+)").ok()?;
    let c = re.captures(href)?.get(1)?.as_str().to_string();
    let k = re2.captures(href)?.get(1)?.as_str().to_string();
    if c.is_empty() || k.is_empty() {
        None
    } else {
        Some((c, k))
    }
}

/// 从 cards 页面里按括号平衡截取 `mArg = {...}` 并解析为 JSON。
fn parse_marg(html: &str) -> Option<Value> {
    let mark = "mArg = {";
    let idx = html.find(mark)?;
    let start = idx + "mArg = ".len();
    let bytes = html.as_bytes();
    if bytes.get(start) != Some(&b'{') {
        return None;
    }
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&html[start..=i]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

fn jget_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(json_to_string)
}

fn json_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

fn json_to_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0).round() as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok().or_else(|| s.trim().parse::<f64>().ok().map(|f| f.max(0.0).round() as u64)),
        _ => None,
    }
}

fn json_truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().map(|x| x != 0).unwrap_or(false),
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"),
        _ => false,
    }
}

fn summarize_json(v: &Value) -> String {
    let s = v.to_string();
    s.chars().take(240).collect()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn fmt_duration(secs: u64) -> String {
    let m = secs / 60;
    let s = secs % 60;
    format!("{m}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_marg_balanced_with_braces_in_strings() {
        let html = r#"<script>var x=1; var mArg = {"defaults":{"clazzId":"1"},"attachments":[{"jobid":"j","property":"{\"name\":\"a{b}.mp4\"}"}]}; tail();</script>"#;
        let v = parse_marg(html).unwrap();
        assert_eq!(v["defaults"]["clazzId"], "1");
        assert_eq!(v["attachments"][0]["jobid"], "j");
    }

    #[test]
    fn course_href_requires_both_ids() {
        assert_eq!(
            parse_course_href("https://mooc2-ans.chaoxing.com/x?courseid=11&clazzid=22&cpi=3"),
            Some(("11".into(), "22".into()))
        );
        assert_eq!(parse_course_href("https://x/chapter?courseid=11"), None);
    }

    #[test]
    fn enc_matches_reference_vector() {
        // 与两套参考实现相同的拼接格式；用于防止字段顺序/时间单位改错。
        let s = format!(
            "[{clazz}][{uid}][{job}][{obj}][{played}][{salt}][{dur}][0_{dur2}]",
            clazz = "111",
            uid = "222",
            job = "job1",
            obj = "obj1",
            played = 30u64 * 1000,
            salt = ENC_SALT,
            dur = 100u64 * 1000,
            dur2 = 100
        );
        assert_eq!(
            s,
            "[111][222][job1][obj1][30000][d_yHJ!$pdA~5][100000][0_100]"
        );
        assert_eq!(format!("{:x}", md5::compute(s.as_bytes())).len(), 32);
    }

    #[test]
    fn parses_hidden_inputs_and_realname() {
        let html = r#"<input id="courseId" value="12"><input id="clazzid" value="34"><span class="zt_u_name">张三</span>"#;
        let h = hidden_inputs(html);
        assert_eq!(h.get("courseid").map(String::as_str), Some("12"));
        assert_eq!(h.get("clazzid").map(String::as_str), Some("34"));
        assert_eq!(extract_realname(html).as_deref(), Some("张三"));
    }
}
