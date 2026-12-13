//! Snap tap through a low-level keyboard hook (WH_KEYBOARD_LL) and SendInput.
//!
//! The hook runs on the main thread's message loop and must return quickly:
//! Windows drops a hook that exceeds LowLevelHooksTimeout (1 ms on some
//! "tuned" systems). So the hook only decides and injects; the web UI is
//! updated afterwards from a posted message, and config/enable/quit are
//! picked up by a 100 ms timer.

use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{io, mem, ptr, thread};

use super::data;
use super::ffi::*;
use super::install::{self, open_ui};
use super::raw;
use super::scancode::{self, Decision, Filter};
use super::tray;
use crate::config::{self, Config};
use crate::keys;
use crate::web::{self, Shared};

/// Marks our own SendInput events (dwExtraInfo) so the hook lets them through.
const MAGIC: usize = 0x534E_4150;
const WM_PUBLISH: u32 = WM_APP + 1;
/// A broken mapping must not turn every key press into a hook reinstall.
const REHOOK_EVERY: Duration = Duration::from_secs(5);
/// Raw Input reports a key well under a millisecond after the hook has seen it.
const HOOK_SILENCE: Duration = Duration::from_millis(500);

struct State {
    shared: Arc<Shared>,
    thread: u32,
    instance: Handle,
    hook: Handle,
    last_rehook: Option<Instant>,
    filter: Filter,
    /// Keys held according to Raw Input, to tell presses from repeats.
    raw_held: [bool; 256],
    devices_dirty: bool,
    enabled: bool,
    applied_rev: Option<u64>,
    publish_pending: bool,
    /// The key we repeat and its timer, see Filter::repeating.
    repeat: Option<(u16, usize)>,
    last_live: (Vec<u16>, Vec<u16>),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// When Windows last called the hook, for any event.
    static LAST_HOOK: Cell<Option<Instant>> = const { Cell::new(None) };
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
        LAST_HOOK.set(Some(Instant::now()));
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

/// The user's keyboard settings: delay before repeating and time between repeats, in ms.
fn repeat_timing() -> (u32, u32) {
    let (mut delay, mut speed) = (1u32, 31u32);
    // SAFETY: both values are DWORD-sized.
    unsafe {
        SystemParametersInfoW(SPI_GETKEYBOARDDELAY, 0, (&raw mut delay).cast(), 0);
        SystemParametersInfoW(SPI_GETKEYBOARDSPEED, 0, (&raw mut speed).cast(), 0);
    }
    // Delay 0..=3 is 250..1000 ms, speed 0..=31 is 2.5..30 per second. Timers fire on the
    // next 15.6 ms tick; 3 ms less makes 33 ms two ticks, as keyboards do, and not three.
    let interval = 31_000 / (78 + 852 * speed.min(31) / 31) - 3;
    (250 * (delay.min(3) + 1), interval)
}

fn install_hook(instance: Handle) -> Handle {
    // SAFETY: the hook procedure stays valid for the life of the process.
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, hook_proc, instance, 0) }
}

impl State {
    fn publish(&mut self) {
        self.publish_pending = false;
        self.arm_repeat();
        let snapshot = self.filter.snapshot();
        if snapshot != self.last_live {
            self.shared.set_live(&snapshot.0, &snapshot.1, None);
            self.last_live = snapshot;
        }
    }

    fn arm_repeat(&mut self) {
        let want = self.filter.repeating();
        if want == self.repeat.map(|(code, _)| code) {
            return;
        }
        // SAFETY: timers of this thread.
        unsafe {
            if let Some((_, timer)) = self.repeat {
                KillTimer(0, timer);
            }
            self.repeat = want.map(|code| (code, SetTimer(0, 0, repeat_timing().0, ptr::null())));
        }
    }

    /// The key to repeat now if `timer` is the repeat timer.
    fn repeat_due(&mut self, timer: usize) -> Option<u16> {
        let (code, _) = self.repeat.filter(|&(_, t)| t == timer)?;
        // SAFETY: changes our own timer from the initial delay to the repeat rate.
        unsafe { SetTimer(0, timer, repeat_timing().1, ptr::null()) };
        (self.filter.repeating() == Some(code)).then_some(code)
    }

    /// A key that reached Raw Input from a real keyboard, after the hook let it through.
    fn on_raw(&mut self, dev: Handle, make: u16, flags: u16) {
        let Some(code) = scancode::from_raw(make, flags & RI_KEY_E0 != 0, flags & RI_KEY_E1 != 0)
        else {
            return;
        };
        let down = flags & RI_KEY_BREAK == 0;
        let i = usize::from(code).min(self.raw_held.len() - 1);
        let pressed = down && !self.raw_held[i];
        self.raw_held[i] = down;
        // The hook is called first; if it hasn't been lately, Windows has dropped it (it does
        // so silently when the hook exceeds LowLevelHooksTimeout). Time, not key state: the
        // hook may already have handled the next event of a quick tap.
        if LAST_HOOK.get().is_none_or(|t| t.elapsed() > HOOK_SILENCE) {
            self.rehook();
        }
        if pressed {
            let snapshot = self.filter.snapshot();
            let path = raw::device_name(dev);
            self.shared
                .set_live(&snapshot.0, &snapshot.1, Some((&path, code)));
            self.last_live = snapshot;
        }
    }

