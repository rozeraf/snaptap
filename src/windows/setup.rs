//! The installer window: where to install, and which shortcuts and autostart to create.

use std::cell::Cell;
use std::sync::Mutex;
use std::{mem, ptr, thread};

use super::ffi::*;
use super::install::{self, Options};
use super::install_path;
use crate::lang::Lang;

const ID_PATH: i32 = 10;
const ID_BROWSE: i32 = 11;
const ID_AUTOSTART: i32 = 12;
const ID_DESKTOP: i32 = 13;
const ID_RUN: i32 = 14;
const ID_STATUS: i32 = 15;
/// Everything to block while installing.
const INPUTS: [i32; 7] = [
    ID_PATH,
    ID_BROWSE,
    ID_AUTOSTART,
    ID_DESKTOP,
    ID_RUN,
    IDOK,
    IDCANCEL,
];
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
        // The folder picker needs COM.
        CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED);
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
            bottom: px(292),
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
            let ex = if class == "EDIT" { WS_EX_CLIENTEDGE } else { 0 };
            let c = CreateWindowExW(
                ex,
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
        add(
            "STATIC",
            lang.pick("Install to:", "Папка:"),
            0,
            0,
            [24, 92, 432, 18],
        );
        let dir = current.dir.to_string_lossy();
        add(
            "EDIT",
            &dir,
            ES_AUTOHSCROLL | WS_TABSTOP,
            ID_PATH,
            [24, 112, 336, 25],
        );
        add(
            "BUTTON",
            lang.pick("Browse…", "Обзор…"),
            WS_TABSTOP,
            ID_BROWSE,
            [368, 111, 88, 27],
        );
        for (id, text, on, y) in [
            (
                ID_AUTOSTART,
                lang.pick("Start with Windows", "Запускать вместе с Windows"),
                current.autostart,
                152,
            ),
            (
                ID_DESKTOP,
                lang.pick(
                    "Create a desktop shortcut",
                    "Создать ярлык на рабочем столе",
                ),
                current.desktop,
                178,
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
        add("STATIC", "", 0, ID_STATUS, [24, 212, 432, 18]);
        add(
            "BUTTON",
            lang.pick("Run without installing", "Запустить без установки"),
            WS_TABSTOP,
            ID_RUN,
            [24, 246, 168, 29],
        );
        let ok = add(
            "BUTTON",
            if updating {
                lang.pick("Update", "Обновить")
            } else {
                lang.pick("Install", "Установить")
            },
            BS_DEFPUSHBUTTON | WS_TABSTOP,
            IDOK,
            [252, 246, 112, 29],
        );
        SendMessageW(ok, BCM_SETSHIELD, 0, isize::from(!install::is_admin()));
        add(
            "BUTTON",
            lang.pick("Cancel", "Отмена"),
            WS_TABSTOP,
            IDCANCEL,
            [372, 246, 84, 29],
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

fn path_text(hwnd: Handle) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: buf holds 512 characters.
    unsafe { GetWindowTextW(GetDlgItem(hwnd, ID_PATH), buf.as_mut_ptr(), 512) };
    from_wide(&buf)
}

fn set_text(hwnd: Handle, id: i32, text: &str) {
    // SAFETY: the string outlives the call.
    unsafe { SetWindowTextW(GetDlgItem(hwnd, id), wide(text).as_ptr()) };
}

fn browse(hwnd: Handle) {
    let title = wide(Lang::current().pick(
        "Choose where to put the snaptap folder",
        "Выберите, где создать папку snaptap",
    ));
    let mut name = [0u16; 260];
    let mut path = [0u16; 260];
    let info = BrowseInfo {
        owner: hwnd,
        root: ptr::null(),
        display_name: name.as_mut_ptr(),
        title: title.as_ptr(),
        flags: BIF_FOLDERS,
        callback: ptr::null(),
        lparam: 0,
        image: 0,
    };
    // SAFETY: info and its buffers (MAX_PATH long) outlive the calls; the list is freed once.
    let picked = unsafe {
        let list = SHBrowseForFolderW(&info);
        if list.is_null() {
            return;
        }
        let ok = SHGetPathFromIDListW(list, path.as_mut_ptr()) != 0;
        CoTaskMemFree(list);
        ok
    };
    if picked && let Some(dir) = install_path(&from_wide(&path)) {
        set_text(hwnd, ID_PATH, &dir);
    }
}

fn start(hwnd: Handle) {
    let Some(dir) = install_path(&path_text(hwnd)) else {
        install::report(
            Lang::current().pick(
                "Enter a folder on a local drive, for example C:\\Program Files\\snaptap.",
                "Укажите папку на локальном диске, например C:\\Program Files\\snaptap.",
            ),
            true,
        );
        return;
    };
    set_text(hwnd, ID_PATH, &dir);
    // SAFETY: plain call.
    let checked = |id| unsafe { SendMessageW(GetDlgItem(hwnd, id), BM_GETCHECK, 0, 0) == 1 };
    let options = Options {
        dir: dir.into(),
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
                ID_BROWSE => browse(hwnd),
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
