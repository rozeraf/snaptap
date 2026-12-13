//! The few Win32 declarations snaptap needs, written by hand (x86_64).

use std::ffi::{CStr, c_void};
use std::{io, mem};

pub type Handle = isize;

#[repr(C)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct Msg {
    pub hwnd: Handle,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: Point,
    pub private: u32,
}

pub type WndProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
pub type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

#[repr(C)]
pub struct WndClass {
    pub style: u32,
    pub wndproc: Option<WndProc>,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu_name: *const u16,
    pub class_name: *const u16,
}

/// KBDLLHOOKSTRUCT
#[repr(C)]
pub struct KbdLlHook {
    pub vk: u32,
    pub scan: u32,
    pub flags: u32,
    pub time: u32,
    pub extra: usize,
}

#[repr(C)]
pub struct KeybdInput {
    pub vk: u16,
    pub scan: u16,
    pub flags: u32,
    pub time: u32,
    pub extra: usize,
}

/// INPUT: the union is sized by MOUSEINPUT, 8 bytes larger than KEYBDINPUT.
#[repr(C)]
pub struct Input {
    pub kind: u32,
    pub ki: KeybdInput,
    pub pad: [u8; 8],
}

impl Input {
    pub const fn zeroed() -> Self {
        Self {
            kind: 0,
            ki: KeybdInput {
                vk: 0,
                scan: 0,
                flags: 0,
                time: 0,
                extra: 0,
            },
            pad: [0; 8],
        }
    }
}

/// RAWINPUTDEVICE
#[repr(C)]
pub struct RawInputDevice {
    pub usage_page: u16,
    pub usage: u16,
    pub flags: u32,
    pub target: Handle,
}

/// RAWINPUTDEVICELIST
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawInputDeviceList {
    pub device: Handle,
    pub kind: u32,
}

/// RAWINPUTHEADER
#[repr(C)]
pub struct RawInputHeader {
    pub kind: u32,
    pub size: u32,
    pub device: Handle,
    pub wparam: usize,
}

/// RAWKEYBOARD
#[repr(C)]
pub struct RawKeyboard {
    pub make_code: u16,
    pub flags: u16,
    pub reserved: u16,
    pub vkey: u16,
    pub message: u32,
    pub extra: u32,
}

/// RAWINPUT for a keyboard.
#[repr(C)]
pub struct RawInputKbd {
    pub header: RawInputHeader,
    pub kbd: RawKeyboard,
}

/// GUID
#[repr(C)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

