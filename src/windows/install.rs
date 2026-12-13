//! Commands and the self-installing exe.
//!
//! Double-clicking the downloaded exe offers to install it: copy to Program Files,
//! a scheduled task that starts it at logon with the highest available rights
//! (so the hook also sees elevated windows), a Start menu shortcut and an entry in
//! "Installed apps". Without a console, output goes to a log file next to the config.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::TcpStream;
use std::os::windows::io::IntoRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{env, io, mem, ptr, thread};

use super::ffi::*;
use super::window::{self, Opening};
use super::{data, hook, setup};
use crate::config::{self, Config};
use crate::lang::Lang;
use crate::web;

const USAGE: &str = "usage: snaptap [install | uninstall | open | run]

  (no command)  installed: open the web UI; otherwise show the installer
  install       install or update snaptap (asks for admin rights)
                --[no-]autostart, --[no-]desktop (desktop shortcut)
  uninstall     stop and remove snaptap, keep the settings
                --delete-config to delete them too
  open          start snaptap if needed and open the web UI
  run           run in the foreground (web UI on http://127.0.0.1:7878)";

const TASK: &str = "snaptap";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\snaptap";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const LOG_MAX: u64 = 1 << 20;

/// Whether we print to a terminal; otherwise errors go to message boxes.
static CONSOLE: AtomicBool = AtomicBool::new(false);

pub fn main() -> ExitCode {
    // SAFETY: plain call. Later DLLs come from System32, not from next to our exe.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    // SAFETY: plain call; fails when not started from a terminal.
    CONSOLE.store(
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0,
        Ordering::Relaxed,
    );
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None if is_installed() => open(),
        None if console() => return daemon(false),
        None => {
            if setup::show(&Options::current()) {
                return daemon(true);
            }
            Ok(())
        }
        Some("run") => return daemon(false),
        Some("install") => Options::parse(&args[1..]).and_then(|o| install(&o)),
        Some("uninstall") => uninstall(&args[1..]),
        Some("open") => open(),
        // Not in the usage: set_autostart() starts it with admin rights.
        Some("autostart") => match &args[1..] {
            [state, user] if state == "on" => change_autostart(true, user),
            [state, user] if state == "off" => change_autostart(false, user),
            _ => Err(USAGE.to_owned()),
        },
        Some("-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(_) => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            report(&e, true);
            ExitCode::FAILURE
        }
    }
}

fn console() -> bool {
    CONSOLE.load(Ordering::Relaxed)
}

fn daemon(interactive: bool) -> ExitCode {
    data::set_daemon();
    if is_admin()
        && let Err(e) = data::protect(&current_user(), false)
    {
        report(&e, true);
        return ExitCode::FAILURE;
    }
    if !console() {
        log_to_file();
    }
    hook::run(interactive)
}

/// Sends stdout and stderr to snaptap.log next to the config.
fn log_to_file() {
    let path = config::path().with_file_name("snaptap.log");
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX) {
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(&path) {
        let h = f.into_raw_handle() as Handle;
        // SAFETY: h stays open for the life of the process; std reads the handles on each write.
        unsafe {
            SetStdHandle(STD_OUTPUT_HANDLE, h);
            SetStdHandle(STD_ERROR_HANDLE, h);
        }
    }
}

pub fn report(msg: &str, error: bool) {
    if msg.is_empty() {
        return;
    }
    if console() {
        if error {
            eprintln!("{msg}");
        } else {
            println!("{msg}");
        }
        return;
    }
    let icon = if error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    let (text, caption) = (wide(msg), wide("snaptap"));
    // SAFETY: both strings outlive the call.
    unsafe { MessageBoxW(0, text.as_ptr(), caption.as_ptr(), icon) };
}

/// What the installer window and the command line can choose.
pub struct Options {
    pub autostart: bool,
    pub desktop: bool,
    /// Set by the non-elevated parent: the account to run snaptap for.
    pub user: Option<String>,
}

