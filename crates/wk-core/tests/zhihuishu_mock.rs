mod common;
use base64::Engine as _;
use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use common::{start_mock, MockRequest, MockResponse};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wk_core::platform::{adapter_for, WatchCtx, WatchProgress};
use wk_core::*;

type AesDec = cbc::Decryptor<aes::Aes128>;
const IV: &[u8; 16] = b"1g3qqdh4jvbskb9x";
const HOME_KEY: &[u8; 16] = b"7q9oko0vqb3la20r";
const VIDEO_KEY: &[u8; 16] = b"azp53h0kft7qi78q";

fn decrypt_form(req: &MockRequest, key: &[u8; 16]) -> (Value, std::collections::HashMap<String, String>) {
    let mut map = std::collections::HashMap::new();
    for (k, v) in url::form_urlencoded::parse(req.body.as_bytes()) {
        map.insert(k.to_string(), v.to_string());
    }
    let secret = map.get("secretStr").expect("secretStr present");
    let mut buf = base64::engine::general_purpose::STANDARD.decode(secret).expect("b64");
    let pt = AesDec::new_from_slices(key, IV).unwrap().decrypt_padded_mut::<Pkcs7>(&mut buf).expect("aes decrypt").to_vec();
    let v: Value = serde_json::from_slice(&pt).expect("plaintext json");
    (v, map)
}