pub const FOLDER_PROGRAM_FILES: Guid = Guid(
    0x905E_63B6,
    0xC1BF,
    0x494E,
    [0xB2, 0x9C, 0x65, 0xB7, 0x32, 0xD3, 0xD2, 0x1A],
);
pub const FOLDER_PROGRAM_DATA: Guid = Guid(
    0x62AB_5D82,
    0xFDC1,
    0x4DC3,
    [0xA9, 0xDD, 0x07, 0x0D, 0x1D, 0x49, 0x5D, 0x97],
);
pub const FOLDER_LOCAL_APP_DATA: Guid = Guid(
    0xF1B3_2785,
    0x6FBA,
    0x4FCF,
    [0x9D, 0x55, 0x7B, 0x8E, 0x7F, 0x15, 0x70, 0x91],
);
pub const FOLDER_COMMON_PROGRAMS: Guid = Guid(
    0x0139_D44E,
    0x6AFE,
    0x49F2,
    [0x86, 0x90, 0x3D, 0xAF, 0xCA, 0xE6, 0xFF, 0xB8],
);
pub const FOLDER_PUBLIC_DESKTOP: Guid = Guid(
    0xC4AA_340D,
    0xF20F,
    0x4863,
    [0xAF, 0xEF, 0xF8, 0x7E, 0xF2, 0xE6, 0xBA, 0x25],
);
pub const CLSID_SHELL_LINK: Guid = Guid(0x0002_1401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
pub const IID_SHELL_LINK: Guid = Guid(0x0002_14F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
pub const IID_PERSIST_FILE: Guid = Guid(0x0000_010B, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
pub const CLSCTX_INPROC_SERVER: u32 = 1;

type ComUnused = *const c_void;
type ComRelease = unsafe extern "system" fn(*mut c_void) -> u32;
type ComSetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;

/// IShellLinkW's functions, in order.
#[repr(C)]
pub struct ShellLinkVtbl {
    pub query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    pub add_ref: ComUnused,
    pub release: ComRelease,
    pub get_path_and_id_lists: [ComUnused; 3],
    pub get_description: ComUnused,
    pub set_description: ComSetText,
    pub working_directory: [ComUnused; 2],
    pub get_arguments: ComUnused,
    pub set_arguments: ComSetText,
    pub hotkey_show_icon: [ComUnused; 6],
    pub set_relative_path_and_resolve: [ComUnused; 2],
    pub set_path: ComSetText,
}
const _: () = assert!(size_of::<ShellLinkVtbl>() == 21 * 8);

/// IPersistFile's functions, as far as needed.
#[repr(C)]
pub struct PersistFileVtbl {
    pub query_interface_and_add_ref: [ComUnused; 2],
    pub release: ComRelease,
    pub get_class_is_dirty_load: [ComUnused; 3],
    pub save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32,
}

/// SECURITY_ATTRIBUTES
#[repr(C)]
pub struct SecurityAttributes {
    pub len: u32,
    pub descriptor: *mut c_void,
    pub inherit: i32,
}

pub const SE_FILE_OBJECT: u32 = 1;
pub const OWNER_AND_DACL: u32 = 1 | 4;
pub const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;

pub const WH_KEYBOARD_LL: i32 = 13;
pub const HC_ACTION: i32 = 0;
pub const LLKHF_EXTENDED: u32 = 0x01;
pub const LLKHF_INJECTED: u32 = 0x10;
pub const LLKHF_UP: u32 = 0x80;
pub const INPUT_KEYBOARD: u32 = 1;
pub const KEYEVENTF_EXTENDEDKEY: u32 = 0x1;
pub const KEYEVENTF_KEYUP: u32 = 0x2;
pub const KEYEVENTF_SCANCODE: u32 = 0x8;
pub const WM_TIMER: u32 = 0x113;
pub const SPI_GETKEYBOARDSPEED: u32 = 0x0A;
pub const SPI_GETKEYBOARDDELAY: u32 = 0x16;
pub const WM_WTSSESSION_CHANGE: u32 = 0x2B1;
pub const WM_APP: u32 = 0x8000;
pub const WM_LBUTTONUP: u32 = 0x202;
pub const WM_RBUTTONUP: u32 = 0x205;
pub const WM_NULL: u32 = 0;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const IMAGE_ICON: u32 = 1;
pub const LR_SHARED: u32 = 0x8000;
pub const SM_CXSMICON: i32 = 49;
pub const SM_CYSMICON: i32 = 50;
pub const MF_CHECKED: u32 = 0x8;
pub const MF_SEPARATOR: u32 = 0x800;
pub const TPM_RIGHTBUTTON: u32 = 0x2;
pub const TPM_RETURNCMD: u32 = 0x100;
pub const MSGFLT_ALLOW: u32 = 1;
/// DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
pub const DPI_PER_MONITOR_V2: Handle = -4;
pub const SW_SHOWMINIMIZED: u32 = 2;
pub const SW_SHOWMAXIMIZED: u32 = 3;
pub const WPF_ASYNCWINDOWPLACEMENT: u32 = 4;
pub const GWL_STYLE: i32 = -16;
pub const WS_THICKFRAME: isize = 0x4_0000;
/// SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS
pub const SWP_ONLY_PLACE: u32 = 0x4014;
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

/// WINDOWPLACEMENT
#[repr(C)]
pub struct WindowPlacement {
    pub len: u32,
    pub flags: u32,
    pub show: u32,
    pub min: Point,
    pub max: Point,
    pub normal: [i32; 4],
}

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIF_MESSAGE: u32 = 1;
pub const NIF_ICON: u32 = 2;
pub const NIF_TIP: u32 = 4;

/// NOTIFYICONDATAW
#[repr(C)]
pub struct NotifyIconData {
    pub size: u32,
    pub hwnd: Handle,
    pub id: u32,
    pub flags: u32,
    pub callback: u32,
    pub icon: Handle,
    pub tip: [u16; 128],
    pub state: u32,
    pub state_mask: u32,
    pub info: [u16; 256],
    pub version: u32,
    pub info_title: [u16; 64],
    pub info_flags: u32,
    pub guid: [u32; 4],
    pub balloon_icon: Handle,
}
const _: () = assert!(size_of::<NotifyIconData>() == 976);
pub const HWND_MESSAGE: Handle = -3;
pub const NOTIFY_FOR_THIS_SESSION: u32 = 0;
pub const WM_INPUT_DEVICE_CHANGE: u32 = 0xFE;
pub const WM_INPUT: u32 = 0xFF;
pub const RID_INPUT: u32 = 0x1000_0003;
pub const RIDI_DEVICENAME: u32 = 0x2000_0007;
pub const RIDEV_INPUTSINK: u32 = 0x100;
pub const RIDEV_DEVNOTIFY: u32 = 0x2000;
pub const RIM_TYPEKEYBOARD: u32 = 1;
pub const RI_KEY_BREAK: u16 = 1;
pub const RI_KEY_E0: u16 = 2;
pub const RI_KEY_E1: u16 = 4;
pub const FILE_SHARE_READ_WRITE: u32 = 3;
pub const OPEN_EXISTING: u32 = 3;
pub const INVALID_HANDLE: Handle = -1;

#[link(name = "user32")]
unsafe extern "system" {
    pub fn SetWindowsHookExW(id: i32, proc_: HookProc, module: Handle, thread: u32) -> Handle;
    pub fn UnhookWindowsHookEx(hook: Handle) -> i32;
    pub fn CallNextHookEx(hook: Handle, code: i32, wparam: usize, lparam: isize) -> isize;
    pub fn GetMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32) -> i32;
    pub fn DispatchMessageW(msg: *const Msg) -> isize;
    pub fn PostThreadMessageW(thread: u32, msg: u32, wparam: usize, lparam: isize) -> i32;
    pub fn PostQuitMessage(code: i32);
    pub fn SetTimer(hwnd: Handle, id: usize, ms: u32, func: *const c_void) -> usize;
    pub fn KillTimer(hwnd: Handle, id: usize) -> i32;
    pub fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
    pub fn RegisterClassW(class: *const WndClass) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        param: *const c_void,
    ) -> Handle;
    pub fn DefWindowProcW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub fn SendInput(n: u32, inputs: *const Input, size: i32) -> u32;
    pub fn RegisterRawInputDevices(devices: *const RawInputDevice, n: u32, size: u32) -> i32;
    pub fn GetRawInputData(
        raw: isize,
        cmd: u32,
        data: *mut c_void,
        size: *mut u32,
        header: u32,
    ) -> u32;
    pub fn GetRawInputDeviceList(list: *mut RawInputDeviceList, n: *mut u32, size: u32) -> u32;
    pub fn GetRawInputDeviceInfoW(dev: Handle, cmd: u32, data: *mut c_void, size: *mut u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    pub fn GetProcAddress(module: Handle, name: *const std::ffi::c_char) -> *mut c_void;
    pub fn SetDefaultDllDirectories(flags: u32) -> i32;
    pub fn GetSystemDirectoryW(buf: *mut u16, len: u32) -> u32;
    pub fn GetSystemWindowsDirectoryW(buf: *mut u16, len: u32) -> u32;
    pub fn CreateDirectoryW(path: *const u16, security: *const SecurityAttributes) -> i32;
    pub fn LocalFree(p: *mut c_void) -> *mut c_void;
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetUserDefaultUILanguage() -> u16;
    pub fn AttachConsole(pid: u32) -> i32;
    pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    pub fn QueryFullProcessImageNameW(
        process: Handle,
        flags: u32,
        buf: *mut u16,
        len: *mut u32,
    ) -> i32;
    pub fn MultiByteToWideChar(
        codepage: u32,
        flags: u32,
        src: *const u8,
        src_len: i32,
        dst: *mut u16,
        dst_len: i32,
    ) -> i32;
    pub fn SetStdHandle(which: u32, h: Handle) -> i32;
    pub fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    pub fn GetExitCodeProcess(h: Handle, code: *mut u32) -> i32;
    pub fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    pub fn CloseHandle(h: Handle) -> i32;
}

/// SHELLEXECUTEINFOW
#[repr(C)]
pub struct ShellExecuteInfo {
    pub size: u32,
    pub mask: u32,
    pub hwnd: Handle,
    pub verb: *const u16,
    pub file: *const u16,
    pub params: *const u16,
    pub dir: *const u16,
    pub show: i32,
    pub inst_app: Handle,
    pub id_list: *mut c_void,
    pub class: *const u16,
    pub hkey_class: Handle,
    pub hot_key: u32,
    pub icon: Handle,
    pub process: Handle,
}

pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;
pub const WM_DESTROY: u32 = 0x2;
pub const WM_SETFONT: u32 = 0x30;
pub const WM_COMMAND: u32 = 0x111;
pub const WM_CTLCOLORSTATIC: u32 = 0x138;
pub const WM_CLOSE: u32 = 0x10;
pub const WS_CHILD_VISIBLE: u32 = 0x5000_0000;
pub const WS_TABSTOP: u32 = 0x1_0000;
/// WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
pub const WS_FIXED_WINDOW: u32 = 0xCA_0000;
pub const BS_DEFPUSHBUTTON: u32 = 0x1;
pub const BS_AUTOCHECKBOX: u32 = 0x3;
pub const SS_ICON: u32 = 0x3;
pub const STM_SETIMAGE: u32 = 0x172;
pub const BM_GETCHECK: u32 = 0xF0;
pub const BM_SETCHECK: u32 = 0xF1;
pub const BCM_SETSHIELD: u32 = 0x160C;
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
pub const WHITE_BRUSH: i32 = 0;
pub const IDC_ARROW: usize = 32512;
pub const COINIT_APARTMENTTHREADED: u32 = 2;
/// RECT
#[repr(C)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
pub const CP_OEMCP: u32 = 1;
pub const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
pub const STD_ERROR_HANDLE: u32 = -12i32 as u32;
pub const INFINITE: u32 = u32::MAX;
pub const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
pub const SW_SHOWNORMAL: i32 = 1;
pub const MB_ICONERROR: u32 = 0x10;
pub const MB_YESNOCANCEL: u32 = 0x3;
pub const MB_ICONQUESTION: u32 = 0x20;
/// "No" is preselected.
pub const MB_DEFBUTTON2: u32 = 0x100;
pub const IDYES: i32 = 6;
pub const IDNO: i32 = 7;
pub const MB_ICONINFORMATION: u32 = 0x40;
pub const HKEY_LOCAL_MACHINE: Handle = 0x8000_0002u32 as i32 as Handle;
pub const HKEY_CURRENT_USER: Handle = 0x8000_0001u32 as i32 as Handle;
pub const KEY_WRITE: u32 = 0x2_0006;
pub const RRF_RT_REG_SZ: u32 = 2;
pub const KEY_WOW64_64KEY: u32 = 0x100;
pub const REG_SZ: u32 = 1;
pub const REG_DWORD: u32 = 4;

#[link(name = "user32")]
unsafe extern "system" {
    pub fn GetDlgItem(hwnd: Handle, id: i32) -> Handle;
    pub fn SendMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub fn SetWindowTextW(hwnd: Handle, text: *const u16) -> i32;
    pub fn EnableWindow(hwnd: Handle, enable: i32) -> i32;
    pub fn ShowWindow(hwnd: Handle, cmd: i32) -> i32;
    pub fn DestroyWindow(hwnd: Handle) -> i32;
    pub fn SetFocus(hwnd: Handle) -> Handle;
    pub fn IsDialogMessageW(hwnd: Handle, msg: *const Msg) -> i32;
    pub fn TranslateMessage(msg: *const Msg) -> i32;
    pub fn AdjustWindowRectEx(rect: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
    pub fn GetDpiForSystem() -> u32;
    pub fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    pub fn LoadImageW(
        instance: Handle,
        name: *const u16,
        kind: u32,
        w: i32,
        h: i32,
        flags: u32,
    ) -> Handle;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn ChangeWindowMessageFilterEx(
        hwnd: Handle,
        msg: u32,
        action: u32,
        info: *mut c_void,
    ) -> i32;
    pub fn SetThreadDpiAwarenessContext(context: Handle) -> Handle;
    pub fn FindWindowExW(
        parent: Handle,
        after: Handle,
        class: *const u16,
        title: *const u16,
    ) -> Handle;
    pub fn GetWindowLongPtrW(hwnd: Handle, index: i32) -> isize;
    pub fn GetWindowThreadProcessId(hwnd: Handle, pid: *mut u32) -> u32;
    pub fn SetWindowPos(
        hwnd: Handle,
        after: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        flags: u32,
    ) -> i32;
    pub fn FindWindowW(class: *const u16, title: *const u16) -> Handle;
    pub fn IsWindow(hwnd: Handle) -> i32;
    pub fn IsWindowVisible(hwnd: Handle) -> i32;
    pub fn GetWindowPlacement(hwnd: Handle, p: *mut WindowPlacement) -> i32;
    pub fn SetWindowPlacement(hwnd: Handle, p: *const WindowPlacement) -> i32;
    pub fn CreatePopupMenu() -> Handle;
    pub fn AppendMenuW(menu: Handle, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn SetMenuDefaultItem(menu: Handle, item: u32, by_pos: u32) -> i32;
    pub fn TrackPopupMenu(
        menu: Handle,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: Handle,
        rect: *const c_void,
    ) -> i32;
    pub fn DestroyMenu(menu: Handle) -> i32;
    pub fn GetCursorPos(pt: *mut Point) -> i32;
    pub fn SetForegroundWindow(hwnd: Handle) -> i32;
    pub fn PostMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> i32;
    pub fn MessageBoxW(hwnd: Handle, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn Shell_NotifyIconW(msg: u32, data: *const NotifyIconData) -> i32;
    pub fn ShellExecuteW(
        hwnd: Handle,
        verb: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> Handle;
    pub fn ShellExecuteExW(info: *mut ShellExecuteInfo) -> i32;
    pub fn IsUserAnAdmin() -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn SHGetKnownFolderPath(
        id: *const Guid,
        flags: u32,
        token: Handle,
        path: *mut *mut u16,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    pub fn CoInitializeEx(reserved: *const c_void, mode: u32) -> i32;
    pub fn CoCreateInstance(
        class: *const Guid,
        outer: *const c_void,
        context: u32,
        interface: *const Guid,
        object: *mut *mut c_void,
    ) -> i32;
    pub fn CoTaskMemFree(p: *mut c_void);
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn GetStockObject(index: i32) -> Handle;
    pub fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> Handle;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn RegCreateKeyExW(
        key: Handle,
        subkey: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const c_void,
        result: *mut Handle,
        disposition: *mut u32,
    ) -> u32;
    pub fn RegSetValueExW(
        key: Handle,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        len: u32,
    ) -> u32;
    /// RtlGenRandom
    pub fn SystemFunction036(buf: *mut u8, len: u32) -> u8;
    pub fn LookupAccountNameW(
        system: *const u16,
        name: *const u16,
        sid: *mut c_void,
        sid_len: *mut u32,
        domain: *mut u16,
        domain_len: *mut u32,
        kind: *mut u32,
    ) -> i32;
    pub fn ConvertSidToStringSidW(sid: *const c_void, text: *mut *mut u16) -> i32;
    pub fn GetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        info: u32,
        owner: *mut c_void,
        group: *mut c_void,
        dacl: *mut c_void,
        sacl: *mut c_void,
        descriptor: *mut *mut c_void,
    ) -> u32;
    pub fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
        descriptor: *const c_void,
        revision: u32,
        info: u32,
        text: *mut *mut u16,
        len: *mut u32,
    ) -> i32;
    pub fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        len: *mut u32,
    ) -> i32;
    pub fn RegCloseKey(key: Handle) -> u32;
    pub fn RegGetValueW(
        key: Handle,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        len: *mut u32,
    ) -> u32;
    pub fn RegDeleteKeyExW(key: Handle, subkey: *const u16, access: u32, reserved: u32) -> u32;
}

/// Not linked: Windows would look for these DLLs next to our exe first, and that may be
/// Downloads, where anything can lie.
fn system_function(dll: &str, name: &CStr) -> io::Result<*mut c_void> {
    // SAFETY: both names are NUL-terminated.
    let f = unsafe {
        let module = LoadLibraryExW(wide(dll).as_ptr(), 0, LOAD_LIBRARY_SEARCH_SYSTEM32);
        GetProcAddress(module, name.as_ptr())
    };
    if f.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(f)
}

pub fn hid_product_string(h: Handle, buf: &mut [u16]) -> io::Result<()> {
    type F = unsafe extern "system" fn(Handle, *mut c_void, u32) -> u8;
    let f = system_function("hid.dll", c"HidD_GetProductString")?;
    // SAFETY: the function has this signature; buf has the given size in bytes.
    let ok = unsafe {
        mem::transmute::<*mut c_void, F>(f)(h, buf.as_mut_ptr().cast(), size_of_val(buf) as u32)
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn watch_session(hwnd: Handle) -> io::Result<()> {
    type F = unsafe extern "system" fn(Handle, u32) -> i32;
    let f = system_function("wtsapi32.dll", c"WTSRegisterSessionNotification")?;
    // SAFETY: the function has this signature.
    if unsafe { mem::transmute::<*mut c_void, F>(f)(hwnd, NOTIFY_FOR_THIS_SESSION) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// std's env::home_dir() would import it from userenv.dll, see system_function. We never
/// call that, so this stands in for it.
#[unsafe(no_mangle)]
extern "system" fn GetUserProfileDirectoryW(_: Handle, _: *mut u16, _: *mut u32) -> i32 {
    0
}

pub fn random(buf: &mut [u8]) -> io::Result<()> {
    // SAFETY: buf has the given length.
    if unsafe { SystemFunction036(buf.as_mut_ptr(), buf.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// # Safety
/// `p` must point to a NUL-terminated string.
pub unsafe fn from_ptr(p: *const u16) -> String {
    let mut len = 0;
    // SAFETY: the string ends with a NUL.
    unsafe {
        while *p.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Console programs print in the OEM code page (866 on Russian Windows).
pub fn from_oem(s: &[u8]) -> String {
    let mut buf = vec![0u16; s.len()];
    // SAFETY: buf has room for one UTF-16 unit per byte, the most an OEM code page needs.
    let n = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            0,
            s.as_ptr(),
            s.len() as i32,
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}
