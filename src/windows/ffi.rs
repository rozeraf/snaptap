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
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn GetCurrentThreadId() -> u32;
}

#[link(name = "wtsapi32")]
unsafe extern "system" {
    pub fn WTSRegisterSessionNotification(hwnd: Handle, flags: u32) -> i32;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