    fn rehook(&mut self) {
        if self.last_rehook.is_some_and(|t| t.elapsed() < REHOOK_EVERY) {
            return;
        }
        self.last_rehook = Some(Instant::now());
        // SAFETY: self.hook is ours (or 0, which simply fails).
        unsafe { UnhookWindowsHookEx(self.hook) };
        self.hook = install_hook(self.instance);
        self.filter.reset();
        if self.hook == 0 {
            eprintln!(
                "Keyboard hook lost and cannot be reinstalled: {}",
                io::Error::last_os_error()
            );
        } else {
            eprintln!(
                "Keyboard hook missed a key (dropped by Windows?); reinstalled. \
                 Check LowLevelHooksTimeout in HKCU\\Control Panel\\Desktop."
            );
        }
    }

    /// Applies changes from the web UI. Returns false when asked to quit.
    fn sync(&mut self) -> bool {
        let (quit, enabled, rev, cfg) = {
            let s = self.shared.lock();
            let changed = self.applied_rev != Some(s.config_rev);
            (
                s.quit,
                s.config.enabled,
                s.config_rev,
                changed.then(|| s.config.clone()),
            )
        };
        if quit {
            println!("Stop requested.");
            return false;
        }
        if let Some(cfg) = cfg {
            self.applied_rev = Some(rev);
            self.filter = Filter::new(&pairs(&cfg));
            println!("Config applied: {} pair(s)", cfg.pairs.len());
        }
        if self.devices_dirty {
            self.devices_dirty = false;
            self.shared.lock().devices = raw::keyboards();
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
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        match msg {
            // Lock screen, user switch, etc.: key releases may have gone to another desktop.
            WM_WTSSESSION_CHANGE => {
                s.filter.reset();
                s.raw_held = [false; 256];
            }
            WM_INPUT_DEVICE_CHANGE => s.devices_dirty = true,
            WM_INPUT => {
                if let Some((dev, make, flags)) = raw::read(lparam)
                    && dev != 0
                {
                    s.on_raw(dev, make, flags);
                }
            }
            _ => {}
        }
    });
    // SAFETY: default handling.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A hidden window for session change notifications and Raw Input.
fn message_window(instance: Handle) -> io::Result<Handle> {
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
        if hwnd == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(hwnd)
    }
}

/// `interactive`: started by the user, so open the web UI.
pub fn run(interactive: bool) -> ExitCode {
    let config_path = config::path();
    let shared = match Shared::new(Config::load(&config_path), config_path) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("Cannot create an access token: {e}");
            return ExitCode::FAILURE;
        }
    };
    // A second instance would install a second hook; the port tells us one is running.
    if !web::spawn(shared.clone()) {
        eprintln!("snaptap seems to be running already: {}", web::url());
        if interactive {
            open_ui();
            return ExitCode::SUCCESS;
        }
        return ExitCode::FAILURE;
    }
    if let Err(e) = data::save_token(&shared.token) {
        eprintln!("The web UI can't be opened, its token was not saved: {e}");
    }
    if interactive {
        thread::spawn(open_ui);
    } else {
        println!("Web UI: {}", web::url());
    }

    // SAFETY: plain Win32 calls on this thread.
    let (instance, thread) = unsafe { (GetModuleHandleW(ptr::null()), GetCurrentThreadId()) };
    tray::spawn(shared.clone());
    // schtasks takes a while; don't delay the hook for it.
    let s = shared.clone();
    thread::spawn(move || {
        let autostart = install::autostart();
        s.lock().autostart = autostart;
    });
    STATE.set(Some(State {
        shared,
        thread,
        instance,
        hook: 0,
        last_rehook: None,
        filter: Filter::new(&[]),
        raw_held: [false; 256],
        devices_dirty: true,
        enabled: false,
        applied_rev: None,
        publish_pending: false,
        repeat: None,
        last_live: (Vec::new(), Vec::new()),
    }));
    match message_window(instance) {
        Ok(hwnd) => {
            if let Err(e) = watch_session(hwnd) {
                eprintln!(
                    "No session notifications ({e}); held keys may stick after locking the screen."
                );
            }
            if let Err(e) = raw::register(hwnd) {
                eprintln!("No Raw Input ({e}): no device activity, no hook watchdog.");
            }
        }
        Err(e) => {
            eprintln!("No message window ({e}): held keys may stick after locking the screen.")
        }
    }
    STATE.with_borrow_mut(|s| s.as_mut().map(State::sync));

    let hook = install_hook(instance);
    if hook == 0 {
        eprintln!(
            "Cannot install the keyboard hook: {}",
            io::Error::last_os_error()
        );
        tray::remove();
        return ExitCode::FAILURE;
    }
    STATE.with_borrow_mut(|s| s.as_mut().map(|s| s.hook = hook));
    println!("Snap tap active.");

    // SAFETY: standard message loop; the timer and posted messages belong to this thread.
    unsafe {
        SetTimer(0, 0, 100, ptr::null());
        let mut msg: Msg = mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            match msg.message {
                WM_TIMER => {
                    // SendInput re-enters the hook, so no borrow may be held here.
                    if let Some(code) =
                        STATE.with_borrow_mut(|s| s.as_mut()?.repeat_due(msg.wparam))
                    {
                        inject(&[Some((code, true)), None]);
                        // Released meanwhile: don't leave it pressed.
                        let down = STATE
                            .with_borrow(|s| s.as_ref().is_some_and(|s| s.filter.is_down(code)));
                        if !down {
                            inject(&[Some((code, false)), None]);
                        }
                        continue;
                    }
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
        STATE.with_borrow_mut(|s| s.as_mut().map(|s| UnhookWindowsHookEx(s.hook)));
    }
    tray::remove();
    println!("Shutting down.");
    ExitCode::SUCCESS
}
