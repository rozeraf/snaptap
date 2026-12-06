use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use serde::Serialize;
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::config::Config;
use crate::keys;

pub const ADDR: &str = "127.0.0.1:7878";
const MAX_BODY: u64 = 64 * 1024;
const INDEX: &str = include_str!("ui.html");

pub fn url() -> String {
    format!("http://{ADDR}/")
}

#[derive(Serialize, Clone, PartialEq)]
pub struct DeviceInfo {
    pub path: String,
    pub name: String,
}

/// State shared between the input loop and the web server.
pub struct State {
    pub enabled: bool,
    pub quit: bool,
    pub config: Config,
    pub config_rev: u64,
    pub devices: Vec<DeviceInfo>,
}

impl State {
    pub fn set_config(&mut self, config: Config) {
        self.config = config;
        self.config_rev += 1;
    }
}

pub struct Shared(Mutex<State>);

impl Shared {
    pub fn new(config: Config) -> Self {
        Self(Mutex::new(State {
            enabled: true,
            quit: false,
            config,
            config_rev: 0,
            devices: Vec::new(),
        }))
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn spawn(shared: Arc<Shared>, config_path: PathBuf) {
    match Server::http(ADDR) {
        Ok(server) => {
            thread::spawn(move || serve(&server, &shared, &config_path));
        }
        Err(e) => eprintln!("Web UI disabled: cannot listen on {ADDR}: {e}"),
    }
}

fn serve(server: &Server, shared: &Shared, config_path: &Path) {
    let port = server.server_addr().to_ip().map_or(0, |a| a.port());
    let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    for mut req in server.incoming_requests() {
        let (resp, kill) = handle(&mut req, shared, config_path, &hosts);
        let _ = req.respond(resp);
        // Set after responding so the UI gets its answer before the process exits.
        if kill {
            shared.lock().quit = true;
        }
    }
}

type Resp = Response<Cursor<Vec<u8>>>;

fn respond(code: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Resp {
    let mut r = Response::from_data(body.into()).with_status_code(code);
    if let Ok(h) = Header::from_bytes("Content-Type", content_type) {
        r.add_header(h);
    }
    r
}

fn json_resp(code: u16, v: &Value) -> Resp {
    respond(code, "application/json", v.to_string())
}

fn error(code: u16, msg: &str) -> Resp {
    json_resp(code, &json!({ "error": msg }))
}

fn state_json(s: &State) -> Value {
    json!({ "enabled": s.enabled, "devices": s.devices, "config": s.config })
}

fn header(req: &Request, name: &str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_owned())
}

fn handle(
    req: &mut Request,
    shared: &Shared,
    config_path: &Path,
    hosts: &[String],
) -> (Resp, bool) {
    // The daemon runs as root: reject DNS-rebinding (foreign Host) and
    // cross-site requests (foreign Origin) from pages open in the browser.
    if !header(req, "Host").is_some_and(|h| hosts.contains(&h)) {
        return (error(403, "unexpected Host header"), false);
    }
    let method = req.method().clone();
    if method != Method::Get
        && header(req, "Origin").is_some_and(|o| !hosts.iter().any(|h| o == format!("http://{h}")))
    {
        return (error(403, "cross-origin request rejected"), false);
    }

    let url = req.url().split('?').next().unwrap_or_default().to_owned();
    let resp = match (method, url.as_str()) {
        (Method::Get, "/") => {
            let mut r = respond(200, "text/html; charset=utf-8", INDEX);
            if let Ok(h) = Header::from_bytes("Content-Security-Policy", "frame-ancestors 'none'") {
                r.add_header(h);
            }
            r
        }
        (Method::Get, "/api/state") => json_resp(200, &state_json(&shared.lock())),
        (Method::Get, "/api/keys") => {
            let keys: Vec<Value> = keys::KEYS
                .iter()
                .map(|(name, _, label)| json!({ "name": name, "label": label }))
                .collect();
            json_resp(200, &Value::from(keys))
        }
        (Method::Put, "/api/config") => put_config(req, shared, config_path),
        (Method::Post, "/api/enable") => set_enabled(shared, true),
        (Method::Post, "/api/disable") => set_enabled(shared, false),
        (Method::Post, "/api/kill") => return (json_resp(200, &json!({ "ok": true })), true),
        _ => error(404, "not found"),
    };
    (resp, false)
}

fn set_enabled(shared: &Shared, enabled: bool) -> Resp {
    let mut s = shared.lock();
    s.enabled = enabled;
    json_resp(200, &state_json(&s))
}

fn put_config(req: &mut Request, shared: &Shared, config_path: &Path) -> Resp {
    let mut body = String::new();
    if let Err(e) = req.as_reader().take(MAX_BODY + 1).read_to_string(&mut body) {
        return error(400, &format!("cannot read body: {e}"));
    }
    if body.len() as u64 > MAX_BODY {
        return error(413, "config is too large");
    }
    let config = match serde_json::from_str::<Config>(&body)
        .map_err(|e| format!("invalid config: {e}"))
        .and_then(Config::validated)
    {
        Ok(c) => c,
        Err(e) => return error(400, &e),
    };
    if let Err(e) = config.save(config_path) {
        return error(500, &format!("cannot save {}: {e}", config_path.display()));
    }
    let mut s = shared.lock();
    s.set_config(config);
    json_resp(200, &state_json(&s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpStream;
    use std::time::Duration;
    use std::{env, fs};

    struct Fixture {
        port: u16,
        shared: Arc<Shared>,
        path: PathBuf,
    }

    fn start(name: &str) -> Fixture {
        let server = Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let shared = Arc::new(Shared::new(Config::default()));
        let path = env::temp_dir().join(format!("snaptap-web-{}-{name}.json", std::process::id()));
        let (s, p) = (shared.clone(), path.clone());
        thread::spawn(move || serve(&server, &s, &p));
        Fixture { port, shared, path }
    }

    fn request(
        f: &Fixture,
        method: &str,
        path: &str,
        host: Option<&str>,
        extra: &str,
        body: &str,
    ) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", f.port)).unwrap();
        let host = host.map_or_else(|| format!("127.0.0.1:{}", f.port), str::to_owned);
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let code = out[9..12].parse().unwrap();
        let body = out
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_owned())
            .unwrap_or_default();
        (code, body)
    }

    #[test]
    fn serves_ui_and_state() {
        let f = start("ui");
        let (code, body) = request(&f, "GET", "/", None, "", "");
        assert_eq!(code, 200);
        assert!(body.contains("<title>SnapTap</title>"));
        let (code, body) = request(&f, "GET", "/api/state", None, "", "");
        assert_eq!(code, 200);
        assert!(body.contains("\"enabled\":true"));
        let (code, body) = request(&f, "GET", "/api/keys", None, "", "");
        assert_eq!(code, 200);
        assert!(body.contains("KEY_A"));
    }

    #[test]
    fn rejects_foreign_host_and_origin() {
        let f = start("sec");
        assert_eq!(
            request(&f, "GET", "/api/state", Some("evil.com"), "", "").0,
            403
        );
        let evil = "Origin: http://evil.com\r\n";
        assert_eq!(request(&f, "POST", "/api/disable", None, evil, "").0, 403);
        assert!(f.shared.lock().enabled);
        let ours = format!("Origin: http://127.0.0.1:{}\r\n", f.port);
        assert_eq!(request(&f, "POST", "/api/disable", None, &ours, "").0, 200);
        assert!(!f.shared.lock().enabled);
    }

    #[test]
    fn config_is_validated_saved_and_applied() {
        let f = start("cfg");
        let bad = r#"{"pairs":[{"a":"KEY_A","b":"KEY_A"}]}"#;
        assert_eq!(request(&f, "PUT", "/api/config", None, "", bad).0, 400);
        assert_eq!(f.shared.lock().config_rev, 0);

        let good = r#"{"pairs":[{"a":"KEY_Q","b":"KEY_E","label":" Lean "}]}"#;
        assert_eq!(request(&f, "PUT", "/api/config", None, "", good).0, 200);
        let s = f.shared.lock();
        assert_eq!(s.config_rev, 1);
        assert_eq!(s.config.pairs[0].label.as_deref(), Some("Lean"));
        assert_eq!(Config::load(&f.path), s.config);
        drop(s);
        fs::remove_file(&f.path).unwrap();
    }

    #[test]
    fn kill_sets_quit_after_response() {
        let f = start("kill");
        assert_eq!(request(&f, "POST", "/api/kill", None, "", "").0, 200);
        for _ in 0..50 {
            if f.shared.lock().quit {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("quit was not set");
    }
}
