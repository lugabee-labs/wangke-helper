mod common;
use common::{start_mock, MockRequest, MockResponse};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wk_core::platform::{adapter_for, WatchCtx, WatchProgress};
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
    let adapter = adapter_for(Platform::Yuketang);
    let info = adapter.check_session(&account, &settings).expect("check_session");
    assert_eq!(info.user_name.as_deref(), Some("测试同学"));
    let courses = adapter.list_courses(&account, &settings).expect("list_courses");
    assert_eq!(courses.len(), 1);
    assert_eq!(courses[0].name, "示例课程·数据结构");
    let loaded = adapter.load_course(&account, &settings, &courses[0]).expect("load_course");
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
    let mut ctx = WatchCtx {
        account: &account,
        settings: &settings,
        course: &loaded,
        video: &video,
        start_secs: 0,
        max_additional_secs: None,
        cancel: &cancel,
        on_progress: &mut on_progress,
    };
    let outcome = adapter.watch_video(&mut ctx).expect("watch_video");
    assert!(outcome.completed, "expected complete: {}", outcome.message);
    drop(on_progress);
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
    let err = adapter_for(Platform::Yuketang).check_session(&account, &settings).unwrap_err();
    assert!(matches!(err, CoreError::AuthExpired(_)), "got {err:?}");
}
