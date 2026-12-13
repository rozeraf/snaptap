use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;
use std::{env, fs, io, thread};

use super::access;
use crate::config::{self, Config};
use crate::web;

pub const BIN: &str = "/usr/local/bin/snaptap";
const UNIT_PATH: &str = "/etc/systemd/system/snaptap.service";
const TRAY_UNIT: &str = "snaptap-tray.service";
const TRAY_UNIT_PATH: &str = "/etc/systemd/user/snaptap-tray.service";
const DESKTOP_PATH: &str = "/usr/local/share/applications/snaptap.desktop";
const ICON_PATH: &str = "/usr/local/share/icons/hicolor/scalable/apps/snaptap.svg";

const DELETE_CONFIG: &str = "--delete-config";

const UNIT: &str = "[Unit]
Description=SnapTap kernel-level snap tap
After=multi-user.target

[Service]
ExecStart=/usr/local/bin/snaptap
ExecReload=/bin/kill -HUP $MAINPID
# Not 'always': Kill in the web UI exits with 0 and must stay stopped.
Restart=on-failure
RestartSec=2
RuntimeDirectory=snaptap
NoNewPrivileges=yes
ProtectSystem=yes
ProtectHome=yes
PrivateTmp=yes
RestrictAddressFamilies=AF_UNIX AF_INET
IPAddressDeny=any
IPAddressAllow=localhost

[Install]
WantedBy=multi-user.target
";

const TRAY: &str = "[Unit]
Description=snaptap tray icon
PartOf=graphical-session.target
After=graphical-session.target

[Service]
ExecStart=/usr/local/bin/snaptap tray
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
";

const DESKTOP: &str = "[Desktop Entry]
Type=Application
Name=SnapTap
Comment=Snap tap settings
Comment[ru]=Настройки snap tap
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

fn remove(path: &Path) -> io::Result<()> {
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

/// The daemon is the installed one; otherwise there is nothing to enable or uninstall.
fn is_installed() -> bool {
    env::current_exe().is_ok_and(|p| p == Path::new(BIN)) && Path::new(UNIT_PATH).exists()
}

fn is_enabled() -> bool {
    Command::new("systemctl")
        .args(["is-enabled", "--quiet", "snaptap"])
        .status()
        .is_ok_and(|s| s.success())
}

/// Whether snaptap starts at boot; None when it isn't installed.
pub fn autostart() -> Option<bool> {
    is_installed().then(is_enabled)
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    if !is_installed() {
        return Err("snaptap is not installed".to_owned());
    }
    systemctl(&[if on { "enable" } else { "disable" }, "snaptap"]).map_err(|e| e.to_string())
}

/// Starts the uninstaller outside our own service, which it stops.
pub fn spawn_uninstall(delete_config: bool) -> Result<(), String> {
    if !is_installed() {
        return Err("snaptap is not installed".to_owned());
    }
    let mut cmd = Command::new("systemd-run");
    cmd.args(["--quiet", "--collect", BIN, "uninstall"]);
    if delete_config {
        cmd.arg(DELETE_CONFIG);
    }
    match cmd.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("cannot start the uninstaller: systemd-run: {s}")),
        Err(e) => Err(format!("cannot start the uninstaller: {e}")),
    }
}

fn try_install() -> io::Result<()> {
    let update = Path::new(UNIT_PATH).exists();
    let exe = env::current_exe()?;
    if exe != Path::new(BIN) {
        // Copy then rename: writing over a running binary fails with ETXTBSY.
        let tmp = format!("{BIN}.new");
        fs::copy(&exe, &tmp)?;
        // The download may be writable for everyone, for example on an NTFS drive.
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
        fs::rename(&tmp, BIN)?;
    }
    for (path, content) in [
        (UNIT_PATH, UNIT),
        (TRAY_UNIT_PATH, TRAY),
        (DESKTOP_PATH, DESKTOP),
        (ICON_PATH, web::ICON),
    ] {
        if let Some(dir) = Path::new(path).parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, content)?;
    }

    systemctl(&["daemon-reload"])?;
    // An update keeps the user's choice.
    if !update {
        systemctl(&["enable", "snaptap"])?;
    }
    systemctl(&["restart", "snaptap"])?;
    println!("Installed {BIN} and started snaptap.service.");
    if let Err(e) = start_tray() {
        eprintln!("No tray icon: {e}");
    }

    wait_for_ui();
    // Root has no access to the user's graphical session; their systemd user manager
    // has the session environment.
    match env::var("SUDO_USER") {
        Ok(user) => open_as_unit(Some(&user)),
        Err(_) => println!("Web UI: {}", web::url()),
    }
    Ok(())
}

