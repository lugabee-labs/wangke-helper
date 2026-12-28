use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct MockRequest {
    pub method: String,
    pub target: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl MockRequest {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("/")
    }
    pub fn query(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Some((_, q)) = self.target.split_once('?') {
            for (k, v) in url::form_urlencoded::parse(q.as_bytes()) {
                map.insert(k.to_string(), v.to_string());
            }
        }
        map
    }
}

#[derive(Clone, Debug)]
pub struct MockResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

impl MockResponse {
    pub fn html(body: impl Into<String>) -> Self {
        Self { status: 200, content_type: "text/html; charset=utf-8".into(), body: body.into().into_bytes(), headers: Vec::new() }
    }
    pub fn json(value: serde_json::Value) -> Self {
        Self { status: 200, content_type: "application/json; charset=utf-8".into(), body: value.to_string().into_bytes(), headers: Vec::new() }
    }
    pub fn text(body: impl Into<String>) -> Self {
        Self { status: 200, content_type: "text/plain; charset=utf-8".into(), body: body.into().into_bytes(), headers: Vec::new() }
    }
    pub fn bytes(body: Vec<u8>, content_type: impl Into<String>) -> Self {
        Self { status: 200, content_type: content_type.into(), body, headers: Vec::new() }
    }
    pub fn status(mut self, status: u16) -> Self { self.status = status; self }
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

pub struct MockServer {
    pub addr: String,
    pub hits: Arc<Mutex<Vec<MockRequest>>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl MockServer {
    pub fn base_url(&self) -> String { format!("http://{}", self.addr) }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() { let _ = j.join(); }
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> Result<MockRequest, String> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| format!("set_timeout: {e}"))?;
    let clone = stream.try_clone().map_err(|e| format!("clone: {e}"))?;
    let mut reader = BufReader::new(clone);
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Ok(0) => return Err("eof-before-request-line".into()),
        Ok(_) => {}
        Err(e) => return Err(format!("read request line: {e}")),
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().ok_or("no method")?.to_string();
    let target = parts.next().ok_or("no target")?.to_string();
    let mut headers = HashMap::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("read header: {e}")),
        }
        let t = line.trim_end_matches(['\r', '\n']);
        if t.is_empty() { break; }
        if let Some((k, v)) = t.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers.get("content-length").and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut body).map_err(|e| format!("read body ({len} bytes): {e}"))?;
    }
    Ok(MockRequest { method, target, headers, body: String::from_utf8_lossy(&body).to_string() })
}

pub fn start_mock<F>(handler: F) -> MockServer
where
    F: Fn(&MockRequest) -> MockResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let hits: Arc<Mutex<Vec<MockRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let hits2 = hits.clone();
    let join = thread::spawn(move || {
        while !stop2.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let req = match read_request(&mut stream) {
                        Ok(r) => Some(r),
                        Err(e) => { eprintln!("MOCK READ ERROR: {e}"); None }
                    };
                    if let Some(req) = req {
                        hits2.lock().unwrap().push(req.clone());
                        let resp = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(&req))) {
                            Ok(r) => r,
                            Err(e) => {
                                let msg = if let Some(s) = e.downcast_ref::<&str>() { (*s).to_string() }
                                    else if let Some(s) = e.downcast_ref::<String>() { s.clone() }
                                    else { "unknown panic".to_string() };
                                eprintln!("MOCK HANDLER PANIC {} {}: {}", req.method, req.target, msg);
                                MockResponse::text(format!("mock handler panic: {msg}")).status(500)
                            }
                        };
                        let reason = match resp.status {
                            200 => "OK", 206 => "Partial Content", 301 => "Moved Permanently", 302 => "Found",
                            303 => "See Other", 304 => "Not Modified", 307 => "Temporary Redirect",
                            308 => "Permanent Redirect", 404 => "Not Found", 403 => "Forbidden",
                            202 => "Accepted", 500 => "Internal Server Error", _ => "Status",
                        };
                        let mut head = format!(
                            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                            resp.status, reason, resp.content_type, resp.body.len()
                        );
                        for (k, v) in &resp.headers {
                            head.push_str(&format!("{k}: {v}\r\n"));
                        }
                        head.push_str("\r\n");
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&resp.body);
                        let _ = stream.flush();
                        // Graceful close: send FIN, then drain until the client closes its side.
                        // Dropping the socket immediately on Windows can emit RST if the peer has
                        // not finished reading, which makes fast POST-heavy flows flaky.
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
                        let mut sink = [0u8; 64];
                        loop {
                            match stream.read(&mut sink) {
                                Ok(0) | Err(_) => break,
                                Ok(_) => continue,
                            }
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(3)),
                Err(_) => break,
            }
        }
    });
    MockServer { addr, hits, stop, join: Some(join) }
}