impl Options {
    /// The existing installation's choices, or the defaults.
    fn current() -> Self {
        Self {
            autostart: !is_present() || task_autostart().unwrap_or(true),
            desktop: desktop_shortcut().is_file(),
            user: None,
        }
    }

    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self::current();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--user" => o.user = Some(value()?.clone()),
                "--autostart" => o.autostart = true,
                "--no-autostart" => o.autostart = false,
                "--desktop" => o.desktop = true,
                "--no-desktop" => o.desktop = false,
                _ => return Err(USAGE.to_owned()),
            }
        }
        Ok(o)
    }

    fn to_params(&self) -> String {
        let no = |on| if on { "" } else { "no-" };
        format!(
            "install --user \"{}\" --{}autostart --{}desktop",
            current_user(),
            no(self.autostart),
            no(self.desktop)
        )
    }
}

/// Where snaptap is installed, or would be by default.
fn install_dir() -> PathBuf {
    reg_read(HKEY_LOCAL_MACHINE, UNINSTALL_KEY, Some("InstallLocation"))
        .map_or_else(|| data::program_files().join("snaptap"), PathBuf::from)
}

fn installed_exe() -> PathBuf {
    install_dir().join("snaptap.exe")
}

fn current_exe() -> Result<PathBuf, String> {
    env::current_exe().map_err(|e| format!("Cannot find snaptap.exe itself: {e}"))
}

/// Whether there is an installation, this exe or another.
pub fn is_present() -> bool {
    installed_exe().is_file()
}

