mod common;
use common::{start_mock, MockRequest, MockResponse};
use wk_core::http::HttpClient;
use wk_core::{AccountConfig, CoreError, Platform};

fn client(server_url: &str) -> HttpClient {
    let mut acc = AccountConfig::new(Platform::Chaoxing, "http-test", "init=zero");
    acc.base_url = Some(server_url.to_string());
    HttpClient::new(&acc, "").expect("http client")
}

#[test]
fn redirect_chain_merges_set_cookie_on_every_hop() {
    let server = start_mock(|req: &MockRequest| {
        let cookie = req.headers.get("cookie").cloned().unwrap_or_default();
        match req.path() {
            "/start" => MockResponse::text("").status(302)
                .header("Location", "/mid").header("Set-Cookie", "hop1=one; Path=/"),
            "/mid" => {
                assert!(cookie.contains("init=zero"), "initial cookie missing: {cookie}");
                assert!(cookie.contains("hop1=one"), "302 Set-Cookie lost before second hop: {cookie}");
                MockResponse::text("").status(302)
                    .header("Location", "final") // relative without leading slash
                    .header("Set-Cookie", "hop2=two; Path=/")
            }
            "/final" => {
                assert!(cookie.contains("hop1=one") && cookie.contains("hop2=two"), "hop cookies missing: {cookie}");
                MockResponse::text("ok").header("Set-Cookie", "hop2=updated; Path=/")
            }
            _ => MockResponse::text("unexpected").status(404),
        }
    });
    let http = client(&server.base_url());
    let resp = http.get("https://mooc1.chaoxing.com/start", &[]).expect("get");
    assert_eq!(resp.status, 200);
    assert!(resp.final_url.ends_with("/final"), "final_url={}", resp.final_url);
    assert_eq!(resp.text, "ok");
    assert_eq!(http.cookie("hop1").as_deref(), Some("one"));
    assert_eq!(http.cookie("hop2").as_deref(), Some("updated"), "final Set-Cookie must be merged too");
}

#[test]
fn redirect_method_rules_and_non_redirect_3xx() {
    let server = start_mock(|req: &MockRequest| match (req.method.as_str(), req.path()) {
        ("POST", "/r302") => MockResponse::text("").status(302).header("Location", "/echo-get"),
        ("GET", "/echo-get") => {
            assert!(req.body.is_empty(), "302 must drop body and switch to GET");
            MockResponse::text("get-ok")
        }
        ("POST", "/r303") => MockResponse::text("").status(303).header("Location", "/echo-get"),
        ("POST", "/r307") => MockResponse::text("").status(307).header("Location", "/echo-post307"),
        ("POST", "/echo-post307") => {
            assert_eq!(req.body, "a=1&b=2", "307 must preserve method/body");
            MockResponse::text("post307-ok")
        }
        ("POST", "/r308") => MockResponse::text("").status(308).header("Location", "https://mooc1.chaoxing.com/echo-post308"),
        ("POST", "/echo-post308") => {
            assert_eq!(req.body, "a=1&b=2", "308 must preserve method/body");
            MockResponse::text("post308-ok")
        }
        ("GET", "/notmod") => MockResponse::text("not modified body").status(304).header("Location", "/must-not-follow"),
        ("GET", "/must-not-follow") => MockResponse::text("should not be reached"),
        _ => MockResponse::text("unexpected").status(404),
    });
    let http = client(&server.base_url());
    let form = [("a", "1"), ("b", "2")];
    let r302 = http.post_form("https://mooc1.chaoxing.com/r302", &form, &[]).expect("302");
    assert_eq!(r302.text, "get-ok");
    let r303 = http.post_form("https://mooc1.chaoxing.com/r303", &form, &[]).expect("303");
    assert_eq!(r303.text, "get-ok");
    let r307 = http.post_form("https://mooc1.chaoxing.com/r307", &form, &[]).expect("307");
    assert_eq!(r307.text, "post307-ok");
    let r308 = http.post_form("https://mooc1.chaoxing.com/r308", &form, &[]).expect("308");
    assert_eq!(r308.text, "post308-ok");
    let r304 = http.get("https://mooc1.chaoxing.com/notmod", &[]).expect("304");
    assert_eq!(r304.status, 304);
    assert!(r304.final_url.ends_with("/notmod"));
}

#[test]
fn redirect_loop_is_an_explicit_error() {
    let server = start_mock(|_req: &MockRequest| {
        MockResponse::text("").status(302).header("Location", "/loop")
    });
    let http = client(&server.base_url());
    let err = http.get("https://mooc1.chaoxing.com/loop", &[]).unwrap_err();
    match err {
        CoreError::Network(m) => assert!(m.contains("重定向次数过多"), "msg={m}"),
        other => panic!("expected Network error, got {other:?}"),
    }
}

#[test]
fn public_limited_get_sends_no_cookies_and_caps_body() {
    let server = start_mock(|req: &MockRequest| {
        assert_eq!(req.path(), "/video.mp4");
        assert!(req.headers.get("cookie").is_none(), "public CDN probe must not send account cookies");
        assert_eq!(req.headers.get("range").map(String::as_str), Some("bytes=0-1048575"));
        MockResponse::bytes(vec![b'x'; 5000], "video/mp4")
    });
    let http = client(&server.base_url());
    let resp = http.get_public_limited("https://cdn.example.test/video.mp4", &[("Range", "bytes=0-1048575")], 100).expect("limited");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.bytes.len(), 100, "body must be truncated to max_bytes even if server ignores Range");
}
