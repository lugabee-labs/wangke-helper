mod common;
use common::{start_mock, MockRequest, MockResponse};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wk_core::platform::WatchProgress;
use std::sync::atomic::{AtomicUsize, Ordering};
use wk_core::*;

fn build_marg() -> Value {
    json!({
        "defaults": {
            "clazzId": "2002", "userid": "123456", "courseid": "1001",
            "knowledgeid": "5001", "fid": "999",
            "reportUrl": "https://mooc1.chaoxing.com/mooc-ans/multimedia/log/a/3003",
            "fid1": "x"
        },
        "attachments": [
            {
                "type": "video", "jobid": "job-v-1", "objectId": "obj-1",
                "attDuration": 2, "attDurationEnc": "de-1", "videoFaceCaptureEnc": "",
                "isPassed": false, "otherInfo": "abc123&x=1", "jtoken": "jt-1",
                "property": "{\"name\":\"第一讲.mp4\"}"
            },
            {
                "type": "document", "jobid": "job-doc-1", "job": true,
                "property": "{\"name\":\"讲义.pdf\"}"
            },
            {
                "type": "workid", "jobid": "job-work-1", "job": true,
                "property": "{\"name\":\"小测\"}"
            }
        ]
    })
}

#[test]
fn chaoxing_full_mock_flow() {
    let logs: Arc<Mutex<Vec<HashMap<String, String>>>> = Arc::new(Mutex::new(Vec::new()));
    let logs2 = logs.clone();
    let base_calls = Arc::new(AtomicUsize::new(0));
    let server = start_mock(move |req: &MockRequest| {
        let path = req.path();
        let q = req.query();
        if path != "/base" {
            assert!(req.headers.get("cookie").map(|c| c.contains("cx_run=keepme")).unwrap_or(false), "session cookie missing on {}", req.target);
        }
        match (req.method.as_str(), path) {
            ("GET", "/base") => {
                let n = base_calls.fetch_add(1, Ordering::SeqCst);
                let resp = MockResponse::html(
                    r#"<html><body><span class="zt_u_name">测试同学</span>
                    <a name="课程" dataurl="https://mooc2-ans.chaoxing.com/mooc2-ans/visit/courselistdata?courseType=1">课程</a></body></html>"#,
                );
                if n == 0 { resp.header("Set-Cookie", "cx_run=keepme; Path=/") } else { resp }
            }
            ("GET", "/mooc2-ans/visit/courselistdata") => MockResponse::html(
                r#"<html><body><input id="courseFolderId" value="0"><input id="searchInput" value=""><input id="single" value="0"><input id="superstarClass" value="0"><input id="isFirefly" value="0"><input id="filterFid" value=""><div id="myLearn" coursetype="1"></div></body></html>"#,
            ),
            ("POST", "/mooc2-ans/visit/courselistdata") => MockResponse::html(
                r#"<div id="stuNormalCourseListDiv"><div><div class="course-info"><div class="inlineBlock"><a href="https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/studentcourse?courseid=1001&clazzid=2002&cpi=3003&enc=enc0&entry=1"><span>测试课程</span></a></div></div></div></div>"#,
            ),
            ("GET", "/mooc2-ans/mycourse/studentcourse") if !q.contains_key("stuenc") => MockResponse::html(
                r#"<html><body><input id="courseid" value="1001"><input id="clazzid" value="2002"><input id="cpi" value="3003"><input id="enc" value="enc0"><input id="openc" value=""><input id="heardut" value="s"><input id="t" value="1700000000000"></body></html>"#,
            ),
            ("GET", "/mooc2-ans/mycourse/studentcourse") => MockResponse::html(
                r#"<div class="chapter_head">已完成任务点: 0/1</div>
                <div class="chapter_item" id="cur5001"><div class="clicktitle">第一章 测试</div><input class="knowledgeJobCount" value="1"></div>
                <div class="chapter_item" id="cur5002"><div class="clicktitle">已完成章节</div><input class="knowledgeJobCount" value="0"><div class="catalog_state icon_yiwanc"></div></div>"#,
            ),
            ("GET", "/mycourse/studentstudy") => MockResponse::html("<html>study</html>"),
            ("GET", "/mooc-ans/knowledge/cards") => {
                let num = q.get("num").map(String::as_str).unwrap_or("0");
                if num == "0" {
                    let js = format!("<html><script>var mArg = {}; var z=1;</script></html>", build_marg());
                    MockResponse::html(js)
                } else {
                    MockResponse::html("<html><body>no more</body></html>")
                }
            }
            ("GET", "/ananas/status/obj-1") => {
                assert_eq!(q.get("k").map(String::as_str), Some("999"), "status uses defaults.fid");
                MockResponse::json(json!({"dtoken": "dtok-abc", "playTime": 0, "duration": 2000}))
            }
            ("GET", p) if p.starts_with("/mooc-ans/multimedia/log/a/3003/") => {
                let isdrag = q.get("isdrag").cloned().unwrap_or_default();
                let clazz = q.get("clazzId").cloned().unwrap_or_default();
                let uid = q.get("userid").cloned().unwrap_or_default();
                let job = q.get("jobid").cloned().unwrap_or_default();
                let obj = q.get("objectId").cloned().unwrap_or_default();
                let playing: u64 = q.get("playingTime").and_then(|s| s.parse().ok()).unwrap_or(0);
                let duration: u64 = q.get("duration").and_then(|s| s.parse().ok()).unwrap_or(0);
                let clip = q.get("clipTime").cloned().unwrap_or_default();
                let enc_src = format!(
                    "[{clazz}][{uid}][{job}][{obj}][{}][d_yHJ!$pdA~5][{}][{clip}]",
                    playing * 1000, duration * 1000
                );
                let expected = format!("{:x}", md5::compute(enc_src.as_bytes()));
                assert_eq!(q.get("enc").map(String::as_str), Some(expected.as_str()), "enc signature mismatch");
                assert_eq!(q.get("courseId").map(String::as_str), Some("1001"));
                assert_eq!(q.get("otherInfo").map(String::as_str), Some("abc123"));
                assert_eq!(q.get("view").map(String::as_str), Some("pc"));
                assert_eq!(q.get("dtype").map(String::as_str), Some("Video"));
                logs2.lock().unwrap().push(q.clone());
                MockResponse::json(json!({"isPassed": isdrag == "4", "msg": "ok"}))
            }
            _ => MockResponse::text(format!("unexpected {} {}", req.method, req.target)).status(404),
        }
    });

    let mut account = AccountConfig::new(Platform::Chaoxing, "测试账号", "_uid=123456; UID=123456");
    account.base_url = Some(server.base_url());
    let settings = Settings {
        heartbeat_interval_secs: Some(1),
        request_gap_ms: 0,
        ..Default::default()
    };
    // 同一个 AccountSession 贯穿 check → list → load → watch：
    // /base 只在第一次响应里下发 cx_run=keepme，后续所有请求都要求带着它。
    let session = AccountSession::new(&account, &settings).expect("session");
    let info = session.check_session().expect("check_session");
    assert!(info.ok);
    assert_eq!(info.user_name.as_deref(), Some("测试同学"));

    let courses = session.list_courses().expect("list_courses");
    assert_eq!(courses.len(), 1);
    assert_eq!(courses[0].name, "测试课程");
    let loaded = session.load_course(&courses[0]).expect("load_course");
    assert_eq!(loaded.chapters.len(), 2);
    assert!(loaded.chapters[1].tasks.is_empty(), "done chapter is skipped");
    let ch = &loaded.chapters[0];
    let video_task = ch.tasks.iter().find(|t| t.kind == TaskKind::Video).expect("video task");
    assert_eq!(video_task.title, "第一讲");
    let video = video_task.video.clone().expect("video context");
    assert_eq!(video.duration_secs, 2);
    assert!(ch.tasks.iter().any(|t| t.kind == TaskKind::Document));
    assert!(ch.tasks.iter().any(|t| t.kind == TaskKind::Quiz));

    let cancel = CancelToken::new();
    let mut seen_update = false;
    let mut on_progress = |p: WatchProgress| {
        if p.played_secs >= 1 { seen_update = true; }
    };
    let t0 = Instant::now();
    let outcome = session.watch_video(&loaded, &video, 0, None, &cancel, &mut on_progress).expect("watch_video");
    assert!(outcome.completed, "expected completed, got {}", outcome.message);
    assert!(t0.elapsed() >= Duration::from_millis(1900), "must follow real clock");
    drop(on_progress);
    assert!(seen_update);
    let calls = logs.lock().unwrap().clone();
    let drags: Vec<&str> = calls.iter().filter_map(|q| q.get("isdrag").map(String::as_str)).collect();
    assert!(drags.first() == Some(&"3"), "first heartbeat is isdrag=3: {drags:?}");
    assert!(drags.last() == Some(&"4"), "final heartbeat is isdrag=4: {drags:?}");
    assert!(drags.contains(&"2"), "periodic heartbeat present: {drags:?}");
    let times: Vec<u64> = calls.iter().filter_map(|q| q.get("playingTime").and_then(|s| s.parse().ok())).collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "playingTime monotonic: {times:?}");
    assert_eq!(times.last().copied(), Some(2));
}