/// Whether this exe is the installed one.
fn is_installed() -> bool {
    env::current_exe().is_ok_and(|p| same_path(&p, &installed_exe()))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

fn port_open() -> bool {
    TcpStream::connect(web::ADDR).is_ok()
}

fn wait_for(want_open: bool, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if port_open() == want_open {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Runs a console program without flashing a window.
fn schtasks(args: &[&str]) -> Result<Vec<u8>, String> {
    let program = "schtasks.exe";
    let out = Command::new(data::system_program(program))
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let msg = from_oem(if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    });
    Err(format!(
        "{program} {}: {}",
        args.first().unwrap_or(&""),
        msg.trim()
    ))
}

/// Chromium browsers that can show a page as an app window (--app).
const APP_BROWSERS: &[(&str, &str)] = &[
    ("msedge.exe", r"Microsoft\Edge\Application"),
    ("chrome.exe", r"Google\Chrome\Application"),
    ("brave.exe", r"BraveSoftware\Brave-Browser\Application"),
    ("vivaldi.exe", r"Vivaldi\Application"),
];

/// A string value (None: the key's default value).
fn reg_read(root: Handle, key: &str, name: Option<&str>) -> Option<String> {
    let (key, name) = (wide(key), name.map(wide));
    let mut buf = [0u16; 512];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: buf holds len bytes; the strings outlive the call.
    let rc = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ref().map_or(ptr::null(), |n| n.as_ptr()),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    (rc == 0).then(|| from_wide(&buf))
}

fn reg_app_path(root: Handle, exe: &str) -> Option<PathBuf> {
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
    let path = PathBuf::from(reg_read(root, &key, None)?.trim_matches('"'));
    path.is_file().then_some(path)
}

fn app_browser() -> Option<PathBuf> {
    let bases: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        .collect();
    APP_BROWSERS.iter().find_map(|&(exe, dir)| {
        reg_app_path(HKEY_CURRENT_USER, exe)
            .or_else(|| reg_app_path(HKEY_LOCAL_MACHINE, exe))
            .or_else(|| {
                bases
                    .iter()
                    .map(|b| b.join(dir).join(exe))
                    .find(|p| p.is_file())
            })
    })
}

/// Opens the web UI as an app window of a Chromium browser, else (or if the user prefers
/// it) in the default browser.
/// As admin it goes through Explorer, which can't pass --app but drops the admin rights.
/// Takes until the window is there.
pub fn open_ui() {
    println!("Web UI: {}", web::url());
    let url = web::login_url(data::token);
    if is_admin() {
        let _ = Command::new(data::explorer()).arg(&url).spawn();
        return;
    }
    if Config::load(&config::path()).app_window
        && let Some(browser) = app_browser()
    {
        let opening = Opening::prepare();
        if Command::new(&browser)
            .arg(format!("--app={url}"))
            .spawn()
            .is_ok()
        {
            if let Some(opening) = opening {
                opening.finish(&browser);
            }
            return;
        }
    }
    let (verb, file) = (wide("open"), wide(&url));
    // SAFETY: both strings outlive the call.
    unsafe {
        ShellExecuteW(
            0,
            verb.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
}

/// Opens the UI from the elevated daemon without handing its rights to the browser:
/// Explorer starts what it is given as the signed-in user.
pub fn open_ui_as_user() {
    if is_admin() && is_installed() {
        // The installed exe without arguments opens the UI.
        let _ = Command::new(data::explorer()).arg(installed_exe()).spawn();
    } else {
        thread::spawn(open_ui);
    }
}

fn open() -> Result<(), String> {
    // The task starts it with the right privileges and without a UAC prompt.
    if !port_open() && schtasks(&["/Run", "/TN", TASK]).is_ok() {
        wait_for(true, Duration::from_secs(10));
    }
    open_ui();
    Ok(())
}

pub fn is_admin() -> bool {
    // SAFETY: plain call.
    unsafe { IsUserAnAdmin() != 0 }
}

/// Runs this exe elevated with the given arguments and waits for it. None: UAC was declined.
fn run_elevated(params: &str) -> Result<Option<u32>, String> {
    let exe = wide(&current_exe()?.to_string_lossy());
    let (verb, params) = (wide("runas"), wide(params));
    // SAFETY: SHELLEXECUTEINFOW is plain data; zero is a valid "unset" for every field.
    let mut info: ShellExecuteInfo = unsafe { mem::zeroed() };
    info.size = mem::size_of::<ShellExecuteInfo>() as u32;
    info.mask = SEE_MASK_NOCLOSEPROCESS;
    info.verb = verb.as_ptr();
    info.file = exe.as_ptr();
    info.params = params.as_ptr();
    info.show = SW_SHOWNORMAL;
    // SAFETY: info and the strings it points to outlive the call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Ok(None);
    }
    let mut code = 1;
    // SAFETY: process is a handle we own.
    unsafe {
        WaitForSingleObject(info.process, INFINITE);
        GetExitCodeProcess(info.process, &mut code);
        CloseHandle(info.process);
    }
    Ok(Some(code))
}

/// The account that double-clicked, passed on through UAC, which may switch to an admin account.
fn current_user() -> String {
    let user = env::var("USERNAME").unwrap_or_default();
    match env::var("USERDOMAIN") {
        Ok(d) if !d.is_empty() => format!(r"{d}\{user}"),
        _ => user,
    }
}

/// Ends a running snaptap so its exe can be replaced or removed. Asked nicely first:
/// ending the task would leave its tray icon behind.
fn stop_running() {
    for token in data::tokens() {
        let _ = web::call("POST", "/api/kill", &token);
    }
    if !wait_for(false, Duration::from_secs(5)) {
        let _ = schtasks(&["/End", "/TN", TASK]);
        wait_for(false, Duration::from_secs(5));
    }
}

/// The task's logon trigger; None when there is no task.
fn task_autostart() -> Option<bool> {
    let xml = schtasks(&["/Query", "/TN", TASK, "/XML"]).ok()?;
    // ASCII is enough here; dropping NULs copes with UTF-16 output.
    let xml: Vec<u8> = xml.into_iter().filter(|&b| b != 0).collect();
    Some(super::starts_at_logon(&String::from_utf8_lossy(&xml)))
}

/// Whether snaptap starts at logon; None when it isn't installed.
pub fn autostart() -> Option<bool> {
    is_installed().then(|| task_autostart().unwrap_or(false))
}

/// Switches autostart, asking for admin rights if this user has none.
pub fn set_autostart(on: bool) -> Result<(), String> {
    let user = current_user();
    if is_admin() {
        return change_autostart(on, &user);
    }
    let state = if on { "on" } else { "off" };
    match run_elevated(&format!("autostart {state} \"{user}\""))? {
        Some(0) => Ok(()),
        Some(_) => Err("the change failed".to_owned()),
        None => Err("admin rights are needed".to_owned()),
    }
}

/// Switches the task's logon trigger. The task itself stays enabled: the shortcut runs it.
fn change_autostart(on: bool, user: &str) -> Result<(), String> {
    if !is_installed() {
        return Err("snaptap is not installed".to_owned());
    }
    create_task(&current_exe()?, user, on)
}

/// Starts the uninstaller as a separate process, which stops this one.
pub fn spawn_uninstall(delete_config: bool) -> Result<(), String> {
    if !is_installed() {
        return Err("snaptap is not installed".to_owned());
    }
    Command::new(current_exe()?)
        .args(["uninstall", config_flag(delete_config)])
        // Not our log file, which it may have to delete.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| format!("Cannot start the uninstaller: {e}"))
}

pub fn install(o: &Options) -> Result<(), String> {
    if !is_admin() {
        return match run_elevated(&o.to_params())? {
            None => Err(Lang::current()
                .pick(
                    "Not installed: snaptap needs admin rights to install.",
                    "Не установлено: для установки нужны права администратора.",
                )
                .to_owned()),
            Some(0) => {
                wait_for(true, Duration::from_secs(10));
                open_ui();
                Ok(())
            }
            // The elevated process has reported the error itself.
            Some(_) => Err(String::new()),
        };
    }
    let user = o.user.clone().unwrap_or_else(current_user);
    let src = current_exe()?;
    let old = installed_exe();
    // Nowhere else: this exe is started as admin without asking, and elsewhere others may
    // be able to replace it or a folder above it.
    let dir = data::program_files().join("snaptap");
    let exe = dir.join("snaptap.exe");
    stop_running();
    data::protect(&user, true)?;
    data::import_own_config();
    fs::create_dir_all(&dir).map_err(|e| {
        let text = Lang::current().pick("Cannot create", "Не удалось создать");
        format!("{text} {}: {e}", dir.display())
    })?;
    if !same_path(&src, &exe) {
        copy_exe(&src, &exe)?;
    }
    create_task(&exe, &user, o.autostart)?;
    create_shortcuts(&exe, o.desktop)?;
    write_uninstall_entry(&exe).map_err(|e| format!("Cannot register in Installed apps: {e}"))?;
    if !same_path(&old, &exe)
        && fs::remove_file(&old).is_ok()
        && let Some(dir) = old.parent()
    {
        let _ = fs::remove_dir(dir);
    }
    schtasks(&["/Run", "/TN", TASK])?;
    println!("Installed to {}", exe.display());
    // An elevated child gets the user from its parent, which opens the UI itself:
    // a browser started from here would run as admin.
    if o.user.is_none() {
        wait_for(true, Duration::from_secs(10));
        open_ui();
    }
    Ok(())
}

fn copy_exe(src: &Path, exe: &Path) -> Result<(), String> {
    let err = |e: io::Error| {
        let text =
            Lang::current().pick("Cannot copy snaptap to", "Не удалось скопировать snaptap в");
        format!("{text} {}: {e}", exe.display())
    };
    let tmp = exe.with_extension("exe.new");
    fs::copy(src, &tmp).map_err(err)?;
    // The old process may take a moment to exit and release its exe.
    rename_patiently(&tmp, exe).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        err(e)
    })
}

pub fn rename_patiently(from: &Path, to: &Path) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match fs::rename(from, to) {
            Err(_) if start.elapsed() < Duration::from_secs(5) => {
                thread::sleep(Duration::from_millis(200))
            }
            result => return result,
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn task_xml(exe: &Path, user: &str, autostart: bool) -> String {
    let (exe, user) = (xml_escape(&exe.to_string_lossy()), xml_escape(user));
    // Settings that schtasks flags can't change: no 72 h time limit, keep running on
    // battery, normal priority (tasks default to below normal), one instance.
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>snaptap: snap tap for keyboards</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>{autostart}</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe}"</Command><Arguments>run</Arguments></Exec></Actions>
</Task>
"#
    )
}

