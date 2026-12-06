//! Snap tap through a low-level keyboard hook (WH_KEYBOARD_LL) and SendInput.
//!
//! The hook runs on the main thread's message loop and must return quickly:
//! Windows drops a hook that exceeds LowLevelHooksTimeout (1 ms on some
//! "tuned" systems). So the hook only decides and injects; the web UI is
//! updated afterwards from a posted message, and config/enable/quit are
//! picked up by a 100 ms timer.

use std::cell::RefCell;
use std::process::ExitCode;
use std::sync::Arc;
use std::{io, mem, ptr};

use super::ffi::*;
use super::scancode::{self, Decision, Filter};
use crate::config::{self, Config};
use crate::keys;
use crate::web::{self, Shared};

/// Marks our own SendInput events (dwExtraInfo) so the hook lets them through.
const MAGIC: usize = 0x534E_4150;
const WM_PUBLISH: u32 = WM_APP + 1;

struct State {
    shared: Arc<Shared>,
    thread: u32,
    filter: Filter,
    enabled: bool,
    applied_rev: Option<u64>,
    publish_pending: bool,
    last_live: (Vec<u16>, Vec<u16>),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn pairs(cfg: &Config) -> Vec<(u16, u16)> {
    cfg.pairs
        .iter()
        .filter_map(|p| Some((keys::code(&p.a)?, keys::code(&p.b)?)))
        .collect()
}

fn inject(events: &[Option<(u16, bool)>; 2]) {
    let mut inputs: [Input; 2] = [const { Input::zeroed() }; 2];
    let mut n = 0;
    for &(code, down) in events.iter().flatten() {
        let Some((scan, ext)) = scancode::to_scan(code) else {
            continue;
        };
        let mut flags = KEYEVENTF_SCANCODE;
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        inputs[n] = Input {
            kind: INPUT_KEYBOARD,
            ki: KeybdInput {
                vk: 0,
                scan,
                flags,
                time: 0,
                extra: MAGIC,
            },
            pad: [0; 8],
        };
        n += 1;
    }
    if n > 0 {
        // SAFETY: the first n entries are valid INPUTs; the size matches the struct.
        unsafe { SendInput(n as u32, inputs.as_ptr(), mem::size_of::<Input>() as i32) };
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    if code == HC_ACTION {
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam as *const KbdLlHook) };
        // Our own injections re-enter this hook from inside SendInput; other
        // programs' injected input is left alone too.
        if k.extra != MAGIC && k.flags & LLKHF_INJECTED == 0 {
            let decision = scancode::to_code(k.scan as u16, k.flags & LLKHF_EXTENDED != 0)
                .and_then(|c| on_key(c, k.flags & LLKHF_UP == 0));
            // The RefCell borrow has ended here, so the re-entrant hook calls are fine.
            if let Some(d) = decision {
                inject(&d.inject);
                if d.swallow {
                    return 1;
                }
            }
        }
    }
    // SAFETY: passing the event on to the next hook.
    unsafe { CallNextHookEx(0, code, wparam, lparam) }
}

fn on_key(code: u16, down: bool) -> Option<Decision> {
    STATE.with_borrow_mut(|s| {
        let s = s.as_mut()?;
        if !s.enabled {
            return None;
        }
        let d = s.filter.key(code, down);
        if !s.publish_pending {
            s.publish_pending = true;
            // SAFETY: posting to our own thread's queue.
            unsafe { PostThreadMessageW(s.thread, WM_PUBLISH, 0, 0) };
        }
        Some(d)
    })
}

impl State {
    fn publish(&mut self) {
        self.publish_pending = false;
        let snapshot = self.filter.snapshot();
        if snapshot != self.last_live {
            self.shared.set_live(&snapshot.0, &snapshot.1, None);
            self.last_live = snapshot;
        }
    }

    /// Applies changes from the web UI. Returns false when asked to quit.
    fn sync(&mut self) -> bool {
        let (quit, enabled, rev, cfg) = {
            let s = self.shared.lock();
            let changed = self.applied_rev != Some(s.config_rev);
            (
                s.quit,
                s.enabled,
                s.config_rev,
                changed.then(|| s.config.clone()),
            )
        };
        if quit {
            println!("Kill requested from web UI.");
            return false;
        }
        if let Some(cfg) = cfg {
            self.applied_rev = Some(rev);
            self.filter = Filter::new(&pairs(&cfg));
            println!("Config applied: {} pair(s)", cfg.pairs.len());
        }
        if enabled != self.enabled {
            self.enabled = enabled;
            self.filter.reset();
            println!("Snap tap {}", if enabled { "enabled" } else { "disabled" });
        }
        self.publish();
        true
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize {
    if msg == WM_WTSSESSION_CHANGE {
        // Lock screen, user switch, etc.: key releases may have gone to another desktop.
        STATE.with_borrow_mut(|s| {
            if let Some(s) = s.as_mut() {
                s.filter.reset();
            }
        });
    }
    // SAFETY: default handling.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A hidden window, only to receive session change notifications.
fn session_window(instance: Handle) -> io::Result<()> {
    let class = wide("snaptap");
    let wc = WndClass {
        style: 0,
        wndproc: Some(wnd_proc),
        cls_extra: 0,
        wnd_extra: 0,
        instance,
        icon: 0,
        cursor: 0,
        background: 0,
        menu_name: ptr::null(),
        class_name: class.as_ptr(),
    };
    // SAFETY: wc and class outlive the calls.
    unsafe {
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            0,
            instance,
            ptr::null(),
        );
        if hwnd == 0 || WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn run() -> ExitCode {
    let config_path = config::path();
    let shared = Arc::new(Shared::new(Config::load(&config_path)));
    // A second instance would install a second hook; the port tells us one is running.
    if !web::spawn(shared.clone(), config_path) {
        eprintln!("snaptap seems to be running already: {}", web::url());
        return ExitCode::FAILURE;
    }
    println!("Web UI: {}", web::url());

    // SAFETY: plain Win32 calls on this thread.
    let (instance, thread) = unsafe { (GetModuleHandleW(ptr::null()), GetCurrentThreadId()) };
    if let Err(e) = session_window(instance) {
        eprintln!("No session notifications ({e}); held keys may stick after locking the screen.");
    }
    STATE.set(Some(State {
        shared,
        thread,
        filter: Filter::new(&[]),
        enabled: false,
        applied_rev: None,
        publish_pending: false,
        last_live: (Vec::new(), Vec::new()),
    }));
    STATE.with_borrow_mut(|s| s.as_mut().map(State::sync));

    // SAFETY: the hook procedure stays valid for the life of the process.
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, hook_proc, instance, 0) };
    if hook == 0 {
        eprintln!(
            "Cannot install the keyboard hook: {}",
            io::Error::last_os_error()
        );
        return ExitCode::FAILURE;
    }
    println!("Snap tap active. Ctrl+C to stop.");

    // SAFETY: standard message loop; the timer and posted messages belong to this thread.
    unsafe {
        SetTimer(0, 0, 100, ptr::null());
        let mut msg: Msg = mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            match msg.message {
                WM_TIMER => {
                    let keep = STATE.with_borrow_mut(|s| s.as_mut().is_none_or(State::sync));
                    if !keep {
                        PostQuitMessage(0);
                    }
                }
                WM_PUBLISH => STATE.with_borrow_mut(|s| {
                    if let Some(s) = s.as_mut() {
                        s.publish();
                    }
                }),
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
        UnhookWindowsHookEx(hook);
    }
    println!("Shutting down.");
    ExitCode::SUCCESS
}
