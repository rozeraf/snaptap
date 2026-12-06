#[cfg(target_os = "linux")]
mod config;
mod core;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod web;
#[cfg(windows)]
mod windows;

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    return linux::run();
    #[cfg(windows)]
    return windows::run();
}
