// Shared with Windows, where nothing uses them until the hook lands (plan stage 3).
#[cfg_attr(windows, allow(dead_code))]
mod config;
mod core;
#[cfg_attr(windows, allow(dead_code))]
mod keys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg_attr(windows, allow(dead_code))]
mod web;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
const USAGE: &str = "usage: snaptap [install | uninstall | open]

  (no command)  run the daemon (web UI on http://127.0.0.1:7878)
  install       install to /usr/local/bin, enable the systemd service, open the UI (sudo)
  uninstall     stop and remove the service and binary, keep the config (sudo)
  open          open the web UI in the browser";

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    return match std::env::args().nth(1).as_deref() {
        None => linux::run(),
        Some("install") => linux::install::install(),
        Some("uninstall") => linux::install::uninstall(),
        Some("open") => linux::install::open(),
        Some("-h" | "--help") => {
            println!("{USAGE}");
            std::process::ExitCode::SUCCESS
        }
        Some(_) => {
            eprintln!("{USAGE}");
            std::process::ExitCode::FAILURE
        }
    };
    #[cfg(windows)]
    return windows::run();
}
