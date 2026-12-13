use std::io::{self, Cursor, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::config::Config;
use crate::keys;
#[cfg(target_os = "linux")]
use crate::linux::{install, via};
#[cfg(windows)]
use crate::windows::install;

pub const ADDR: &str = "127.0.0.1:7878";
const MAX_BODY: u64 = 64 * 1024;
const INDEX: &str = include_str!("ui.html");
pub const ICON: &str = include_str!("../assets/snaptap.svg");
/// Lets browsers install the page as an app.
const MANIFEST: &str = r##"{
  "name": "snaptap",
  "start_url": "/",
  "display": "standalone",
  "background_color": "#0c0d10",
  "theme_color": "#0c0d10",
  "icons": [{ "src": "/icon.svg", "sizes": "any", "type": "image/svg+xml" }]
}"##;
/// SSE comment interval; also how soon a closed page frees its thread.
const LIVE_PING: Duration = Duration::from_secs(15);
/// How long a page may take to open: the browser may have to start first.
const CODE_LIFE: Duration = Duration::from_secs(300);
const MAX_CODES: usize = 16;

pub fn url() -> String {
    format!("http://{ADDR}/")
}

/// A request to the running snaptap. HTTP/1.0, so the answer comes in one piece and ends
/// with the connection.
pub fn call(method: &str, path: &str, token: &str) -> io::Result<Value> {
    let mut s = TcpStream::connect(ADDR)?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    write!(
        s,
        "{method} {path} HTTP/1.0\r\nHost: {ADDR}\r\nX-Token: {token}\r\nContent-Length: 0\r\n\r\n"
    )?;
    let mut answer = String::new();
    s.read_to_string(&mut answer)?;
    let (_, body) = answer
        .split_once("\r\n\r\n")
        .ok_or_else(|| io::Error::other("not an HTTP answer"))?;
    serde_json::from_str(body).map_err(io::Error::other)
}

/// The UI's address with a code that lets one page in. Not the token itself: other users
/// can see the browser's command line. Without access the page explains what to do.
pub fn login_url(token: impl Fn() -> io::Result<String>) -> String {
    let new_code = || {
        let answer = call("POST", "/api/code", &token()?)?;
        let code = answer["code"].as_str().map(str::to_owned);
        code.ok_or_else(|| io::Error::other("the token was not accepted"))
    };
    let mut tries = 0;
    loop {
        match new_code() {
            Ok(code) => return format!("{}#{code}", url()),
            // Just started: the port is open a moment before the token is there.
            Err(_) if tries < 20 => thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                eprintln!("No access to the settings: {e}");
                return url();
            }
        }
        tries += 1;
    }
}

fn random_hex() -> io::Result<String> {
    let mut buf = [0u8; 16];
    #[cfg(not(windows))]
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    #[cfg(windows)]
    crate::windows::random(&mut buf)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// One physical device (all its event nodes share vendor:product).
#[derive(Serialize, Clone, PartialEq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub nodes: Vec<String>,
    pub grabbed: bool,
    /// Has a QMK/VIA raw HID interface, so its keymap can be read.
    pub via: bool,
}

/// State shared between the input loop and the web server.
pub struct State {
    pub quit: bool,
    pub config: Config,
    pub config_rev: u64,
    pub devices: Vec<DeviceInfo>,
    /// Starts at logon; None when not installed.
    pub autostart: Option<bool>,
}

impl State {
    pub fn set_config(&mut self, config: Config) {
        self.config = config;
        self.config_rev += 1;
    }
}

/// Latest pressed-keys snapshot, streamed to the UI.
struct Live {
    seq: u64,
    json: String,
}

pub struct Shared {
    state: Mutex<State>,
    live: Mutex<Live>,
    live_changed: Condvar,
    /// The config file. Held while saving: the state lock must stay free then, as
    /// the input loop takes it.
    config_path: Mutex<PathBuf>,
    /// Needed for every request to the API: it shows what is typed, and we run as root or
    /// admin. New at each start, so a page posing as ours while we are stopped gets nothing.
    pub token: String,
    /// One-time codes that pages exchange for the token.
    codes: Mutex<Vec<(String, Instant)>>,
}

impl Shared {
    pub fn new(config: Config, config_path: PathBuf) -> io::Result<Self> {
        Ok(Self {
            token: random_hex()?,
            codes: Mutex::new(Vec::new()),
            state: Mutex::new(State {
                quit: false,
                config,
                config_rev: 0,
                devices: Vec::new(),
                autostart: None,
            }),
            live: Mutex::new(Live {
                seq: 0,
                json: live_json(&[], &[], None),
            }),
            live_changed: Condvar::new(),
            config_path: Mutex::new(config_path),
        })
    }

