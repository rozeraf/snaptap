//! The few Win32 declarations snaptap needs, written by hand (x86_64).

use std::ffi::c_void;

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
pub const WM_WTSSESSION_CHANGE: u32 = 0x2B1;
pub const WM_APP: u32 = 0x8000;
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
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn GetCurrentThreadId() -> u32;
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

#[link(name = "hid")]
unsafe extern "system" {
    pub fn HidD_GetProductString(h: Handle, buf: *mut c_void, len: u32) -> u8;
}

#[link(name = "wtsapi32")]
unsafe extern "system" {
    pub fn WTSRegisterSessionNotification(hwnd: Handle, flags: u32) -> i32;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}
