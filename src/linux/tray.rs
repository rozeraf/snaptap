//! The tray icon: shows whether snap tap is on, with a small menu.
//!
//! The daemon runs as root outside any desktop session, so the icon is a process of its
//! own, started in each session by a systemd user unit. It talks to the daemon over HTTP
//! like the web UI does. Without a daemon there is no icon.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;
use std::{fs, thread};

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
use serde::Deserialize;
use serde_json::Value;

use super::install;
use crate::lang::Lang;
use crate::web;

const POLL: Duration = Duration::from_secs(1);
/// 48x48 ARGB, rendered from the SVG logos.
const SIZE: i32 = 48;
const ICON_ON: &[u8] = include_bytes!("../../assets/tray-on.argb");
const ICON_OFF: &[u8] = include_bytes!("../../assets/tray-off.argb");

struct Tray {
    enabled: bool,
    lang: Lang,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "snaptap".into()
    }

    fn title(&self) -> String {
        self.lang.tray_tip(self.enabled).into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.title(),
            ..Default::default()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ksni::Icon {
            width: SIZE,
            height: SIZE,
            data: if self.enabled { ICON_ON } else { ICON_OFF }.to_vec(),
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        install::open_from_tray();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: self.lang.pick("Open snaptap", "Открыть snaptap").into(),
                activate: Box::new(|_| install::open_from_tray()),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: self.lang.pick("Snap tap on", "Snap tap включён").into(),
                checked: self.enabled,
                activate: Box::new(|t: &mut Self| {
                    let action = if t.enabled { "disable" } else { "enable" };
                    if request("POST", &format!("/api/{action}")).is_ok() {
                        t.enabled = !t.enabled;
                    }
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: self.lang.pick("Stop snaptap", "Остановить snaptap").into(),
                activate: Box::new(|_| {
                    let _ = request("POST", "/api/kill");
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// HTTP/1.0, so the answer comes in one piece and ends with the connection.
fn request(method: &str, path: &str) -> io::Result<Value> {
    let mut s = TcpStream::connect(web::ADDR)?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    write!(
        s,
        "{method} {path} HTTP/1.0\r\nHost: {}\r\nContent-Length: 0\r\n\r\n",
        web::ADDR
    )?;
    let mut answer = String::new();
    s.read_to_string(&mut answer)?;
    let (_, body) = answer
        .split_once("\r\n\r\n")
        .ok_or_else(|| io::Error::other("not an HTTP answer"))?;
    serde_json::from_str(body).map_err(io::Error::other)
}

/// What the icon should show, or None if there should be none.
fn wanted() -> Option<Tray> {
    let state = request("GET", "/api/state").ok()?;
    // Absent means the default, which is on.
    let shown = state["config"]["tray"].as_bool().unwrap_or(true);
    let enabled = state["enabled"].as_bool()?;
    let lang = Lang::deserialize(&state["config"]["lang"]).unwrap_or_else(|_| Lang::system());
    shown.then_some(Tray { enabled, lang })
}

/// An update or uninstall replaced or removed our file. This way neither has to find
/// the tray processes of all users.
fn exe_is_gone() -> bool {
    fs::read_link("/proc/self/exe").is_ok_and(|p| p.to_string_lossy().ends_with(" (deleted)"))
}

pub fn run() -> ExitCode {
    let mut icon: Option<Handle<Tray>> = None;
    loop {
        if exe_is_gone() {
            if let Some(icon) = icon {
                icon.shutdown().wait();
            }
            if Path::new(install::BIN).exists() {
                let e = Command::new(install::BIN).arg("tray").exec();
                eprintln!("Cannot start the new version: {e}");
                return ExitCode::FAILURE;
            }
            return ExitCode::SUCCESS;
        }
        match (wanted(), &icon) {
            (Some(new), Some(icon)) => {
                icon.update(|t| *t = new);
            }
            // Fails while the desktop has no tray (yet); tried again at the next turn.
            (Some(new), None) => icon = new.spawn().ok(),
            (None, Some(shown)) => {
                shown.shutdown().wait();
                icon = None;
            }
            (None, None) => {}
        }
        thread::sleep(POLL);
    }
}