fn create_task(exe: &Path, user: &str, autostart: bool) -> Result<(), String> {
    // Next to the exe, not in the user's temp folder, where any program could swap it.
    let path = exe.with_file_name("task.xml");
    // schtasks wants the XML in UTF-16 when it says so.
    let bytes: Vec<u8> = [0xFEFFu16]
        .into_iter()
        .chain(task_xml(exe, user, autostart).encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    File::create(&path)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    let result = schtasks(&[
        "/Create",
        "/TN",
        TASK,
        "/XML",
        &path.to_string_lossy(),
        "/F",
    ]);
    let _ = fs::remove_file(&path);
    result.map(drop)
}

fn create_shortcuts(exe: &Path, desktop: bool) -> Result<(), String> {
    let link = |path: PathBuf| {
        save_shortcut(exe, &path).map_err(|e| format!("Cannot create {}: {e}", path.display()))
    };
    link(shortcut_path())?;
    if desktop {
        link(desktop_shortcut())?;
    } else {
        let _ = fs::remove_file(desktop_shortcut());
    }
    Ok(())
}

fn shortcut_path() -> PathBuf {
    data::start_menu().join("snaptap.lnk")
}

fn desktop_shortcut() -> PathBuf {
    data::public_desktop().join("snaptap.lnk")
}

fn save_shortcut(exe: &Path, path: &Path) -> Result<(), String> {
    let ok = |rc: i32| {
        if rc < 0 {
            return Err(format!("error {rc:#x}"));
        }
        Ok(())
    };
    let exe = wide(&exe.to_string_lossy());
    let path = wide(&path.to_string_lossy());
    let (args, description) = (wide("open"), wide("snaptap settings"));
    // SAFETY: a COM object starts with a pointer to its functions, which are those of the
    // interface asked for; the strings outlive the calls; each object is released once.
    unsafe {
        CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED);
        let mut link = ptr::null_mut();
        ok(CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null(),
            CLSCTX_INPROC_SERVER,
            &IID_SHELL_LINK,
            &mut link,
        ))?;
        let link_fns = &**link.cast::<*const ShellLinkVtbl>();
        let result = (|| {
            ok((link_fns.set_path)(link, exe.as_ptr()))?;
            ok((link_fns.set_arguments)(link, args.as_ptr()))?;
            ok((link_fns.set_description)(link, description.as_ptr()))?;
            let mut file = ptr::null_mut();
            ok((link_fns.query_interface)(
                link,
                &IID_PERSIST_FILE,
                &mut file,
            ))?;
            let file_fns = &**file.cast::<*const PersistFileVtbl>();
            let saved = ok((file_fns.save)(file, path.as_ptr(), 1));
            (file_fns.release)(file);
            saved
        })();
        (link_fns.release)(link);
        result
    }
}

