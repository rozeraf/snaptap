use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;
use std::{env, fs, io, thread};

use crate::web;

const BIN: &str = "/usr/local/bin/snaptap";
const UNIT_PATH: &str = "/etc/systemd/system/snaptap.service";
const DESKTOP_PATH: &str = "/usr/local/share/applications/snaptap.desktop";
const ICON_PATH: &str = "/usr/local/share/icons/hicolor/scalable/apps/snaptap.svg";

const UNIT: &str = "[Unit]
Description=SnapTap kernel-level snap tap
After=multi-user.target

[Service]
ExecStart=/usr/local/bin/snaptap
ExecReload=/bin/kill -HUP $MAINPID
# Not 'always': Kill in the web UI exits with 0 and must stay stopped.
Restart=on-failure
RestartSec=2

[Install]
WantedBy=multi-user.target
";

const DESKTOP: &str = "[Desktop Entry]
Type=Application
Name=SnapTap
Comment=Snap tap settings
Exec=/usr/local/bin/snaptap open
Icon=snaptap
Terminal=false
Categories=Settings;
";

fn is_root() -> bool {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() == 0 }
}

fn systemctl(args: &[&str]) -> io::Result<()> {
    let status = Command::new("systemctl").args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "systemctl {} failed",
            args.join(" ")
        )))
    }
}

fn remove(path: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn require_root(cmd: &str) -> bool {
    if !is_root() {
        eprintln!("Run with sudo: sudo snaptap {cmd}");
    }
    is_root()
}

pub fn install() -> ExitCode {
    if !require_root("install") {
        return ExitCode::FAILURE;
    }
    match try_install() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Install failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn try_install() -> io::Result<()> {
    let exe = env::current_exe()?;
    if exe != Path::new(BIN) {
        // Copy then rename: writing over a running binary fails with ETXTBSY.
        let tmp = format!("{BIN}.new");
        fs::copy(&exe, &tmp)?;
        fs::rename(&tmp, BIN)?;
    }
    fs::write(UNIT_PATH, UNIT)?;
    for (path, content) in [(DESKTOP_PATH, DESKTOP), (ICON_PATH, web::ICON)] {
        if let Some(dir) = Path::new(path).parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, content)?;
    }

    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "snaptap"])?;
    systemctl(&["restart", "snaptap"])?;
    println!("Installed {BIN} and enabled snaptap.service.");

    for _ in 0..30 {
        if TcpStream::connect(web::ADDR).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    open_browser();
    Ok(())
}

pub fn uninstall() -> ExitCode {
    if !require_root("uninstall") {
        return ExitCode::FAILURE;
    }
    let _ = systemctl(&["disable", "--now", "snaptap"]);
    let result = [UNIT_PATH, DESKTOP_PATH, ICON_PATH, BIN]
        .iter()
        .try_for_each(|p| remove(p))
        .and_then(|()| systemctl(&["daemon-reload"]));
    match result {
        Ok(()) => {
            println!(
                "Uninstalled. Config kept at {}.",
                crate::config::path().display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Uninstall failed: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn open() -> ExitCode {
    open_browser();
    ExitCode::SUCCESS
}

fn open_browser() {
    let url = web::url();
    println!("Web UI: {url}");
    match env::var("SUDO_USER") {
        // Root has no access to the user's graphical session; ask their systemd
        // user manager, which has the session environment, to open the browser.
        Ok(user) if is_root() => {
            let _ = Command::new("systemd-run")
                .args([
                    "--user",
                    "--machine",
                    &format!("{user}@"),
                    "--quiet",
                    "--collect",
                ])
                .args(["xdg-open", &url])
                .status();
        }
        // Spawn, not wait: xdg-open may block until a freshly started browser exits.
        _ => {
            let _ = Command::new("xdg-open").arg(&url).spawn();
        }
    }
}