    fn new_code(&self) -> io::Result<String> {
        let code = random_hex()?;
        let mut codes = self.codes.lock().unwrap_or_else(PoisonError::into_inner);
        if codes.len() == MAX_CODES {
            codes.remove(0);
        }
        codes.push((code.clone(), Instant::now()));
        Ok(code)
    }

    fn use_code(&self, code: &str) -> bool {
        let mut codes = self.codes.lock().unwrap_or_else(PoisonError::into_inner);
        codes.retain(|(_, since)| since.elapsed() < CODE_LIFE);
        let found = codes.iter().position(|(c, _)| c == code);
        found.map(|i| codes.remove(i)).is_some()
    }

    /// Changes the config and saves it. Nothing changes if saving fails.
    fn update(&self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let path = self
            .config_path
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut config = self.lock().config.clone();
        change(&mut config);
        config
            .save(&path)
            .map_err(|e| format!("cannot save {}: {e}", path.display()))?;
        self.lock().set_config(config);
        Ok(())
    }

    /// Switches snap tap, remembered across restarts. Works even if saving fails.
    pub fn set_enabled(&self, on: bool) {
        if let Err(e) = self.update(|c| c.enabled = on) {
            eprintln!("On/off state not remembered: {e}");
            self.lock().config.enabled = on;
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `held`: physically held keys; `output`: keys down on the virtual keyboard;
    /// `source`: device and key of the latest key press, if any.
    pub fn set_live(&self, held: &[u16], output: &[u16], source: Option<(&str, u16)>) {
        let json = live_json(held, output, source);
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.seq += 1;
        live.json = json;
        drop(live);
        self.live_changed.notify_all();
    }

    /// Waits until the snapshot differs from `seen`; None on timeout.
    fn wait_live(&self, seen: u64, timeout: Duration) -> Option<(u64, String)> {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        let (live, _) = self
            .live_changed
            .wait_timeout_while(live, timeout, |l| l.seq == seen)
            .unwrap_or_else(PoisonError::into_inner);
        (live.seq != seen).then(|| (live.seq, live.json.clone()))
    }
}

fn live_json(held: &[u16], output: &[u16], source: Option<(&str, u16)>) -> String {
    let names =
        |codes: &[u16]| -> Vec<&str> { codes.iter().filter_map(|&c| keys::name(c)).collect() };
    json!({
        "held": names(held),
        "output": names(output),
        "source": source.map(|(s, _)| s),
        "key": source.and_then(|(_, c)| keys::name(c)),
    })
    .to_string()
}

/// Returns false if the port could not be opened.
pub fn spawn(shared: Arc<Shared>) -> bool {
    match TcpListener::bind(ADDR) {
        Ok(listener) => {
            thread::spawn(move || keep_serving(&listener, &shared));
            true
        }
        Err(e) => {
            eprintln!("Web UI disabled: cannot listen on {ADDR}: {e}");
            false
        }
    }
}

/// tiny_http gives up when it can't accept a connection, for example with too many open.
/// The port stays ours meanwhile: whoever got it would be sent our token.
fn keep_serving(listener: &TcpListener, shared: &Arc<Shared>) {
    loop {
        let server = listener
            .try_clone()
            .map_err(Into::into)
            .and_then(|l| Server::from_listener(l, None));
        if let Ok(server) = server {
            serve(&server, shared);
            eprintln!("Web UI stopped answering, starting it again.");
        }
        thread::sleep(Duration::from_secs(1));
    }
}

enum Outcome {
    Respond(Resp),
    /// Respond, then quit the daemon.
    Kill(Resp),
    /// Hand the connection to a server-sent events stream.
    Live,
}

fn serve(server: &Server, shared: &Arc<Shared>) {
    let port = server.server_addr().to_ip().map_or(0, |a| a.port());
    let hosts = Arc::new([format!("127.0.0.1:{port}"), format!("localhost:{port}")]);
    // tiny_http's accepting thread may die without telling us, so ask it after a while.
    let mut probe = None;
    loop {
        let patience = if probe.is_some() { 5 } else { 30 };
        match server.recv_timeout(Duration::from_secs(patience)) {
            Ok(Some(req)) => {
                probe = None;
                let (shared, hosts) = (Arc::clone(shared), Arc::clone(&hosts));
                // A thread each: a client that stalls while sending must not block the others.
                let _ = thread::Builder::new().spawn(move || answer(req, &shared, &*hosts));
            }
            Ok(None) if probe.is_none() => match send_probe(port) {
                Ok(s) => probe = Some(s),
                Err(_) => return,
            },
            Ok(None) | Err(_) => return,
        }
    }
}

fn send_probe(port: u16) -> io::Result<TcpStream> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    write!(
        s,
        "GET /icon.svg HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n"
    )?;
    Ok(s)
}

fn answer(mut req: Request, shared: &Shared, hosts: &[String]) {
    match handle(&mut req, shared, hosts) {
        Outcome::Respond(resp) => {
            let _ = req.respond(resp);
        }
        Outcome::Kill(resp) => {
            let _ = req.respond(resp);
            // Set after responding so the UI gets its answer before the process exits.
            shared.lock().quit = true;
        }
        Outcome::Live => stream_live(req, shared),
    }
}

fn stream_live(req: Request, shared: &Shared) {
    let mut w = req.into_writer();
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n";
    if w.write_all(head.as_bytes())
        .and_then(|()| w.flush())
        .is_err()
    {
        return;
    }
    let mut seen = u64::MAX;
    loop {
        let msg = match shared.wait_live(seen, LIVE_PING) {
            Some((seq, json)) => {
                seen = seq;
                format!("data: {json}\n\n")
            }
            None => ": ping\n\n".to_owned(),
        };
        // A write error means the page went away.
        if w.write_all(msg.as_bytes())
            .and_then(|()| w.flush())
            .is_err()
        {
            return;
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
    // Only Linux can leave single devices out; a Windows keyboard hook can't tell devices apart.
    let per_device = cfg!(target_os = "linux");
    json!({ "enabled": s.config.enabled, "devices": s.devices, "config": s.config,
        "per_device": per_device, "os": std::env::consts::OS, "autostart": s.autostart })
}

fn header(req: &Request, name: &str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_owned())
}

fn handle(req: &mut Request, shared: &Shared, hosts: &[String]) -> Outcome {
    // The daemon runs as root: reject DNS-rebinding (foreign Host) and
    // cross-site requests (foreign Origin) from pages open in the browser.
    if !header(req, "Host").is_some_and(|h| hosts.contains(&h)) {
        return Outcome::Respond(error(403, "unexpected Host header"));
    }
    let method = req.method().clone();
    if method != Method::Get
        && header(req, "Origin").is_some_and(|o| !hosts.iter().any(|h| o == format!("http://{h}")))
    {
        return Outcome::Respond(error(403, "cross-origin request rejected"));
    }

    let full = req.url().to_owned();
    let (url, query) = full.split_once('?').unwrap_or((&full, ""));
    if url.starts_with("/api/") && url != "/api/login" {
        // EventSource can't send headers.
        let token = match url {
            "/api/live" => query.strip_prefix("token=").map(str::to_owned),
            _ => header(req, "X-Token"),
        };
        if token.as_deref() != Some(&shared.token) {
            return Outcome::Respond(error(401, "open snaptap from its tray icon or the menu"));
        }
    }
    Outcome::Respond(match (method, url) {
        (Method::Get, "/") => {
            let mut r = respond(200, "text/html; charset=utf-8", INDEX);
            if let Ok(h) = Header::from_bytes("Content-Security-Policy", "frame-ancestors 'none'") {
                r.add_header(h);
            }
            r
        }
        (Method::Get, "/manifest.json") => respond(200, "application/manifest+json", MANIFEST),
        (Method::Get, "/icon.svg") => respond(200, "image/svg+xml", ICON),
        (Method::Get, "/api/state") => json_resp(200, &state_json(&shared.lock())),
        (Method::Get, "/api/live") => return Outcome::Live,
        (Method::Post, "/api/code") => match shared.new_code() {
            Ok(code) => json_resp(200, &json!({ "code": code })),
            Err(e) => error(500, &e.to_string()),
        },
        (Method::Post, "/api/login") => {
            if shared.use_code(query) {
                json_resp(200, &json!({ "token": shared.token }))
            } else {
                error(401, "this link was used already or is too old")
            }
        }
        (Method::Get, "/api/keys") => {
            let keys: Vec<Value> = keys::KEYS
                .iter()
                .map(|(name, _, label)| json!({ "name": name, "label": label }))
                .collect();
            json_resp(200, &Value::from(keys))
        }
        #[cfg(target_os = "linux")]
        (Method::Get, "/api/via/keymap") => via_keymap(query),
        (Method::Put, "/api/config") => put_config(req, shared),
        (Method::Post, "/api/enable") => set_enabled(shared, true),
        (Method::Post, "/api/disable") => set_enabled(shared, false),
        (Method::Post, "/api/autostart/on") => set_autostart(shared, true),
        (Method::Post, "/api/autostart/off") => set_autostart(shared, false),
        (Method::Post, "/api/uninstall") => {
            match install::spawn_uninstall(query == "config=delete") {
                Ok(()) => json_resp(200, &json!({ "ok": true })),
                Err(e) => error(500, &e),
            }
        }
        (Method::Post, "/api/kill") => {
            return Outcome::Kill(json_resp(200, &json!({ "ok": true })));
        }
        _ => error(404, "not found"),
    })
}

/// `id=vendor:product&rows=N&cols=M` -> layer 0 key names by matrix position.
#[cfg(target_os = "linux")]
fn via_keymap(query: &str) -> Resp {
    let param = |name: &str| {
        query
            .split('&')
            .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
    };
    let size = |name| {
        param(name)
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| (1..=via::MAX_MATRIX).contains(n))
    };
    let (Some(id), Some(rows), Some(cols)) = (param("id"), size("rows"), size("cols")) else {
        return error(400, "expected id=vendor:product&rows=N&cols=M (1..=32)");
    };
    if !crate::config::is_device_id(id) {
        return error(400, "invalid device id");
    }
    match via::read_keymap(id, rows, cols) {
        Ok(keys) => json_resp(200, &json!({ "keys": keys })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => error(404, &e.to_string()),
        Err(e) => error(502, &format!("reading the keymap failed: {e}")),
    }
}

fn set_autostart(shared: &Shared, on: bool) -> Resp {
    if let Err(e) = install::set_autostart(on) {
        return error(500, &format!("cannot change autostart: {e}"));
    }
    let mut s = shared.lock();
    s.autostart = Some(on);
    json_resp(200, &state_json(&s))
}

fn set_enabled(shared: &Shared, enabled: bool) -> Resp {
    shared.set_enabled(enabled);
    json_resp(200, &state_json(&shared.lock()))
}

fn put_config(req: &mut Request, shared: &Shared) -> Resp {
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
    // The switch has its own requests; a page with an older copy must not flip it back.
    let saved = shared.update(|c| {
        *c = Config {
            enabled: c.enabled,
            ..config
        }
    });
    if let Err(e) = saved {
        return error(500, &e);
    }
    json_resp(200, &state_json(&shared.lock()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::{env, fs};

    struct Fixture {
        port: u16,
        shared: Arc<Shared>,
        path: PathBuf,
    }

    fn start(name: &str) -> Fixture {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let path = env::temp_dir().join(format!("snaptap-web-{}-{name}.json", std::process::id()));
        let shared = Arc::new(Shared::new(Config::default(), path.clone()).unwrap());
        let s = shared.clone();
        thread::spawn(move || keep_serving(&listener, &s));
        Fixture { port, shared, path }
    }

    fn send(
        f: &Fixture,
        method: &str,
        path: &str,
        host: Option<&str>,
        extra: &str,
        body: &str,
    ) -> TcpStream {
        let mut s = TcpStream::connect(("127.0.0.1", f.port)).unwrap();
        let host = host.map_or_else(|| format!("127.0.0.1:{}", f.port), str::to_owned);
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nX-Token: {}\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n{body}",
            f.shared.token,
            body.len()
        )
        .unwrap();
        s
    }

    fn request(
        f: &Fixture,
        method: &str,
        path: &str,
        host: Option<&str>,
        extra: &str,
        body: &str,
    ) -> (u16, String) {
        let mut out = Vec::new();
        send(f, method, path, host, extra, body)
            .read_to_end(&mut out)
            .unwrap();
        // Chunks may end in the middle of a character.
        let out = String::from_utf8_lossy(&out);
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
        assert!(body.contains("<title>snaptap</title>"));
        assert!(serde_json::from_str::<Value>(MANIFEST).is_ok());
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
        assert_eq!(
            request(&f, "GET", "/api/live", Some("evil.com"), "", "").0,
            403
        );
        let evil = "Origin: http://evil.com\r\n";
        assert_eq!(request(&f, "POST", "/api/disable", None, evil, "").0, 403);
        assert!(f.shared.lock().config.enabled);
        let ours = format!("Origin: http://127.0.0.1:{}\r\n", f.port);
        assert_eq!(request(&f, "POST", "/api/disable", None, &ours, "").0, 200);
        assert!(!f.shared.lock().config.enabled);
        fs::remove_file(&f.path).unwrap();
    }

    #[test]
    fn api_needs_the_token() {
        let f = start("token");
        let raw = |req: &str| {
            let mut s = TcpStream::connect(("127.0.0.1", f.port)).unwrap();
            write!(
                s,
                "{req} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nContent-Length: 0\r\n\r\n",
                f.port
            )
            .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        for req in [
            "GET /api/state",
            "GET /api/live",
            "GET /api/live?token=",
            "GET /api/live?token=0",
            "POST /api/code",
            "POST /api/disable",
            "POST /api/kill",
            "POST /api/uninstall",
            "POST /api/login",
            "POST /api/login?0",
        ] {
            assert_eq!(&raw(req)[9..12], "401", "{req}");
        }
        assert!(raw("GET /").contains("<title>"));

        let (_, body) = request(&f, "POST", "/api/code", None, "", "");
        let code = serde_json::from_str::<Value>(&body).unwrap()["code"].clone();
        let login = format!("POST /api/login?{}", code.as_str().unwrap());
        assert!(raw(&login).contains(&f.shared.token));
        assert_eq!(&raw(&login)[9..12], "401", "a code works once");
    }

    #[test]
    fn stalled_client_does_not_block_others() {
        let f = start("stall");
        let mut s = TcpStream::connect(("127.0.0.1", f.port)).unwrap();
        write!(
            s,
            "PUT /api/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Token: {}\r\nContent-Length: 5000\r\n\r\n{{",
            f.port, f.shared.token
        )
        .unwrap();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(request(&f, "GET", "/api/state", None, "", "").0, 200);
    }

    #[test]
    fn on_off_is_remembered() {
        let f = start("onoff");
        let page = r#"{"pairs":[]}"#;
        assert_eq!(request(&f, "POST", "/api/disable", None, "", "").0, 200);
        assert!(!Config::load(&f.path).enabled);
        // A page that still thinks it is on saves something else.
        assert_eq!(request(&f, "PUT", "/api/config", None, "", page).0, 200);
        assert!(!Config::load(&f.path).enabled);
        assert_eq!(request(&f, "POST", "/api/enable", None, "", "").0, 200);
        assert!(Config::load(&f.path).enabled);
        fs::remove_file(&f.path).unwrap();
    }

    #[test]
    fn config_is_validated_saved_and_applied() {
        let f = start("cfg");
        let bad = r#"{"pairs":[{"a":"KEY_A","b":"KEY_A"}]}"#;
        assert_eq!(request(&f, "PUT", "/api/config", None, "", bad).0, 400);
        assert_eq!(f.shared.lock().config_rev, 0);

        let good =
            r#"{"pairs":[{"a":"KEY_Q","b":"KEY_E","label":" Lean "}],"ignore":["1d57:fa60"]}"#;
        assert_eq!(request(&f, "PUT", "/api/config", None, "", good).0, 200);
        let s = f.shared.lock();
        assert_eq!(s.config_rev, 1);
        assert_eq!(s.config.pairs[0].label.as_deref(), Some("Lean"));
        assert_eq!(s.config.ignore, ["1d57:fa60"]);
        assert_eq!(Config::load(&f.path), s.config);
        drop(s);
        fs::remove_file(&f.path).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn via_keymap_validates_query() {
        let f = start("via");
        assert_eq!(request(&f, "GET", "/api/via/keymap", None, "", "").0, 400);
        assert_eq!(
            request(
                &f,
                "GET",
                "/api/via/keymap?id=nope&rows=5&cols=15",
                None,
                "",
                ""
            )
            .0,
            400
        );
        assert_eq!(
            request(
                &f,
                "GET",
                "/api/via/keymap?id=0000:0000&rows=99&cols=15",
                None,
                "",
                ""
            )
            .0,
            400
        );
        assert_eq!(
            request(
                &f,
                "GET",
                "/api/via/keymap?id=0000:0000&rows=5&cols=15",
                None,
                "",
                ""
            )
            .0,
            404
        );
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

    #[test]
    fn live_streams_pressed_keys() {
        let f = start("live");
        let mut r = BufReader::new(send(
            &f,
            "GET",
            &format!("/api/live?token={}", f.shared.token),
            None,
            "",
            "",
        ));
        let mut next_data = || loop {
            let mut line = String::new();
            assert!(r.read_line(&mut line).unwrap() > 0, "stream closed");
            if let Some(d) = line.strip_prefix("data: ") {
                return d.trim().to_owned();
            }
        };
        assert!(next_data().contains("\"held\":[]"));
        f.shared
            .set_live(&[30, 32], &[32], Some(("/dev/input/event3", 32)));
        let d = next_data();
        assert!(d.contains("\"held\":[\"KEY_A\",\"KEY_D\"]"), "{d}");
        assert!(d.contains("\"output\":[\"KEY_D\"]"), "{d}");
        assert!(d.contains("\"source\":\"/dev/input/event3\""), "{d}");
        assert!(d.contains("\"key\":\"KEY_D\""), "{d}");
    }
}
