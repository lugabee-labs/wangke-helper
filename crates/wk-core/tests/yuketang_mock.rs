mod common;
use common::{start_mock, MockRequest, MockResponse};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wk_core::platform::WatchProgress;
use wk_core::*;

#[test]
fn yuketang_full_mock_flow_and_engine() {
    let state = Arc::new(Mutex::new((0.0f64, false))); // (progress, completed)
    let state2 = state.clone();
    let state3 = state.clone();
    let hb_count = Arc::new(Mutex::new(0usize));
    let hb_count2 = hb_count.clone();
    let server = start_mock(move |req: &MockRequest| {
        let path = req.path();
        let q = req.query();
        match (req.method.as_str(), path) {
            ("GET", "/v/course_meta/user_info") => {
                assert_eq!(req.headers.get("xtbz").map(String::as_str), Some("ykt"));
                assert!(req.headers.get("cookie").map(|c| c.contains("sessionid=abc")).unwrap_or(false));
                MockResponse::json(json!({"success": true, "data": {"user_profile": {"user_id": 1000001, "nickname": "测试同学"}}}))
            }
            ("GET", "/v2/api/web/courses/list") => {
                assert_eq!(q.get("identity").map(String::as_str), Some("2"));
                assert_eq!(req.headers.get("x-csrftoken").map(String::as_str), Some("csrf1"));
                MockResponse::json(json!({"errcode": 0, "data": {"list": [{"name": "示例课程·数据结构", "classroom_id": 12345678}]}}))
            }
            ("GET", "/v2/api/web/classrooms/12345678") => {
                assert_eq!(req.headers.get("classroom-id").map(String::as_str), Some("12345678"));
                MockResponse::json(json!({"errcode": 0, "data": {"course_name": "示例课程·数据结构", "name": "2026秋-示例班", "teacher_name": "教师甲", "course_sign": "sign_demo_abc", "uv_id": 3078}}))
            }
            ("GET", "/mooc-api/v1/lms/learn/course/chapter") => {
                assert_eq!(q.get("cid").map(String::as_str), Some("12345678"));
                assert_eq!(q.get("sign").map(String::as_str), Some("sign_demo_abc"));
                assert_eq!(q.get("uv_id").map(String::as_str), Some("3078"));
                assert_eq!(req.headers.get("classroom-id").map(String::as_str), Some("12345678"));
                MockResponse::json(json!({"success": true, "data": {"course_chapter": [{"id": 1001, "name": "第一章 绪论", "section_leaf_list": [{"id": 2001, "name": "1.1 小节A", "leaf_list": [{"id": 3001001, "name": "1.1 视频A", "leaf_type": 0}, {"id": 3001002, "name": "1.1 作业", "leaf_type": 6}]}]}]}}))
            }
            ("GET", "/mooc-api/v1/lms/learn/leaf_info/12345678/3001001/") => {
                assert_eq!(req.headers.get("classroom-id").map(String::as_str), Some("12345678"));
                MockResponse::json(json!({"success": true, "data": {"id": 3001001, "name": "1.1 视频A", "leaf_type": 0, "user_id": 1000001, "course_id": 5001001, "classroom_id": 12345678, "sku_id": 9001, "content_info": {"media": {"ccid": "cc_demo_001", "duration": 2.0, "playurl": "https://cdn.example.invalid/video.m3u8"}}}}))
            }
            ("GET", "/video-log/get_video_watch_progress/") => {
                assert_eq!(q.get("video_id").map(String::as_str), Some("3001001"));
                assert_eq!(q.get("cid").map(String::as_str), Some("5001001"));
                assert_eq!(q.get("user_id").map(String::as_str), Some("1000001"));
                assert_eq!(q.get("classroom_id").map(String::as_str), Some("12345678"));
                let (p, done) = *state.lock().unwrap();
                let rate = if done { 1.0 } else { p / 2.0 };
                MockResponse::json(json!({"code": 0, "data": {"3001001": {"rate": rate, "watch_length": p, "completed": if done {1} else {0}, "video_length": 2, "last_point": p}}}))
            }
            ("POST", "/video-log/heartbeat/") => {
                assert_eq!(req.headers.get("classroom-id").map(String::as_str), Some("12345678"));
                assert_eq!(req.headers.get("xtbz").map(String::as_str), Some("ykt"));
                let body: Value = serde_json::from_str(&req.body).expect("heartbeat json body");
                let arr = body["heart_data"].as_array().expect("heart_data array");
                assert!(!arr.is_empty());
                for ev in arr {
                    assert_eq!(ev["p"], "web");
                    assert_eq!(ev["lob"], "ykt");
                    assert_eq!(ev["u"], 1000001);
                    assert_eq!(ev["c"], 5001001);
                    assert_eq!(ev["v"], 3001001);
                    assert_eq!(ev["skuid"], 9001);
                    assert_eq!(ev["classroomid"], 12345678);
                    assert_eq!(ev["cc"], "cc_demo_001");
                    assert_eq!(ev["t"], "video");
                    assert!(ev.get("cards_id").is_some() && ev.get("slide").is_some() && ev.get("v_url").is_some());
                    if ev["et"] == "heartbeat" {
                        let cp = ev["cp"].as_f64().unwrap_or(0.0);
                        let mut st = state2.lock().unwrap();
                        if cp >= st.0 { st.0 = cp; }
                        if st.0 >= 1.999 { st.1 = true; st.0 = 2.0; }
                    }
                }
                *hb_count2.lock().unwrap() += arr.iter().filter(|e| e["et"] == "heartbeat").count();
                MockResponse::json(json!({"success": true}))
            }
            _ => MockResponse::text(format!("unexpected {} {}", req.method, req.target)).status(404),
        }
    });

    let mut account = AccountConfig::new(Platform::Yuketang, "雨课堂测试", "sessionid=abc; csrftoken=csrf1; uv_id=3078; university_id=3078");
    account.base_url = Some(server.base_url());
    let settings = Settings {
        speed: 2.0,
        heartbeat_interval_secs: Some(1),
        request_gap_ms: 0,
        ..Default::default()
    };
    let session = AccountSession::new(&account, &settings).expect("session");
    let info = session.check_session().expect("check_session");
    assert_eq!(info.user_name.as_deref(), Some("测试同学"));
    let courses = session.list_courses().expect("list_courses");
    assert_eq!(courses.len(), 1);
    assert_eq!(courses[0].name, "示例课程·数据结构");
    let loaded = session.load_course(&courses[0]).expect("load_course");
    assert_eq!(loaded.chapters.len(), 1);
    let tasks = &loaded.chapters[0].tasks;
    assert_eq!(tasks.len(), 1, "only video leaves become tasks: {tasks:?}");
    let video = tasks[0].video.clone().expect("video context");
    assert_eq!(video.duration_secs, 2);
    assert_eq!(video.context.get("video_id").map(String::as_str), Some("3001001"));
    assert_eq!(loaded.teacher.as_deref(), Some("教师甲"));

    // Reset progress for direct watch test (load_course's progress check does not mutate).
    let cancel = CancelToken::new();
    let mut on_progress = |_p: WatchProgress| {};
    let outcome = session.watch_video(&loaded, &video, 0, None, &cancel, &mut on_progress).expect("watch_video");
    assert!(outcome.completed, "expected complete: {}", outcome.message);
    assert!(*hb_count.lock().unwrap() >= 1);
    assert!(state3.lock().unwrap().1);

    // Engine end-to-end with a fresh path/store, new state.
    {
        let mut st = state3.lock().unwrap();
        st.0 = 0.0; st.1 = false;
    }
    let tmp = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(format!("wangke-ykt-engine-{}-{}", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));
    let paths = Paths::from_root(&tmp);
    paths.ensure().unwrap();
    let handle = Engine::start(&paths, RunRequest { accounts: vec![AccountPlan { account: account.clone(), courses: vec![] }] }, settings);
    let mut events = Vec::new();
    let mut finished = false;
    loop {
        match handle.receiver().recv_timeout(Duration::from_secs(10)) {
            Ok(ev) => {
                let f = matches!(ev, EngineEvent::RunFinished { .. });
                events.push(ev);
                if f { finished = true; break; }
            }
            Err(_) => break,
        }
    }
    assert!(finished, "engine timeout: {events:#?}");
    handle.join();
    let summary = events.iter().rev().find_map(|e| match e { EngineEvent::RunFinished { summary, .. } => Some(summary.clone()), _ => None }).unwrap();
    assert_eq!(summary.completed, 1, "events={events:#?}");
    assert_eq!(summary.failed, 0);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn yuketang_missing_sessionid_is_auth_error() {
    let account = AccountConfig::new(Platform::Yuketang, "无 cookie", "csrftoken=x; uv_id=1");
    let settings = Settings::default();
    let err = probe_account(&account, &settings).unwrap_err();
    assert!(matches!(err, CoreError::AuthExpired(_)), "got {err:?}");
}

fn box_bytes(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + payload.len());
    v.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    v.extend_from_slice(typ);
    v.extend_from_slice(payload);
    v
}