fn ev_decode(s: &str) -> Vec<String> {
    let bytes: Vec<u8> = (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect();
    let key = b"zzpttjd";
    let text: String = bytes.iter().enumerate().map(|(i, b)| (b ^ key[i % key.len()]) as char).collect();
    text.split(';').map(str::to_string).collect()
}

#[derive(Default)]
struct ZState { study: f64, watch_state: u8, reports: usize }

#[test]
fn zhihuishu_shared_course_mock_flow() {
    let state = Arc::new(Mutex::new(ZState::default()));
    let st2 = state.clone();
    let cookie = "CASLOGC=%7B%22realName%22%3A%22%E6%B5%8B%E8%AF%95%E5%90%8C%E5%AD%A6%22%2C%22userId%22%3A1000001%2C%22uuid%22%3A%22AbCd1234%22%7D; jt-cas=demo; CASTGC=demo";
    let server = start_mock(move |req: &MockRequest| {
        let path = req.path();
        match (req.method.as_str(), path) {
            ("POST", "/gateway/t/v1/student/course/share/queryShareCourseInfo") => {
                let (v, form) = decrypt_form(req, HOME_KEY);
                assert!(form.contains_key("date"), "home post uses outer date field");
                assert_eq!(v["status"], 0);
                MockResponse::json(json!({"code": 200, "result": {"totalCount": 1, "courseOpenDtos": [{
                    "courseId": 21000001, "courseName": "示例共享课·马克思主义基本原理", "teacherName": "教师甲",
                    "progress": "0.0%", "recruitId": 100001, "recruitAndCourseId": "RAC-DEMO-SECRET",
                    "secret": "RAC-DEMO-SECRET", "schoolName": "示例大学"
                }]}}))
            }
            ("POST", "/gateway/t/v1/learning/queryCourse") => {
                let (v, _) = decrypt_form(req, VIDEO_KEY);
                assert_eq!(v["recruitAndCourseId"], "RAC-DEMO-SECRET");
                MockResponse::json(json!({"code": 0, "data": {"recruitId": 100001, "classId": 1, "hasHabbitScore": true, "studyStatus": "0", "courseInfo": {"courseId": 21000001, "name": "示例共享课·马克思主义基本原理", "canJumpChapter": true}}}))
            }
            ("POST", "/gateway/t/v1/learning/videolist") => {
                let (v, _) = decrypt_form(req, VIDEO_KEY);
                assert_eq!(v["recruitAndCourseId"], "RAC-DEMO-SECRET");
                assert_eq!(req.headers.get("x-csrftoken"), None, "zhs does not need csrf header");
                MockResponse::json(json!({"code": 0, "data": {"recruitId": 100001, "courseId": 21000001, "videoChapterDtos": [{
                    "id": 8001001, "name": "第一章 导论", "videoLessons": [
                        {"id": 1000309493, "name": "1.1 单视频课时", "chapterId": 8001001, "ishaveChildrenLesson": false, "videoId": 9001003, "videoSec": 2}
                    ]
                }]}}))
            }
            ("POST", "/gateway/t/v1/learning/queryStuyInfo") => {
                let (v, _) = decrypt_form(req, VIDEO_KEY);
                assert_eq!(v["recruitId"], 100001);
                let st = st2.lock().unwrap();
                MockResponse::json(json!({"code": 0, "data": {"lv": {}, "lesson": {"1000309493": {"watchState": st.watch_state, "studyTotalTime": st.study.round() as i64}}}}))
            }
            ("POST", "/gateway/t/v1/popupAnswer/loadVideoPointerInfo") => {
                let (_v, _) = decrypt_form(req, VIDEO_KEY);
                MockResponse::json(json!({"code": 0, "data": {"questionPoint": []}}))
            }
            ("POST", "/gateway/t/v1/learning/prelearningNote") => {
                let (v, _) = decrypt_form(req, VIDEO_KEY);
                assert_eq!(v["ccCourseId"], 21000001);
                assert_eq!(v["chapterId"], 8001001);
                assert_eq!(v["lessonId"], 1000309493);
                assert_eq!(v["lessonVideoId"], 0);
                assert_eq!(v["recruitId"], 100001);
                assert_eq!(v["videoId"], 9001003);
                assert_eq!(v["isApply"], 1);
                MockResponse::json(json!({"code": 0, "data": {"studiedLessonDto": {"id": 700000001}}}))
            }
            ("POST", "/gateway/t/v1/learning/saveDatabaseIntervalTimeV2") => {
                let (v, _) = decrypt_form(req, VIDEO_KEY);
                assert_eq!(v["courseId"], 21000001);
                let token = base64::engine::general_purpose::STANDARD.decode(v["zwsds"].as_str().unwrap()).unwrap();
                assert_eq!(String::from_utf8(token).unwrap(), "700000001");
                let ew = v["ewssw"].as_str().unwrap();
                assert!(ew == "0,1" || ew.starts_with("0,1,"), "watch point prefix, got {ew}");
                let parts = ev_decode(v["sdsew"].as_str().unwrap());
                assert_eq!(parts.len(), 10, "sdsew has 10 elements: {parts:?}");
                assert_eq!(parts[0], "100001");
                assert_eq!(parts[1], "1000309493");
                assert_eq!(parts[2], "0");
                assert_eq!(parts[3], "9001003");
                assert_eq!(parts[4], "8001001");
                assert_eq!(parts[5], "0");
                assert_eq!(parts[9], "AbCd1234zhs");
                let study: f64 = parts[7].parse().unwrap();
                let play: f64 = parts[6].parse().unwrap();
                assert!(play >= 0.0);
                let mut st = st2.lock().unwrap();
                if study > st.study { st.study = study; }
                if st.study >= 2.0 { st.watch_state = 1; }
                st.reports += 1;
                MockResponse::json(json!({"code": 0, "message": "成功", "data": null}))
            }
            _ => MockResponse::text(format!("unexpected {} {}", req.method, req.target)).status(404),
        }
    });

    let mut account = AccountConfig::new(Platform::Zhihuishu, "智慧树测试", cookie);
    account.base_url = Some(server.base_url());
    let settings = Settings {
        speed: 2.0,
        heartbeat_interval_secs: Some(1),
        request_gap_ms: 0,
        ..Default::default()
    };
    let adapter = adapter_for(Platform::Zhihuishu);
    let info = adapter.check_session(&account, &settings).expect("check_session");
    assert_eq!(info.user_name.as_deref(), Some("测试同学"));
    let courses = adapter.list_courses(&account, &settings).expect("list_courses");
    assert_eq!(courses.len(), 1);
    assert_eq!(courses[0].name, "示例共享课·马克思主义基本原理");
    let loaded = adapter.load_course(&account, &settings, &courses[0]).expect("load_course");
    assert_eq!(loaded.chapters.len(), 1);
    let video = loaded.chapters[0].tasks[0].video.clone().expect("video");
    assert_eq!(video.duration_secs, 2);
    assert_eq!(video.context.get("video_id").map(String::as_str), Some("9001003"));
    assert_eq!(video.context.get("small_lesson_id").map(String::as_str), Some("0"));

    let cancel = CancelToken::new();
    let mut updates: Vec<u64> = Vec::new();
    {
        let mut on_progress = |p: WatchProgress| updates.push(p.played_secs);
        let mut ctx = WatchCtx {
            account: &account, settings: &settings, course: &loaded, video: &video,
            start_secs: 0, max_additional_secs: None, cancel: &cancel, on_progress: &mut on_progress,
        };
        let outcome = adapter.watch_video(&mut ctx).expect("watch_video");
        assert!(outcome.completed, "expected completed: {}", outcome.message);
    }
    assert!(!updates.is_empty());
    let st = state.lock().unwrap();
    assert!(st.reports >= 1);
    assert_eq!(st.watch_state, 1);
    assert!((st.study - 2.0).abs() < 0.001, "study={}", st.study);
    drop(st);

    // Engine end-to-end with fresh store and reset mock state
    { let mut st = state.lock().unwrap(); *st = ZState::default(); }
    let tmp = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(format!("wangke-zhs-engine-{}-{}", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));
    let paths = Paths::from_root(&tmp);
    paths.ensure().unwrap();
    let handle = Engine::start(&paths, RunRequest { accounts: vec![AccountPlan { account: account.clone(), courses: vec![] }] }, settings);
    let mut events = Vec::new();
    let mut finished = false;
    loop {
        match handle.receiver().recv_timeout(Duration::from_secs(12)) {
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
