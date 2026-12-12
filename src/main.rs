// No console window when started from Explorer or the scheduled task.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod core;
mod keys;
mod lang;
#[cfg(target_os = "linux")]
mod linux;
mod web;
// Its pure key logic is tested on every platform.
#[cfg(any(windows, test))]
mod windows;

#[cfg(target_os = "linux")]
const USAGE: &str = "usage: snaptap [install | uninstall | open | tray]

  (no command)  run the daemon (web UI on http://127.0.0.1:7878)
  install       install to /usr/local/bin, enable the systemd service, open the UI (sudo)
  uninstall     stop and remove the service and binary, keep the config (sudo)
                --delete-config to delete it too
  open          start snaptap if needed and open the web UI
  tray          show the tray icon (started with the desktop session)";

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    return match args.first().map(String::as_str) {
        None => linux::run(),
        Some("install") => linux::install::install(),
        Some("uninstall") => linux::install::uninstall(&args[1..]),
        Some("open") => linux::install::open(),
        Some("tray") => linux::tray::run(),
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
    return windows::main();
}
