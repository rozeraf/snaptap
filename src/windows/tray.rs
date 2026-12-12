//! The notification area icon: shows whether snap tap is on, with a small menu.
//!
//! It lives on its own thread: Explorer can be slow to answer, and an open menu
//! runs its own message loop, neither of which may hold up the keyboard hook.
//! The same thread keeps the place of the UI's window, see window.rs.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::{mem, ptr, thread};

use super::ffi::*;
use super::install;
use super::window::Tracker;
use crate::lang::Lang;
use crate::web::Shared;

const WM_TRAY: u32 = WM_APP + 2;
const ICON_ID: u32 = 1;
/// Resource ids, see assets/snaptap.rc.
const ICON_ON: usize = 1;
const ICON_OFF: usize = 2;
const CMD_OPEN: i32 = 1;
const CMD_TOGGLE: i32 = 2;
const CMD_STOP: i32 = 3;

static WINDOW: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static SHARED: OnceCell<Arc<Shared>> = const { OnceCell::new() };
    /// The on/off state and language the icon shows; None while there is no icon.
    static SHOWN: Cell<Option<(bool, Lang)>> = const { Cell::new(None) };
    static TRACKER: RefCell<Tracker> = RefCell::new(Tracker::new());
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

pub fn spawn(shared: Arc<Shared>) {
    thread::spawn(move || {
        let _ = SHARED.with(|s| s.set(shared));
        run();
    });
}

/// Windows keeps the icon of an exited process until the mouse passes over it.
pub fn remove() {
    let hwnd = WINDOW.load(Ordering::Relaxed);
    if hwnd != 0 {
        notify(hwnd, NIM_DELETE, None);
    }
}

fn run() {
    let class = wide("snaptap-tray");
    // SAFETY: plain Win32 calls; class and wc outlive them.
    unsafe {
        // Real coordinates on every monitor, for window.rs.
        SetThreadDpiAwarenessContext(DPI_PER_MONITOR_V2);
        let instance = GetModuleHandleW(ptr::null());
        let mut wc: WndClass = mem::zeroed();
        wc.wndproc = Some(wnd_proc);
        wc.instance = instance;
        wc.class_name = class.as_ptr();
        RegisterClassW(&wc);
        // Not a message-only window: those don't get the TaskbarCreated broadcast.
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            0,
            0,
            instance,
            ptr::null(),
        );
        if hwnd == 0 {
            eprintln!("No tray icon: {}", std::io::Error::last_os_error());
            return;
        }
        WINDOW.store(hwnd, Ordering::Relaxed);
        let created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        TASKBAR_CREATED.set(created);
        // Explorer runs with lower rights than we do; let its messages through.
        for msg in [created, WM_TRAY] {
            ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, ptr::null_mut());
        }
        sync(hwnd);
        SetTimer(hwnd, 1, 100, ptr::null());
        let mut msg: Msg = mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
}

fn shared() -> Option<Arc<Shared>> {
    SHARED.with(|s| s.get().cloned())
}

/// Brings the icon in line with the setting and the on/off state. A failed add
/// (Explorer not ready at logon) is retried on the next timer tick.
fn sync(hwnd: Handle) {
    let Some(shared) = shared() else { return };
    let want = {
        let s = shared.lock();
        let lang = s.config.lang.unwrap_or_else(Lang::system);
        s.config.tray.then_some((s.config.enabled, lang))
    };
    let shown = SHOWN.get();
    if want == shown {
        return;
    }
    let ok = match want {
        Some(_) if shown.is_none() => notify(hwnd, NIM_ADD, want),
        Some(_) => notify(hwnd, NIM_MODIFY, want),
        None => notify(hwnd, NIM_DELETE, None),
    };
    SHOWN.set(if ok { want } else { None });
}

fn notify(hwnd: Handle, action: u32, show: Option<(bool, Lang)>) -> bool {
    // SAFETY: NOTIFYICONDATAW is plain data; unused fields stay zero. The icon id is a
    // MAKEINTRESOURCE value, and LR_SHARED icons need no cleanup.
    unsafe {
        let mut data: NotifyIconData = mem::zeroed();
        data.size = mem::size_of::<NotifyIconData>() as u32;
        data.hwnd = hwnd;
        data.id = ICON_ID;
        if let Some((on, lang)) = show {
            data.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.callback = WM_TRAY;
            data.icon = LoadImageW(
                GetModuleHandleW(ptr::null()),
                ptr::without_provenance(if on { ICON_ON } else { ICON_OFF }),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_SHARED,
            );
            let tip = wide(lang.tray_tip(on));
            data.tip[..tip.len()].copy_from_slice(&tip);
        }
        Shell_NotifyIconW(action, &data) != 0
    }
}

fn menu(hwnd: Handle) {
    let Some(shared) = shared() else { return };
    let (enabled, lang) = {
        let s = shared.lock();
        let lang = s.config.lang.unwrap_or_else(Lang::system);
        (s.config.enabled, lang)
    };
    // SAFETY: plain Win32 calls; the strings outlive AppendMenuW, the menu is destroyed below.
    let cmd = unsafe {
        let menu = CreatePopupMenu();
        let item = |id: i32, flags: u32, text: &str| {
            AppendMenuW(menu, flags, id as usize, wide(text).as_ptr());
        };
        item(CMD_OPEN, 0, lang.pick("Open snaptap", "Открыть snaptap"));
        SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);
        item(
            CMD_TOGGLE,
            if enabled { MF_CHECKED } else { 0 },
            lang.pick("Snap tap on", "Snap tap включён"),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        item(CMD_STOP, 0, lang.pick("Stop snaptap", "Остановить snaptap"));
        let mut pt = Point { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // Without these two the menu doesn't close on a click elsewhere (documented quirk).
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        cmd
    };
    match cmd {
        CMD_OPEN => install::open_ui_as_user(),
        CMD_TOGGLE => shared.set_enabled(!enabled),
        CMD_STOP => shared.lock().quit = true,
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_TIMER => {
            sync(hwnd);
            TRACKER.with(|t| {
                // Busy only if a system call in tick() let this message in.
                if let Ok(mut t) = t.try_borrow_mut() {
                    t.tick();
                }
            });
        }
        WM_TRAY => match lparam as u32 {
            WM_LBUTTONUP => install::open_ui_as_user(),
            WM_RBUTTONUP => menu(hwnd),
            _ => {}
        },
        // Explorer restarted and forgot all icons.
        _ if msg == TASKBAR_CREATED.get() && msg != 0 => SHOWN.set(None),
        // SAFETY: default handling.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    0
}
