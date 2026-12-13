//! The installer window: whether to start with Windows and create a desktop shortcut.

use std::cell::Cell;
use std::sync::Mutex;
use std::{mem, ptr, thread};

use super::data;
use super::ffi::*;
use super::install::{self, Options};
use crate::lang::Lang;

const ID_AUTOSTART: i32 = 12;
const ID_DESKTOP: i32 = 13;
const ID_RUN: i32 = 14;
const ID_STATUS: i32 = 15;
/// Everything to block while installing.
const INPUTS: [i32; 5] = [ID_AUTOSTART, ID_DESKTOP, ID_RUN, IDOK, IDCANCEL];
/// The installing thread has finished; its result is in RESULT.
const WM_DONE: u32 = WM_APP + 3;

static RESULT: Mutex<Option<Result<(), String>>> = Mutex::new(None);

thread_local! {
    static RUN_ONCE: Cell<bool> = const { Cell::new(false) };
    static INSTALLING: Cell<bool> = const { Cell::new(false) };
}

/// Shows the window until it is done. True: run snaptap without installing it.
pub fn show(current: &Options) -> bool {
    // SAFETY: plain Win32 calls on this thread; all strings outlive the calls using them.
    unsafe {
        let dpi = GetDpiForSystem() as i32;
        let px = |v: i32| v * dpi / 96;
        let instance = GetModuleHandleW(ptr::null());
        let icon = |size: i32| {
            LoadImageW(
                instance,
                ptr::without_provenance(1),
                IMAGE_ICON,
                size,
                size,
                LR_SHARED,
            )
        };

        let lang = Lang::current();
        let class = wide("snaptap-setup");
        let mut wc: WndClass = mem::zeroed();
        wc.wndproc = Some(wnd_proc);
        wc.instance = instance;
        wc.icon = icon(px(32));
        wc.cursor = LoadCursorW(0, ptr::without_provenance(IDC_ARROW));
        wc.background = GetStockObject(WHITE_BRUSH);
        wc.class_name = class.as_ptr();
        RegisterClassW(&wc);

        let mut r = Rect {
            left: 0,
            top: 0,
            right: px(480),
            bottom: px(260),
        };
        AdjustWindowRectEx(&mut r, WS_FIXED_WINDOW, 0, 0);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(lang.pick("snaptap setup", "Установка snaptap")).as_ptr(),
            WS_FIXED_WINDOW,
            (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
            w,
            h,
            0,
            0,
            instance,
            ptr::null(),
        );
        if hwnd == 0 {
            return false;
        }

        let font = |size: i32, weight: i32| {
            let face = wide("Segoe UI");
            // Default charset, ClearType.
            CreateFontW(
                -px(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                face.as_ptr(),
            )
        };
        let (normal, title) = (font(12, 400), font(21, 600));
        let add = |class: &str, text: &str, style: u32, id: i32, [x, y, w, h]: [i32; 4]| {
            let c = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD_VISIBLE | style,
                px(x),
                px(y),
                px(w),
                px(h),
                hwnd,
                id as Handle,
                instance,
                ptr::null(),
            );
            SendMessageW(c, WM_SETFONT, normal as usize, 1);
            c
        };

        let updating = install::is_present();
        let logo = add("STATIC", "", SS_ICON, 0, [24, 22, 48, 48]);
        SendMessageW(logo, STM_SETIMAGE, IMAGE_ICON as usize, icon(px(48)));
        let heading = if updating {
            lang.pick("Update snaptap", "Обновление snaptap")
        } else {
            lang.pick("Install snaptap", "Установка snaptap")
        };
        let heading = add("STATIC", heading, 0, 0, [88, 20, 368, 30]);
        SendMessageW(heading, WM_SETFONT, title as usize, 1);
        let about = lang.pick(
            concat!(
                "Version ",
                env!("CARGO_PKG_VERSION"),
                ". Snap tap for any keyboard, no driver needed."
            ),
            concat!(
                "Версия ",
                env!("CARGO_PKG_VERSION"),
                ". Snap tap для любой клавиатуры, без драйверов."
            ),
        );
        add("STATIC", about, 0, 0, [88, 51, 368, 18]);
        let dir = data::program_files().join("snaptap");
        let folder = format!("{} {}", lang.pick("Folder:", "Папка:"), dir.display());
        add("STATIC", &folder, 0, 0, [24, 92, 432, 18]);
        for (id, text, on, y) in [
            (
                ID_AUTOSTART,
                lang.pick("Start with Windows", "Запускать вместе с Windows"),
                current.autostart,
                120,
            ),
            (
                ID_DESKTOP,
                lang.pick(
                    "Create a desktop shortcut",
                    "Создать ярлык на рабочем столе",
                ),
                current.desktop,
                146,
            ),
        ] {
            let c = add(
                "BUTTON",
                text,
                BS_AUTOCHECKBOX | WS_TABSTOP,
                id,
                [24, y, 432, 22],
            );
            SendMessageW(c, BM_SETCHECK, usize::from(on), 0);
        }
        add("STATIC", "", 0, ID_STATUS, [24, 180, 432, 18]);
        // With an installation there is nothing to try out, and its files are read-only.
        if !updating {
            add(
                "BUTTON",
                lang.pick("Run without installing", "Запустить без установки"),
                WS_TABSTOP,
                ID_RUN,
                [24, 214, 168, 29],
            );
        }
        let ok = add(
            "BUTTON",
            if updating {
                lang.pick("Update", "Обновить")
            } else {
                lang.pick("Install", "Установить")
            },
            BS_DEFPUSHBUTTON | WS_TABSTOP,
            IDOK,
            [252, 214, 112, 29],
        );
        SendMessageW(ok, BCM_SETSHIELD, 0, isize::from(!install::is_admin()));
        add(
            "BUTTON",
            lang.pick("Cancel", "Отмена"),
            WS_TABSTOP,
            IDCANCEL,
            [372, 214, 84, 29],
        );
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetFocus(ok);

        let mut msg: Msg = mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    RUN_ONCE.get()
}

fn set_text(hwnd: Handle, id: i32, text: &str) {
    // SAFETY: the string outlives the call.
    unsafe { SetWindowTextW(GetDlgItem(hwnd, id), wide(text).as_ptr()) };
}

fn start(hwnd: Handle) {
    // SAFETY: plain call.
    let checked = |id| unsafe { SendMessageW(GetDlgItem(hwnd, id), BM_GETCHECK, 0, 0) == 1 };
    let options = Options {
        autostart: checked(ID_AUTOSTART),
        desktop: checked(ID_DESKTOP),
        user: None,
    };
    set_installing(hwnd, true);
    thread::spawn(move || {
        let result = install::install(&options);
        if let Ok(mut r) = RESULT.lock() {
            *r = Some(result);
        }
        // SAFETY: plain call; the window waits for this message.
        unsafe { PostMessageW(hwnd, WM_DONE, 0, 0) };
    });
}

fn set_installing(hwnd: Handle, on: bool) {
    INSTALLING.set(on);
    set_text(
        hwnd,
        ID_STATUS,
        if on {
            Lang::current().pick("Installing…", "Установка…")
        } else {
            ""
        },
    );
    for id in INPUTS {
        // SAFETY: plain call.
        unsafe { EnableWindow(GetDlgItem(hwnd, id), i32::from(!on)) };
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: plain Win32 calls on our own window.
    unsafe {
        match msg {
            WM_COMMAND => match (wparam & 0xFFFF) as i32 {
                IDOK => start(hwnd),
                ID_RUN => {
                    RUN_ONCE.set(true);
                    DestroyWindow(hwnd);
                }
                IDCANCEL if !INSTALLING.get() => {
                    DestroyWindow(hwnd);
                }
                _ => {}
            },
            WM_DONE => {
                let result = RESULT.lock().ok().and_then(|mut r| r.take());
                match result {
                    Some(Err(e)) => {
                        set_installing(hwnd, false);
                        install::report(&e, true);
                    }
                    _ => {
                        DestroyWindow(hwnd);
                    }
                }
            }
            // White behind the labels and checkboxes, like the window.
            WM_CTLCOLORSTATIC => return GetStockObject(WHITE_BRUSH),
            WM_CLOSE if INSTALLING.get() => {}
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    0
}
