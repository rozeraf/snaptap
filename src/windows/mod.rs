use std::ffi::{CStr, c_char, c_void};
use std::process::ExitCode;
use std::sync::OnceLock;
use std::time::Duration;
use std::{mem, ptr, thread};

use crate::core::{Ev, SnapTap};

type Context = *mut c_void;
type Device = i32;
type Predicate = extern "C" fn(Device) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyStroke {
    code: u16,
    state: u16,
    information: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Stroke {
    raw: [u8; 32],
}

const FILTER_KEY_ALL: u16 = 0xFFFF;
const KEY_UP_BIT: u16 = 0x01;
const KEY_E0_BIT: u16 = 0x02;

mod sc {
    pub const W: u16 = 0x11;
    pub const A: u16 = 0x1E;
    pub const S: u16 = 0x1F;
    pub const D: u16 = 0x20;
    pub const UP: u16 = 0x48;
    pub const DOWN: u16 = 0x50;
    pub const LEFT: u16 = 0x4B;
    pub const RIGHT: u16 = 0x4D;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn GetConsoleWindow() -> *mut c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
}

const SW_HIDE: i32 = 0;

struct Api {
    create: unsafe extern "C" fn() -> Context,
    destroy: unsafe extern "C" fn(Context),
    set_filter: unsafe extern "C" fn(Context, Predicate, u16),
    wait: unsafe extern "C" fn(Context) -> Device,
    receive: unsafe extern "C" fn(Context, Device, *mut Stroke, u32) -> i32,
    send: unsafe extern "C" fn(Context, Device, *const Stroke, u32) -> i32,
    is_keyboard: unsafe extern "C" fn(Device) -> i32,
}

static API: OnceLock<Api> = OnceLock::new();

fn load() -> Result<Api, String> {
    // SAFETY: loading a DLL by name.
    let h = unsafe { LoadLibraryA(c"interception.dll".as_ptr()) };
    if h.is_null() {
        return Err("Cannot load interception.dll".into());
    }

    fn sym(h: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
        // SAFETY: h is a valid module handle.
        let p = unsafe { GetProcAddress(h, name.as_ptr()) };
        if p.is_null() {
            return Err(format!("Missing: {}", name.to_string_lossy()));
        }
        Ok(p)
    }

    // SAFETY: signatures match interception.h.
    unsafe {
        Ok(Api {
            create: mem::transmute(sym(h, c"interception_create_context")?),
            destroy: mem::transmute(sym(h, c"interception_destroy_context")?),
            set_filter: mem::transmute(sym(h, c"interception_set_filter")?),
            wait: mem::transmute(sym(h, c"interception_wait")?),
            receive: mem::transmute(sym(h, c"interception_receive")?),
            send: mem::transmute(sym(h, c"interception_send")?),
            is_keyboard: mem::transmute(sym(h, c"interception_is_keyboard")?),
        })
    }
}

extern "C" fn is_kbd(d: Device) -> i32 {
    match API.get() {
        // SAFETY: function loaded from interception.dll.
        Some(api) => unsafe { (api.is_keyboard)(d) },
        None => 0,
    }
}

pub fn run() -> ExitCode {
    let hidden = std::env::args().nth(1).as_deref() == Some("--hidden");
    if hidden {
        // SAFETY: plain Win32 calls; a null console window is checked.
        unsafe {
            let hwnd = GetConsoleWindow();
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    let api = match load() {
        Ok(api) => API.get_or_init(|| api),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    if !hidden {
        println!("Snap Tap active. Ctrl+C to stop.");
    }

    // The driver context can disappear after sleep, device reconnects or a
    // driver reset. Recreate it instead of exiting.
    loop {
        // SAFETY: all calls go to interception.dll with a valid context.
        unsafe {
            let ctx = (api.create)();
            if ctx.is_null() {
                if !hidden {
                    eprintln!(
                        "Context failed (is the Interception driver installed?); retrying in 2 s."
                    );
                }
                thread::sleep(Duration::from_secs(2));
                continue;
            }
            (api.set_filter)(ctx, is_kbd, FILTER_KEY_ALL);
            run_context(api, ctx);
            (api.destroy)(ctx);
        }
    }
}

/// Forwards strokes until the context stops delivering them.
///
/// # Safety
/// `ctx` must be a valid Interception context created by `api`.
unsafe fn run_context(api: &Api, ctx: Context) {
    let mut tap = SnapTap::new(&[
        ((sc::A, false), (sc::D, false)),
        ((sc::W, false), (sc::S, false)),
        ((sc::LEFT, true), (sc::RIGHT, true)),
        ((sc::UP, true), (sc::DOWN, true)),
    ]);

    let mut stroke = Stroke { raw: [0; 32] };
    // SAFETY: guaranteed by the caller.
    unsafe {
        loop {
            let dev = (api.wait)(ctx);
            if (api.receive)(ctx, dev, &mut stroke, 1) <= 0 {
                break;
            }

            if (api.is_keyboard)(dev) == 0 {
                (api.send)(ctx, dev, &stroke, 1);
                continue;
            }

            let ks: KeyStroke = ptr::read_unaligned(stroke.raw.as_ptr().cast());
            let key = (ks.code, ks.state & KEY_E0_BIT != 0);
            let ev = if ks.state & KEY_UP_BIT == 0 {
                Ev::Down
            } else {
                Ev::Up
            };

            for (k, e) in tap.handle(key, ev).into_iter().flatten() {
                if k == key {
                    // Same key in the same direction: forward the original stroke untouched.
                    (api.send)(ctx, dev, &stroke, 1);
                    continue;
                }
                let synth = KeyStroke {
                    code: k.0,
                    state: (if e == Ev::Up { KEY_UP_BIT } else { 0 })
                        | (if k.1 { KEY_E0_BIT } else { 0 }),
                    information: 0,
                };
                let mut s = Stroke { raw: [0; 32] };
                ptr::write_unaligned(s.raw.as_mut_ptr().cast(), synth);
                (api.send)(ctx, dev, &s, 1);
            }
        }
    }
}