#[test]
fn chaoxing_engine_end_to_end_and_local_resume() {
    let base_calls = Arc::new(AtomicUsize::new(0));
    let base_calls_reset = base_calls.clone();
    let server = start_mock(move |req: &MockRequest| {
        let path = req.path();
        let q = req.query();
        if path != "/base" {
            assert!(req.headers.get("cookie").map(|c| c.contains("cx_run=keepme")).unwrap_or(false), "session cookie missing on {}", req.target);
        }
        match (req.method.as_str(), path) {
            ("GET", "/base") => {
                let n = base_calls.fetch_add(1, Ordering::SeqCst);
                let resp = MockResponse::html(
                    r#"<html><body><span class="zt_u_name">测试同学</span><a name="课程" dataurl="https://mooc2-ans.chaoxing.com/mooc2-ans/visit/courselistdata?courseType=1">课程</a></body></html>"#,
                );
                if n == 0 { resp.header("Set-Cookie", "cx_run=keepme; Path=/") } else { resp }
            }
            ("GET", "/mooc2-ans/visit/courselistdata") => MockResponse::html(
                r#"<input id="courseFolderId" value="0"><input id="searchInput" value=""><input id="single" value="0"><input id="superstarClass" value="0"><input id="isFirefly" value="0"><input id="filterFid" value=""><div id="myLearn" coursetype="1"></div>"#,
            ),
            ("POST", "/mooc2-ans/visit/courselistdata") => MockResponse::html(
                r#"<div id="stuNormalCourseListDiv"><div><div class="course-info"><div class="inlineBlock"><a href="https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/studentcourse?courseid=1001&clazzid=2002&cpi=3003&enc=enc0&entry=1"><span>测试课程</span></a></div></div></div></div>"#,
            ),
            ("GET", "/mooc2-ans/mycourse/studentcourse") if !q.contains_key("stuenc") => MockResponse::html(
                r#"<input id="courseid" value="1001"><input id="clazzid" value="2002"><input id="cpi" value="3003"><input id="enc" value="enc0"><input id="openc" value=""><input id="heardut" value="s"><input id="t" value="1700000000000">"#,
            ),
            ("GET", "/mooc2-ans/mycourse/studentcourse") => MockResponse::html(
                r#"<div class="chapter_item" id="cur5001"><div class="clicktitle">第一章 测试</div><input class="knowledgeJobCount" value="1"></div>"#,
            ),
            ("GET", "/mycourse/studentstudy") => MockResponse::html("<html>study</html>"),
            ("GET", "/mooc-ans/knowledge/cards") => {
                if q.get("num").map(String::as_str).unwrap_or("0") == "0" {
                    MockResponse::html(format!("<html><script>var mArg = {};</script></html>", build_marg()))
                } else {
                    MockResponse::html("no more")
                }
            }
            ("GET", "/ananas/status/obj-1") => MockResponse::json(json!({"dtoken": "dtok-abc", "playTime": 0})),
            ("GET", p) if p.starts_with("/mooc-ans/multimedia/log/a/3003/") => {
                let isdrag = q.get("isdrag").map(String::as_str).unwrap_or("");
                MockResponse::json(json!({"isPassed": isdrag == "4"}))
            }
            _ => MockResponse::text("unexpected").status(404),
        }
    });
    let tmp = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(format!(
            "wangke-cx-engine-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
    let paths = Paths::from_root(&tmp);
    paths.ensure().unwrap();
    let mut account = AccountConfig::new(Platform::Chaoxing, "引擎测试", "_uid=123456; UID=123456");
    account.base_url = Some(server.base_url());
    let settings = Settings {
        heartbeat_interval_secs: Some(1),
        request_gap_ms: 0,
        ..Default::default()
    };
    let request = RunRequest { accounts: vec![AccountPlan { account: account.clone(), courses: vec![] }] };
    let handle = Engine::start(&paths, request.clone(), settings.clone());
    let mut events = Vec::new();
    let mut got_finished = false;
    loop {
        match handle.receiver().recv_timeout(Duration::from_secs(15)) {
            Ok(ev) => {
                let is_finished = matches!(ev, EngineEvent::RunFinished { .. });
                events.push(ev);
                if is_finished { got_finished = true; break; }
            }
            Err(_) => break,
        }
    }
    assert!(got_finished, "engine did not finish; events={events:?}");
    handle.join();
    let summary = events.iter().rev().find_map(|e| match e {
        EngineEvent::RunFinished { summary, .. } => Some(summary.clone()),
        _ => None,
    }).unwrap();
    assert_eq!(summary.completed, 1, "events={events:#?}");
    assert_eq!(summary.failed, 0);
    let persisted = wk_core::ProgressStore::open(&paths.progress_path);
    let video_key = persisted.entries_snapshot().keys().find(|k| k.contains("job-v-1")).cloned().expect("progress persisted");
    assert!(persisted.entries_snapshot()[&video_key].completed);
    assert!(persisted.entries_snapshot()[&video_key].played_secs >= 2);

    // 第二次：平台仍返回未完成，但本地记录已完成应跳过，不再耗时心跳。
    // 第二次 run 是全新账号会话：mock 也模拟新会话首次 /base 重新下发 cx_run cookie。
    base_calls_reset.store(0, Ordering::SeqCst);
    let handle2 = Engine::start(&paths, request, settings);
    let mut ev2 = Vec::new();
    loop {
        match handle2.receiver().recv_timeout(Duration::from_secs(10)) {
            Ok(ev) => {
                let f = matches!(ev, EngineEvent::RunFinished { .. });
                ev2.push(ev);
                if f { break; }
            }
            Err(_) => break,
        }
    }
    handle2.join();
    let sum2 = ev2.iter().rev().find_map(|e| match e {
        EngineEvent::RunFinished { summary, .. } => Some(summary.clone()),
        _ => None,
    }).expect("finished second run");
    assert_eq!(sum2.completed, 0);
    assert_eq!(sum2.skipped, 1, "local completed should be skipped; events={ev2:#?}");
    let _ = std::fs::remove_dir_all(&tmp);
}