fn synthetic_mp4(duration_ms: u32) -> Vec<u8> {
    let mut mvhd = vec![0u8; 4 + 4 + 4 + 4 + 4 + 80];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&duration_ms.to_be_bytes());
    let mut file = box_bytes(b"ftyp", b"isom\0\0\0\0isom");
    file.extend(box_bytes(b"moov", &box_bytes(b"mvhd", &mvhd)));
    file.extend(box_bytes(b"mdat", &[0u8; 32]));
    file
}

/// 复现 issue #2：学校域部署（如 ecut）media 无 duration/playurl、进度接口 SYSTEM USER NOT FOUND。
/// 期望：昵称回退 name；课程名优先 course.name；时长从 mp4 Range mvhd 得到；
/// watch 不硬错、不伪装完成，而是发完心跳后返回 paused + 可读说明，由网页端核对。
#[test]
fn yuketang_school_domain_uses_mvhd_and_reports_unverifiable_completion() {
    let mp4 = synthetic_mp4(4000); // 4.0 秒
    let mp4_for_server = mp4.clone();
    let hb_state = Arc::new(Mutex::new((0usize, 0.0f64)));
    let hb_state2 = hb_state.clone();
    let playurl_calls = Arc::new(Mutex::new(0usize));
    let playurl_calls2 = playurl_calls.clone();
    let server = start_mock(move |req: &MockRequest| {
        let path = req.path();
        let q = req.query();
        match (req.method.as_str(), path) {
            ("GET", "/v/course_meta/user_info") => MockResponse::json(json!({
                "success": true,
                "data": {"user_profile": {"user_id": 1000001, "nickname": "", "name": "高启东"}}
            })),
            ("GET", "/v2/api/web/courses/list") => MockResponse::json(json!({
                "errcode": 0,
                "data": {"list": [{
                    "name": "2026秋-2623607,2623606",
                    "classroom_id": 31349898,
                    "course": {"name": "太极课·真名"}
                }]}
            })),
            ("GET", "/v2/api/web/classrooms/31349898") => MockResponse::json(json!({
                "errcode": 0,
                "data": {"course_name": "太极课·真名", "name": "2026秋-教学班", "teacher_name": "教师乙", "course_sign": "sign_ecut", "uv_id": 3700}
            })),
            ("GET", "/mooc-api/v1/lms/learn/course/chapter") => MockResponse::json(json!({
                "success": true,
                "data": {"course_chapter": [{"id": 2001, "name": "第一章 太极", "section_leaf_list": [
                    {"id": 2101, "name": "第一式", "leaf_list": [{"id": 4001, "name": "太极第一式", "leaf_type": 0}]}
                ]}]}
            })),
            ("GET", "/mooc-api/v1/lms/learn/leaf_info/31349898/4001/") => MockResponse::json(json!({
                "success": true,
                "data": {"id": 4001, "name": "太极第一式", "leaf_type": 0, "user_id": 1000001, "course_id": 5001002,
                    "classroom_id": 31349898, "sku_id": 9002,
                    "content_info": {"media": {"ccid": "cc_ecut_4001", "size": 600_000, "duration": null, "playurl": null}}}
            })),
            ("GET", "/api/open/audiovideo/playurl") => {
                assert_eq!(q.get("video_id").map(String::as_str), Some("cc_ecut_4001"));
                *playurl_calls2.lock().unwrap() += 1;
                MockResponse::json(json!({"success": true, "data": {"playurl": {"sources": {"hd": ["https://cdn.example.invalid/ecut/4001.mp4?token=x"]}}}}))
            }
            ("GET", "/ecut/4001.mp4") => {
                assert!(req.headers.get("cookie").is_none(), "CDN probe must not leak session cookies");
                assert_eq!(req.headers.get("range").map(String::as_str), Some("bytes=0-1048575"));
                MockResponse::bytes(mp4_for_server.clone(), "video/mp4").status(206)
            }
            ("GET", "/video-log/get_video_watch_progress/") => {
                // ecut 实测：任何 user_id 都返回此错误（HTTP 200，无 code 字段）
                MockResponse::json(json!({"msg": "SYSTEM USER NOT FOUND", "error_code": 40000}))
            }
            ("POST", "/video-log/heartbeat/") => {
                assert_eq!(req.headers.get("classroom-id").map(String::as_str), Some("31349898"));
                let body: Value = serde_json::from_str(&req.body).expect("heartbeat json");
                for ev in body["heart_data"].as_array().expect("heart_data") {
                    if ev["et"] == "heartbeat" {
                        let cp = ev["cp"].as_f64().unwrap_or(0.0);
                        let mut st = hb_state2.lock().unwrap();
                        st.0 += 1;
                        if cp >= st.1 { st.1 = cp; }
                    }
                }
                MockResponse::json(json!({}))
            }
            _ => MockResponse::text(format!("unexpected {} {}", req.method, req.target)).status(404),
        }
    });

    let mut account = AccountConfig::new(Platform::Yuketang, "学校域测试", "sessionid=abc; csrftoken=csrf1; uv_id=3700; university_id=3700");
    account.school_domain = "ecut.yuketang.cn".into();
    account.base_url = Some(server.base_url());
    let settings = Settings {
        speed: 2.0,
        heartbeat_interval_secs: Some(1),
        request_gap_ms: 0,
        ..Default::default()
    };
    let session = AccountSession::new(&account, &settings).expect("session");
    let info = session.check_session().expect("check_session");
    assert_eq!(info.user_name.as_deref(), Some("高启东"), "empty nickname must fall back to name");
    let courses = session.list_courses().expect("list");
    assert_eq!(courses.len(), 1);
    assert_eq!(courses[0].name, "太极课·真名", "course.name must win over class-group name");
    let loaded = session.load_course(&courses[0]).expect("load");
    assert_eq!(loaded.name, "太极课·真名");
    assert_eq!(loaded.chapters.len(), 1);
    let video = loaded.chapters[0].tasks[0].video.clone().expect("video");
    assert_eq!(video.duration_secs, 4, "duration should come from mp4 mvhd");
    assert_eq!(video.context.get("duration_source").map(String::as_str), Some("mvhd"));
    assert!(loaded.chapters[0].tasks[0].detail.contains("0:04"));
    assert!(*playurl_calls.lock().unwrap() >= 1);

    let cancel = CancelToken::new();
    let mut updates = Vec::new();
    let outcome = {
        let mut on_progress = |p: WatchProgress| updates.push(p.played_secs);
        session.watch_video(&loaded, &video, 0, None, &cancel, &mut on_progress).expect("watch_video must not hard-fail")
    };
    assert!(!outcome.completed, "must not fake completion when progress API is unavailable");
    assert!(outcome.paused, "unverifiable completion is a non-failure skip: {}", outcome.message);
    assert!(outcome.message.contains("进度查询接口不可用"), "message={}", outcome.message);
    assert!(outcome.message.contains("SYSTEM USER NOT FOUND"), "message={}", outcome.message);
    let (beats, last_cp) = *hb_state.lock().unwrap();
    assert!(beats >= 2, "heartbeats sent: {beats}");
    assert!((last_cp - 4.0).abs() < 0.001, "last heartbeat should reach mvhd duration, got {last_cp}");
    assert!(!updates.is_empty());

    // 再确认：engine 把这类“无法自动确认”记为 skipped 而非 failed / account error。
    let tmp = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(format!("wangke-ykt-ecut-{}-{}", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));
    let paths = Paths::from_root(&tmp);
    paths.ensure().unwrap();
    let handle = Engine::start(&paths, RunRequest { accounts: vec![AccountPlan { account: account.clone(), courses: vec![] }] }, settings);
    let mut events = Vec::new();
    let mut finished = false;
    loop {
        match handle.receiver().recv_timeout(Duration::from_secs(15)) {
            Ok(ev) => {
                let f = matches!(ev, EngineEvent::RunFinished { .. });
                events.push(ev);
                if f { finished = true; break; }
            }
            Err(_) => break,
        }
    }
    assert!(finished, "engine timeout: {events:#?}");
    handle.join();
    let summary = events.iter().rev().find_map(|e| match e { EngineEvent::RunFinished { summary, .. } => Some(summary.clone()), _ => None }).unwrap();
    assert_eq!(summary.failed, 0, "events={events:#?}");
    assert_eq!(summary.accounts_failed, 0, "events={events:#?}");
    assert_eq!(summary.skipped, 1, "events={events:#?}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn yuketang_media_null_still_loads_with_estimated_fallback() {
    let server = start_mock(|req: &MockRequest| {
        let q = req.query();
        match (req.method.as_str(), req.path()) {
            ("GET", "/v/course_meta/user_info") => MockResponse::json(json!({"success": true, "data": {"user_profile": {"user_id": 1, "name": "同学"}}})),
            ("GET", "/v2/api/web/courses/list") => MockResponse::json(json!({"errcode": 0, "data": {"list": [{"name": "班", "classroom_id": 99, "course": {"name": "无媒体课程"}}]}})),
            ("GET", "/v2/api/web/classrooms/99") => MockResponse::json(json!({"errcode": 0, "data": {"course_name": "无媒体课程", "course_sign": "s", "uv_id": 1}})),
            ("GET", "/mooc-api/v1/lms/learn/course/chapter") => MockResponse::json(json!({"success": true, "data": {"course_chapter": [{"id": 1, "name": "章", "section_leaf_list": [{"id": 2, "name": "节", "leaf_list": [{"id": 3, "name": "空媒体视频", "leaf_type": 0}]}]}]}})),
            ("GET", "/mooc-api/v1/lms/learn/leaf_info/99/3/") => MockResponse::json(json!({"success": true, "data": {"id": 3, "name": "空媒体视频", "leaf_type": 0, "user_id": 1, "course_id": 2, "classroom_id": 99, "sku_id": 3, "content_info": {"media": null}}})),
            ("GET", "/video-log/get_video_watch_progress/") => MockResponse::json(json!({"msg": "SYSTEM USER NOT FOUND", "error_code": 40000})),
            _ => { let _ = q; MockResponse::text("unexpected").status(404) }
        }
    });
    let mut account = AccountConfig::new(Platform::Yuketang, "空媒体", "sessionid=abc; uv_id=1");
    account.base_url = Some(server.base_url());
    let settings = Settings { request_gap_ms: 0, ..Default::default() };
    let session = AccountSession::new(&account, &settings).unwrap();
    let courses = session.list_courses().unwrap();
    let loaded = session.load_course(&courses[0]).expect("media=null must not abort load_course");
    let video = loaded.chapters[0].tasks[0].video.clone().expect("video");
    assert_eq!(video.duration_secs, 900, "fallback duration");
    assert_eq!(video.context.get("duration_source").map(String::as_str), Some("fallback"));
    assert_eq!(video.context.get("duration_estimated").map(String::as_str), Some("1"));
    assert!(loaded.chapters[0].tasks[0].detail.contains("估算"));
}