fn reg_set(key: Handle, name: &str, kind: u32, data: &[u8]) -> io::Result<()> {
    let name = wide(name);
    // SAFETY: key is open; data is valid for its length.
    let rc = unsafe {
        RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            kind,
            data.as_ptr(),
            data.len() as u32,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(rc as i32))
    }
}

fn reg_str(key: Handle, name: &str, value: &str) -> io::Result<()> {
    let bytes: Vec<u8> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
    reg_set(key, name, REG_SZ, &bytes)
}

fn write_uninstall_entry(exe: &Path) -> io::Result<()> {
    let subkey = wide(UNINSTALL_KEY);
    let mut key: Handle = 0;
    // SAFETY: out-pointers are valid; the key is closed below.
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_WRITE | KEY_WOW64_64KEY,
            ptr::null(),
            &mut key,
            ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc as i32));
    }
    let exe_s = exe.to_string_lossy();
    let result = (|| {
        reg_str(key, "DisplayName", "snaptap")?;
        reg_str(key, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
        reg_str(key, "Publisher", "rozeraf")?;
        reg_str(key, "URLInfoAbout", "https://github.com/rozeraf/snaptap")?;
        let size = fs::metadata(exe)?.len().div_ceil(1024) as u32;
        reg_set(key, "EstimatedSize", REG_DWORD, &size.to_le_bytes())?;
        reg_str(key, "DisplayIcon", &exe_s)?;
        if let Some(dir) = exe.parent() {
            reg_str(key, "InstallLocation", &dir.to_string_lossy())?;
        }
        reg_str(key, "UninstallString", &format!("\"{exe_s}\" uninstall"))?;
        reg_set(key, "NoModify", REG_DWORD, &1u32.to_le_bytes())?;
        reg_set(key, "NoRepair", REG_DWORD, &1u32.to_le_bytes())
    })();
    // SAFETY: key was opened above.
    unsafe { RegCloseKey(key) };
    result
}