fn port_open() -> bool {
    TcpStream::connect(web::ADDR).is_ok()
}

fn wait_for_ui() {
    for _ in 0..30 {
        if access::token().is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// For all users from their next login, and now for the one who installs.
fn start_tray() -> io::Result<()> {
    systemctl(&["--global", "enable", TRAY_UNIT])?;
    if let Ok(user) = env::var("SUDO_USER") {
        let machine = format!("--machine={user}@");
        systemctl(&["--user", &machine, "daemon-reload"])?;
        // A running one notices the new binary by itself.
        systemctl(&["--user", &machine, "start", TRAY_UNIT])?;
    }
    Ok(())
}

pub fn uninstall(args: &[String]) -> ExitCode {
    let delete_config = match args {
        [] => false,
        [arg] if arg == DELETE_CONFIG => true,
        _ => {
            eprintln!("usage: snaptap uninstall [{DELETE_CONFIG}]");
            return ExitCode::FAILURE;
        }
    };
    if !require_root("uninstall") {
        return ExitCode::FAILURE;
    }
    let _ = systemctl(&["disable", "--now", "snaptap"]);
    let _ = systemctl(&["--global", "disable", TRAY_UNIT]);
    // Running tray icons quit once the binary is gone.
    let files = [UNIT_PATH, TRAY_UNIT_PATH, DESKTOP_PATH, ICON_PATH, BIN];
    let config = config::path();
    let result = files
        .iter()
        .try_for_each(|p| remove(Path::new(p)))
        .and_then(|()| systemctl(&["daemon-reload"]))
        .and_then(|()| {
            if delete_config {
                remove(&config)?;
                // Only if nothing else is in it.
                if let Some(dir) = config.parent() {
                    let _ = fs::remove_dir(dir);
                }
            }
            Ok(())
        });
    match result {
        Ok(()) => {
            if delete_config {
                println!("Uninstalled.");
            } else {
                println!("Uninstalled. Config kept at {}.", config.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Uninstall failed: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn open() -> ExitCode {
    if !port_open() && Path::new(UNIT_PATH).exists() {
        // Not root: the desktop asks for the password.
        if let Err(e) = systemctl(&["start", "snaptap"]) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        wait_for_ui();
    }
    println!("Web UI: {}", web::url());
    let (program, arg) = browser();
    // Spawn, not wait: a freshly started browser runs until it is closed.
    match Command::new(program).arg(arg).spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{program}: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn open_from_tray() {
    open_as_unit(None);
}

/// Chromium browsers that can show a page as an app window (--app).
const APP_BROWSERS: &[&str] = &[
    "chromium",
    "chromium-browser",
    "google-chrome-stable",
    "google-chrome",
    "brave",
    "brave-browser",
    "microsoft-edge-stable",
    "vivaldi-stable",
    "vivaldi",
];

/// The program to show the UI with and its argument: an app window, or the default
/// browser if the user prefers it or there is no Chromium.
fn browser() -> (&'static str, String) {
    let url = web::login_url(access::token);
    let path = env::var_os("PATH").unwrap_or_default();
    let found = APP_BROWSERS
        .iter()
        .find(|b| env::split_paths(&path).any(|dir| dir.join(b).is_file()));
    match found {
        Some(b) if Config::load(&config::path()).app_window => (b, format!("--app={url}")),
        _ => ("xdg-open", url),
    }
}

/// As a unit of its own in the user's session: the browser must outlive its starter.
fn open_as_unit(user: Option<&str>) {
    let mut cmd = Command::new("systemd-run");
    cmd.args(["--user", "--quiet", "--collect"]);
    if let Some(user) = user {
        cmd.arg(format!("--machine={user}@"));
    }
    let (program, arg) = browser();
    if let Err(e) = cmd.args([program, &arg]).status() {
        eprintln!("systemd-run: {e}");
    }
}