fn config_flag(delete: bool) -> &'static str {
    if delete {
        "--delete-config"
    } else {
        "--keep-config"
    }
}

/// Whether to delete the settings too; None: don't uninstall after all.
fn ask_delete_config() -> Option<bool> {
    let lang = Lang::current();
    let text = wide(lang.pick(
        "Also delete your pairs and other settings?\n\n\
         Yes: remove snaptap and its settings.\n\
         No: remove snaptap, keep the settings for next time.",
        "Удалить и ваши пары, и остальные настройки?\n\n\
         Да: удалить snaptap вместе с настройками.\n\
         Нет: удалить snaptap, а настройки оставить на будущее.",
    ));
    let caption = wide(lang.pick("Uninstall snaptap", "Удаление snaptap"));
    let kind = MB_YESNOCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2;
    // SAFETY: both strings outlive the call.
    match unsafe { MessageBoxW(0, text.as_ptr(), caption.as_ptr(), kind) } {
        IDYES => Some(true),
        IDNO => Some(false),
        _ => None,
    }
}

/// Only files we write ourselves; the folder goes if nothing else is in it.
fn delete_config_files() -> Result<(), String> {
    data::remove_old_folders();
    let path = config::path();
    for name in ["window.json", "snaptap.log", "snaptap.log.old"] {
        let _ = fs::remove_file(path.with_file_name(name));
    }
    let _ = fs::remove_file(path.with_extension("json.tmp"));
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            return Err(format!(
                "snaptap is removed, but not {}: {e}",
                path.display()
            ));
        }
        _ => {}
    }
    if let Some(dir) = path.parent() {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

fn uninstall(args: &[String]) -> Result<(), String> {
    let delete_config = match args.first().map(String::as_str) {
        Some("--delete-config") => true,
        Some("--keep-config") => false,
        Some(_) => return Err(USAGE.to_owned()),
        None if console() => false,
        // Started from "Installed apps".
        None => match ask_delete_config() {
            Some(delete) => delete,
            None => return Ok(()),
        },
    };
    if !is_admin() {
        let params = format!("uninstall {}", config_flag(delete_config));
        return match run_elevated(&params)? {
            None => Err(Lang::current()
                .pick(
                    "Not removed: snaptap needs admin rights to uninstall.",
                    "Не удалено: для удаления нужны права администратора.",
                )
                .to_owned()),
            Some(_) => Ok(()),
        };
    }
    // Read before the registry entry they come from is gone.
    let (exe, dir, running_installed) = (installed_exe(), install_dir(), is_installed());
    stop_running();
    window::close_all();
    let _ = schtasks(&["/Delete", "/TN", TASK, "/F"]);
    let _ = fs::remove_file(shortcut_path());
    let _ = fs::remove_file(desktop_shortcut());
    let subkey = wide(UNINSTALL_KEY);
    // SAFETY: plain call with a valid string.
    unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), KEY_WOW64_64KEY, 0) };

    let _ = fs::remove_file(config::path().with_file_name("token"));
    let config_deleted = if delete_config {
        delete_config_files()
    } else {
        println!("Settings kept: {}", config::path().display());
        Ok(())
    };
    if running_installed {
        // A running exe can't delete itself: cmd retries until this process has exited.
        // /d: without the AutoRun commands any program can set for this user.
        let _ = Command::new(data::system_program("cmd.exe"))
            .raw_arg(format!(
                "/d /c for /l %i in (1,1,30) do @(del /f /q \"{0}\" 2>nul & \
                 if exist \"{0}\" ({2} -n 2 127.0.0.1 >nul) else (rmdir \"{1}\" & exit))",
                exe.display(),
                dir.display(),
                data::system_program("ping.exe").display()
            ))
            .current_dir(data::system_program(""))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    } else {
        let _ = fs::remove_file(&exe);
        let _ = fs::remove_dir(&dir);
    }
    config_deleted
}
