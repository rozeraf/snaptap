//! Diagnostics for the Windows port: run on the target machine, send back win_probe.log.
//!
//! Build: cargo build --release --example win_probe --target x86_64-pc-windows-gnu

#[cfg(not(windows))]
fn main() {
    eprintln!("win_probe is Windows-only; build it with --target x86_64-pc-windows-gnu");
}

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{BufRead, Write};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use std::{fs, mem, ptr};

    type Handle = isize;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt: Point,
        private: u32,
    }

    type WndProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
    type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

    #[repr(C)]
    struct WndClass {
        style: u32,
        wndproc: Option<WndProc>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: Handle,
        icon: Handle,
        cursor: Handle,
        background: Handle,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    struct KbdLlHook {
        vk: u32,
        scan: u32,
        flags: u32,
        time: u32,
        extra: usize,
    }

    #[repr(C)]
    struct RawInputDevice {
        usage_page: u16,
        usage: u16,
        flags: u32,
        target: Handle,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RawInputDeviceList {
        device: Handle,
        kind: u32,
    }

    #[repr(C)]
    struct RawInputHeader {
        kind: u32,
        size: u32,
        device: Handle,
        wparam: usize,
    }

    #[repr(C)]
    struct RawKeyboard {
        make_code: u16,
        flags: u16,
        reserved: u16,
        vkey: u16,
        message: u32,
        extra: u32,
    }

    #[repr(C)]
    struct RawInputKbd {
        header: RawInputHeader,
        kbd: RawKeyboard,
    }

    #[repr(C)]
    struct RidDeviceInfo {
        size: u32,
        kind: u32,
        data: [u32; 6],
    }

    #[repr(C)]
    struct KeybdInput {
        vk: u16,
        scan: u16,
        flags: u32,
        time: u32,
        extra: usize,
    }

    /// INPUT: the union is sized by MOUSEINPUT, 8 bytes larger than KEYBDINPUT.
    #[repr(C)]
    struct Input {
        kind: u32,
        ki: KeybdInput,
        _pad: [u8; 8],
    }

    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowsHookExW(id: i32, proc_: HookProc, module: Handle, thread: u32) -> Handle;
        fn UnhookWindowsHookEx(hook: Handle) -> i32;
        fn CallNextHookEx(hook: Handle, code: i32, wparam: usize, lparam: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn SetTimer(hwnd: Handle, id: usize, ms: u32, func: *const c_void) -> usize;
        fn RegisterClassW(class: *const WndClass) -> u16;
        fn CreateWindowExW(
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
        fn DefWindowProcW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn PostQuitMessage(code: i32);
        fn RegisterRawInputDevices(devices: *const RawInputDevice, n: u32, size: u32) -> i32;
        fn GetRawInputData(
            raw: isize,
            cmd: u32,
            data: *mut c_void,
            size: *mut u32,
            header: u32,
        ) -> u32;
        fn GetRawInputDeviceList(list: *mut RawInputDeviceList, n: *mut u32, size: u32) -> u32;
        fn GetRawInputDeviceInfoW(dev: Handle, cmd: u32, data: *mut c_void, size: *mut u32) -> u32;
        fn SendInput(n: u32, inputs: *const Input, size: i32) -> u32;
        fn GetKeyboardLayoutNameW(name: *mut u16) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Handle;
        fn GetCurrentProcess() -> Handle;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn CloseHandle(h: Handle) -> i32;
        fn GetStdHandle(which: u32) -> Handle;
        fn FlushConsoleInputBuffer(h: Handle) -> i32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn IsUserAnAdmin() -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(
            t: Handle,
            class: u32,
            info: *mut c_void,
            len: u32,
            ret: *mut u32,
        ) -> i32;
        fn GetSidSubAuthorityCount(sid: *const c_void) -> *const u8;
        fn GetSidSubAuthority(sid: *const c_void, n: u32) -> *const u32;
        fn RegGetValueW(
            key: Handle,
            sub: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    #[link(name = "hid")]
    unsafe extern "system" {
        fn HidD_GetProductString(dev: Handle, buf: *mut c_void, len: u32) -> u8;
    }

    const WH_KEYBOARD_LL: i32 = 13;
    const WM_KEYDOWN: usize = 0x100;
    const WM_SYSKEYDOWN: usize = 0x104;
    const WM_INPUT: u32 = 0xFF;
    const WM_TIMER: u32 = 0x113;
    const HWND_MESSAGE: Handle = -3;
    const RID_INPUT: u32 = 0x1000_0003;
    const RIDI_DEVICENAME: u32 = 0x2000_0007;
    const RIDI_DEVICEINFO: u32 = 0x2000_000b;
    const RIDEV_INPUTSINK: u32 = 0x100;
    const RIM_TYPEKEYBOARD: u32 = 1;
    const RI_KEY_BREAK: u16 = 1;
    const RI_KEY_E0: u16 = 2;
    const LLKHF_EXTENDED: u32 = 0x01;
    const LLKHF_LOWER_IL_INJECTED: u32 = 0x02;
    const LLKHF_INJECTED: u32 = 0x10;
    const LLKHF_UP: u32 = 0x80;
    const INPUT_KEYBOARD: u32 = 1;
    const KEYEVENTF_KEYUP: u32 = 2;
    const KEYEVENTF_SCANCODE: u32 = 8;
    const HKCU: Handle = 0x8000_0001_u32 as i32 as Handle;
    const HKLM: Handle = 0x8000_0002_u32 as i32 as Handle;
    const RRF_RT_ANY: u32 = 0xFFFF;
    const STD_INPUT_HANDLE: u32 = -10_i32 as u32;
    /// Marks our own SendInput events (dwExtraInfo).
    const MAGIC: usize = 0x534E_4150;

    const SC_ENTER: u16 = 0x1C;
    const SC_F: u16 = 0x21;
    const SC_G: u16 = 0x22;
    const SC_H: u16 = 0x23;
    const SC_J: u16 = 0x24;
    const SC_LEFT: u16 = 0x4B;
    const SC_RIGHT: u16 = 0x4D;
    const STEP_TIMEOUT: Duration = Duration::from_secs(25);

    static LOG: Mutex<Option<File>> = Mutex::new(None);

    fn out(line: &str) {
        println!("{line}");
        if let Some(f) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }

    macro_rules! out {
        ($($t:tt)*) => { out(&format!($($t)*)) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn reg(root: Handle, key: &str, value: Option<&str>) -> Option<String> {
        let key = wide(key);
        let value = value.map(wide);
        let mut buf = [0u16; 512];
        let mut size = mem::size_of_val(&buf) as u32;
        let mut kind = 0u32;
        // SAFETY: buffers are valid for the given sizes.
        let r = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                value.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
                RRF_RT_ANY,
                &mut kind,
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if r != 0 {
            return None;
        }
        Some(match kind {
            4 => format!("{} (DWORD)", u32::from(buf[0]) | (u32::from(buf[1]) << 16)),
            _ => from_wide(&buf),
        })
    }

    fn system_info() {
        out!("== System");
        let mut v = OsVersionInfo {
            size: mem::size_of::<OsVersionInfo>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            csd: [0; 128],
        };
        // SAFETY: v is a properly sized OSVERSIONINFOW.
        unsafe { RtlGetVersion(&mut v) };
        let display = reg(
            HKLM,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            Some("DisplayVersion"),
        );
        let ubr = reg(
            HKLM,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            Some("UBR"),
        );
        out!(
            "windows: {}.{}.{} {} ubr={}",
            v.major,
            v.minor,
            v.build,
            display.unwrap_or_default(),
            ubr.unwrap_or_default()
        );
        // SAFETY: no arguments.
        out!(
            "is admin (IsUserAnAdmin): {}",
            unsafe { IsUserAnAdmin() } != 0
        );
        let (elevated, integrity) = token_info();
        out!("token elevated: {elevated:?}, integrity: {integrity}");
        out!(
            "LowLevelHooksTimeout: {}",
            reg(HKCU, r"Control Panel\Desktop", Some("LowLevelHooksTimeout"))
                .unwrap_or_else(|| "not set (default)".into())
        );
        let mut klid = [0u16; 9];
        // SAFETY: KL_NAMELENGTH is 9.
        unsafe { GetKeyboardLayoutNameW(klid.as_mut_ptr()) };
        out!("keyboard layout: {}", from_wide(&klid));
        out!(
            "port 7878 free: {}",
            std::net::TcpListener::bind("127.0.0.1:7878").is_ok()
        );
        let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
        let dir = std::path::Path::new(&pd).join("snaptap-probe");
        let w = fs::create_dir_all(&dir)
            .and_then(|()| fs::write(dir.join("test"), "x"))
            .and_then(|()| fs::remove_dir_all(&dir));
        out!("write to {pd}: {w:?}");
        let edge = reg(
            HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe",
            None,
        );
        out!("msedge (App Paths): {edge:?}");
        for p in [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        ] {
            out!("  {p}: {}", std::path::Path::new(p).exists());
        }
        let wv = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
        out!(
            "WebView2 runtime: machine={:?} user={:?}",
            reg(HKLM, &format!(r"SOFTWARE\WOW6432Node\{wv}"), Some("pv")),
            reg(HKCU, &format!(r"Software\{wv}"), Some("pv"))
        );
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        for exe in [
            r"System32\schtasks.exe",
            r"System32\WindowsPowerShell\v1.0\powershell.exe",
        ] {
            out!("{exe}: {}", std::path::Path::new(&root).join(exe).exists());
        }
    }

    fn token_info() -> (Option<bool>, String) {
        let mut tok: Handle = 0;
        // SAFETY: querying our own process token.
        if unsafe { OpenProcessToken(GetCurrentProcess(), 8, &mut tok) } == 0 {
            return (None, "unknown".into());
        }
        let mut elev = 0u32;
        let mut len = 0u32;
        // SAFETY: TokenElevation (20) is a DWORD.
        let ok = unsafe { GetTokenInformation(tok, 20, (&raw mut elev).cast(), 4, &mut len) } != 0;
        let mut buf = [0u64; 16];
        // SAFETY: TokenIntegrityLevel (25) starts with a SID pointer; buf is aligned and large.
        let integrity = unsafe {
            if GetTokenInformation(tok, 25, buf.as_mut_ptr().cast(), 128, &mut len) == 0 {
                "unknown".into()
            } else {
                let sid = buf[0] as *const c_void;
                let n = *GetSidSubAuthorityCount(sid);
                let rid = *GetSidSubAuthority(sid, u32::from(n) - 1);
                let name = match rid {
                    0x1000 => "low",
                    0x2000 => "medium",
                    0x2100 => "medium+",
                    0x3000 => "high",
                    0x4000 => "system",
                    _ => "other",
                };
                format!("{name} (0x{rid:x})")
            }
        };
        // SAFETY: tok was opened above.
        unsafe { CloseHandle(tok) };
        (ok.then_some(elev != 0), integrity)
    }

    fn device_name(dev: Handle) -> String {
        let mut size = 0u32;
        // SAFETY: first call asks for the size in characters.
        unsafe { GetRawInputDeviceInfoW(dev, RIDI_DEVICENAME, ptr::null_mut(), &mut size) };
        let mut buf = vec![0u16; size as usize + 1];
        // SAFETY: buf holds size characters.
        unsafe { GetRawInputDeviceInfoW(dev, RIDI_DEVICENAME, buf.as_mut_ptr().cast(), &mut size) };
        from_wide(&buf)
    }

    fn product_string(path: &str) -> String {
        let p = wide(path);
        // SAFETY: opening with no access rights only to query HID strings.
        let h = unsafe { CreateFileW(p.as_ptr(), 0, 3, ptr::null(), 3, 0, 0) };
        if h == -1 {
            return format!("(open failed: {})", std::io::Error::last_os_error());
        }
        let mut buf = [0u16; 128];
        // SAFETY: buf is 256 bytes.
        let ok = unsafe { HidD_GetProductString(h, buf.as_mut_ptr().cast(), 256) } != 0;
        // SAFETY: h is valid.
        unsafe { CloseHandle(h) };
        if ok {
            from_wide(&buf)
        } else {
            format!(
                "(HidD_GetProductString failed: {})",
                std::io::Error::last_os_error()
            )
        }
    }

    fn devices() {
        out!("");
        out!("== Raw Input devices");
        let size = mem::size_of::<RawInputDeviceList>() as u32;
        let mut n = 0u32;
        // SAFETY: first call asks for the count.
        unsafe { GetRawInputDeviceList(ptr::null_mut(), &mut n, size) };
        let mut list = vec![RawInputDeviceList { device: 0, kind: 0 }; n as usize];
        // SAFETY: list holds n entries.
        let got = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut n, size) };
        for d in list.iter().take(got as usize) {
            let mut info = RidDeviceInfo {
                size: mem::size_of::<RidDeviceInfo>() as u32,
                kind: 0,
                data: [0; 6],
            };
            let mut isize_ = info.size;
            // SAFETY: info is a RID_DEVICE_INFO with cbSize set.
            unsafe {
                GetRawInputDeviceInfoW(
                    d.device,
                    RIDI_DEVICEINFO,
                    (&raw mut info).cast(),
                    &mut isize_,
                )
            };
            let kind = match d.kind {
                0 => format!("mouse buttons={}", info.data[1]),
                1 => format!(
                    "keyboard type={} subtype={} keys={} fkeys={}",
                    info.data[0], info.data[1], info.data[5], info.data[3]
                ),
                _ => format!(
                    "hid vid={:04x} pid={:04x} usage={:04x}:{:04x}",
                    info.data[0],
                    info.data[1],
                    info.data[3] & 0xFFFF,
                    info.data[3] >> 16
                ),
            };
            let name = device_name(d.device);
            out!("dev 0x{:x}: {kind}", d.device);
            out!("    {name}");
            out!("    product: {}", product_string(&name));
        }
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Step {
        Type,
        Swallow,
        Inject,
        Repeat,
        Arrows,
        Done,
    }

    impl Step {
        fn prompt(self) -> &'static str {
            match self {
                Step::Type => "a) Type a few letters, then press Enter.",
                Step::Swallow => "b) Press F three times (the probe swallows F).",
                Step::Inject => "c) Press G three times (the probe injects H after each G).",
                Step::Repeat => "d) Hold J for about 2 seconds, then release it.",
                Step::Arrows => "e) Press Left arrow, then Right arrow.",
                Step::Done => "",
            }
        }
        fn next(self) -> Self {
            match self {
                Step::Type => Step::Swallow,
                Step::Swallow => Step::Inject,
                Step::Inject => Step::Repeat,
                Step::Repeat => Step::Arrows,
                Step::Arrows | Step::Done => Step::Done,
            }
        }
    }

    struct State {
        start: Instant,
        step: Step,
        step_start: Instant,
        step_count: u32,
        pending: Vec<String>,
        hook: Handle,
        hook_us: Vec<u64>,
        send_us: Vec<u64>,
        f_hook_down: u32,
        f_raw: u32,
        h_hook: Vec<(u32, usize)>,
        h_raw_dev: Vec<Handle>,
        inject_raw_seq: Vec<String>,
        j_hook_downs: Vec<f64>,
        j_raw_downs: u32,
        arrows: Vec<String>,
        type_hook: Vec<(f64, u16)>,
        type_raw: Vec<(f64, u16, Handle)>,
        names: HashMap<Handle, String>,
    }

    thread_local! {
        static ST: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn ms(st: &State) -> f64 {
        st.start.elapsed().as_secs_f64() * 1000.0
    }

    fn flag_names(f: u32) -> String {
        let mut v = Vec::new();
        for (bit, n) in [
            (LLKHF_EXTENDED, "ext"),
            (LLKHF_LOWER_IL_INJECTED, "lowil"),
            (LLKHF_INJECTED, "inj"),
            (LLKHF_UP, "up"),
        ] {
            if f & bit != 0 {
                v.push(n);
            }
        }
        v.join(",")
    }

    fn inject_h() -> u64 {
        let key = |flags| Input {
            kind: INPUT_KEYBOARD,
            ki: KeybdInput {
                vk: 0,
                scan: SC_H,
                flags: KEYEVENTF_SCANCODE | flags,
                time: 0,
                extra: MAGIC,
            },
            _pad: [0; 8],
        };
        let inputs = [key(0), key(KEYEVENTF_KEYUP)];
        let t = Instant::now();
        // SAFETY: two valid INPUT structs.
        unsafe { SendInput(2, inputs.as_ptr(), mem::size_of::<Input>() as i32) };
        t.elapsed().as_micros() as u64
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: usize, lparam: isize) -> isize {
        let t0 = Instant::now();
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam as *const KbdLlHook) };
        let down = wparam == WM_KEYDOWN || wparam == WM_SYSKEYDOWN;
        let scan = k.scan as u16;
        let ext = k.flags & LLKHF_EXTENDED != 0;
        let ours = k.extra == MAGIC;
        let (swallow, inject, hook) = ST.with_borrow_mut(|st| {
            let Some(st) = st.as_mut() else { return (false, false, 0) };
            let t = ms(st);
            st.pending.push(format!(
                "  {t:10.3} ms HOOK {:4} vk=0x{:02x} sc=0x{:02x} fl=0x{:02x} [{}] extra=0x{:x} time={}",
                if down { "down" } else { "up" },
                k.vk,
                k.scan,
                k.flags,
                flag_names(k.flags),
                k.extra,
                k.time
            ));
            let mut swallow = false;
            let mut inject = false;
            match st.step {
                Step::Type if !ours => {
                    if down {
                        st.type_hook.push((t, scan));
                    }
                    // The Enter that started the test may still be released here.
                    if !down && scan == SC_ENTER && !st.type_hook.is_empty() {
                        st.step_count = 1;
                    }
                }
                Step::Swallow if scan == SC_F && !ours => {
                    swallow = true;
                    if down {
                        st.f_hook_down += 1;
                    } else {
                        st.step_count += 1;
                    }
                }
                Step::Inject if scan == SC_H && ours => st.h_hook.push((k.flags, k.extra)),
                Step::Inject if scan == SC_G && !ours => {
                    if down {
                        inject = true;
                    } else {
                        st.step_count += 1;
                    }
                }
                Step::Repeat if scan == SC_J && !ours => {
                    if down {
                        st.j_hook_downs.push(t);
                    } else {
                        st.step_count = 1;
                    }
                }
                Step::Arrows if (scan == SC_LEFT || scan == SC_RIGHT) && !ours => {
                    st.arrows.push(format!(
                        "hook {} sc=0x{scan:02x} ext={ext} vk=0x{:02x}",
                        if down { "down" } else { "up" },
                        k.vk
                    ));
                    if !down && scan == SC_RIGHT {
                        st.step_count = 1;
                    }
                }
                _ => {}
            }
            (swallow, inject, st.hook)
        });
        let _ = code;
        if inject {
            let us = inject_h();
            ST.with_borrow_mut(|st| {
                if let Some(st) = st.as_mut() {
                    st.send_us.push(us);
                }
            });
        }
        let r = if swallow {
            1
        } else {
            // SAFETY: forwarding to the next hook.
            unsafe { CallNextHookEx(hook, code, wparam, lparam) }
        };
        let us = t0.elapsed().as_micros() as u64;
        ST.with_borrow_mut(|st| {
            if let Some(st) = st.as_mut() {
                st.hook_us.push(us);
            }
        });
        r
    }

    fn on_raw_input(lparam: isize) {
        let mut raw = mem::MaybeUninit::<RawInputKbd>::zeroed();
        let mut size = mem::size_of::<RawInputKbd>() as u32;
        // SAFETY: raw is large enough for a keyboard RAWINPUT.
        let n = unsafe {
            GetRawInputData(
                lparam,
                RID_INPUT,
                raw.as_mut_ptr().cast(),
                &mut size,
                mem::size_of::<RawInputHeader>() as u32,
            )
        };
        if n == u32::MAX || n == 0 {
            return;
        }
        // SAFETY: zero-initialised and filled by GetRawInputData.
        let raw = unsafe { raw.assume_init() };
        if raw.header.kind != RIM_TYPEKEYBOARD {
            return;
        }
        let k = &raw.kbd;
        let down = k.flags & RI_KEY_BREAK == 0;
        let dev = raw.header.device;
        ST.with_borrow_mut(|st| {
            let Some(st) = st.as_mut() else { return };
            let t = ms(st);
            let name = if dev == 0 {
                "(none)".to_owned()
            } else {
                st.names.entry(dev).or_insert_with(|| device_name(dev)).clone()
            };
            st.pending.push(format!(
                "  {t:10.3} ms RAW  {:4} mk=0x{:02x} fl=0x{:x} vk=0x{:02x} extra=0x{:x} dev=0x{dev:x} {name}",
                if down { "down" } else { "up" },
                k.make_code,
                k.flags,
                k.vkey,
                k.extra
            ));
            let label = |mk| match mk {
                SC_G => "G",
                SC_H => "H",
                _ => "?",
            };
            match st.step {
                Step::Type if down => st.type_raw.push((t, k.make_code, dev)),
                Step::Swallow if k.make_code == SC_F => st.f_raw += 1,
                Step::Inject if k.make_code == SC_G || k.make_code == SC_H => {
                    st.inject_raw_seq
                        .push(format!("{}{}", label(k.make_code), if down { "v" } else { "^" }));
                    if k.make_code == SC_H {
                        st.h_raw_dev.push(dev);
                    }
                }
                Step::Repeat if k.make_code == SC_J && down => st.j_raw_downs += 1,
                Step::Arrows if k.make_code == SC_LEFT || k.make_code == SC_RIGHT => {
                    st.arrows.push(format!(
                        "raw  {} mk=0x{:02x} e0={}",
                        if down { "down" } else { "up" },
                        k.make_code,
                        k.flags & RI_KEY_E0 != 0
                    ));
                }
                _ => {}
            }
        });
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Handle,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        if msg == WM_INPUT {
            on_raw_input(lparam);
        }
        // SAFETY: default handling (also required for WM_INPUT cleanup).
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// Prints queued event lines and moves to the next step when it is done.
    fn tick() {
        let (lines, prompt) = ST.with_borrow_mut(|st| {
            let Some(st) = st.as_mut() else {
                return (Vec::new(), None);
            };
            let mut lines = mem::take(&mut st.pending);
            let needed = match st.step {
                Step::Swallow | Step::Inject => 3,
                _ => 1,
            };
            let timed_out = st.step_start.elapsed() > STEP_TIMEOUT;
            let mut prompt = None;
            if st.step != Step::Done && (st.step_count >= needed || timed_out) {
                if timed_out {
                    lines.push(format!("  (step {:?} timed out)", st.step));
                }
                st.step = st.step.next();
                st.step_start = Instant::now();
                st.step_count = 0;
                prompt = Some(st.step);
            }
            (lines, prompt)
        });
        for l in lines {
            out(&l);
        }
        match prompt {
            Some(Step::Done) => {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
            }
            Some(step) => {
                out!("");
                out!(">>> {}", step.prompt());
            }
            None => {}
        }
    }

    fn interactive() -> bool {
        // SAFETY: plain Win32 setup on this thread; all pointers outlive the calls.
        unsafe {
            let inst = GetModuleHandleW(ptr::null());
            let class = wide("snaptap_probe");
            let wc = WndClass {
                style: 0,
                wndproc: Some(wnd_proc),
                cls_extra: 0,
                wnd_extra: 0,
                instance: inst,
                icon: 0,
                cursor: 0,
                background: 0,
                menu_name: ptr::null(),
                class_name: class.as_ptr(),
            };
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
                inst,
                ptr::null(),
            );
            if hwnd == 0 {
                out!(
                    "CreateWindowExW failed: {}",
                    std::io::Error::last_os_error()
                );
                return false;
            }
            let rid = RawInputDevice {
                usage_page: 1,
                usage: 6,
                flags: RIDEV_INPUTSINK,
                target: hwnd,
            };
            if RegisterRawInputDevices(&rid, 1, mem::size_of::<RawInputDevice>() as u32) == 0 {
                out!(
                    "RegisterRawInputDevices failed: {}",
                    std::io::Error::last_os_error()
                );
            }
            let now = Instant::now();
            ST.set(Some(State {
                start: now,
                step: Step::Type,
                step_start: now,
                step_count: 0,
                pending: Vec::new(),
                hook: 0,
                hook_us: Vec::new(),
                send_us: Vec::new(),
                f_hook_down: 0,
                f_raw: 0,
                h_hook: Vec::new(),
                h_raw_dev: Vec::new(),
                inject_raw_seq: Vec::new(),
                j_hook_downs: Vec::new(),
                j_raw_downs: 0,
                arrows: Vec::new(),
                type_hook: Vec::new(),
                type_raw: Vec::new(),
                names: HashMap::new(),
            }));
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, hook_proc, inst, 0);
            if hook == 0 {
                out!(
                    "SetWindowsHookExW failed: {}",
                    std::io::Error::last_os_error()
                );
                return false;
            }
            ST.with_borrow_mut(|st| {
                if let Some(st) = st.as_mut() {
                    st.hook = hook;
                }
            });
            SetTimer(0, 0, 50, ptr::null());
            out!("");
            out!(">>> {}", Step::Type.prompt());
            let mut msg: Msg = mem::zeroed();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                if msg.message != WM_TIMER {
                    DispatchMessageW(&msg);
                }
                tick();
            }
            UnhookWindowsHookEx(hook);
        }
        true
    }

    fn stats(v: &[u64]) -> String {
        if v.is_empty() {
            return "no samples".into();
        }
        let mut s = v.to_vec();
        s.sort_unstable();
        let avg = s.iter().sum::<u64>() as f64 / s.len() as f64;
        format!(
            "n={} avg={avg:.0} µs median={} µs max={} µs",
            s.len(),
            s[s.len() / 2],
            s[s.len() - 1]
        )
    }

    fn summary() {
        ST.with_borrow(|st| {
            let Some(st) = st.as_ref() else { return };
            out!("");
            out!("== SUMMARY");
            let mut matched = Vec::new();
            for &(t, sc) in &st.type_hook {
                if let Some(&(rt, _, dev)) =
                    st.type_raw.iter().find(|&&(rt, mk, _)| mk == sc && rt >= t && rt - t < 100.0)
                {
                    matched.push((rt - t, dev));
                }
            }
            let avg = if matched.is_empty() { 0.0 } else { matched.iter().map(|m| m.0).sum::<f64>() / matched.len() as f64 };
            out!(
                "a) hook->raw correlation: {}/{} key downs matched by make code within 100 ms, avg delay {avg:.3} ms, devices {:?}",
                matched.len(),
                st.type_hook.len(),
                matched.iter().map(|m| format!("0x{:x}", m.1)).collect::<std::collections::BTreeSet<_>>()
            );
            out!(
                "b) swallowed F: hook downs={}, WM_INPUT for F={} => swallowed keys reach Raw Input: {}",
                st.f_hook_down,
                st.f_raw,
                if st.f_hook_down == 0 { "UNKNOWN" } else if st.f_raw > 0 { "YES" } else { "NO" }
            );
            out!(
                "c) injected H: hook saw {} events {:?}; extra==MAGIC in all: {}",
                st.h_hook.len(),
                st.h_hook.iter().map(|(f, _)| format!("fl=0x{f:02x}[{}]", flag_names(*f))).collect::<Vec<_>>(),
                if st.h_hook.is_empty() { "n/a".to_owned() } else { st.h_hook.iter().all(|h| h.1 == MAGIC).to_string() }
            );
            out!(
                "   raw devices for H: {:?}; raw order (v=down ^=up): {}",
                st.h_raw_dev.iter().map(|d| format!("0x{d:x}")).collect::<Vec<_>>(),
                st.inject_raw_seq.join(" ")
            );
            let gaps: Vec<String> = st
                .j_hook_downs
                .windows(2)
                .map(|w| format!("{:.0}", w[1] - w[0]))
                .collect();
            out!(
                "d) hold J: hook downs={} (1 press + repeats), raw downs={}, intervals ms: {}",
                st.j_hook_downs.len(),
                st.j_raw_downs,
                gaps.join(" ")
            );
            out!("e) arrows: {}", st.arrows.join(" | "));
            out!("f) hook proc time: {}", stats(&st.hook_us));
            out!("   SendInput time: {}", stats(&st.send_us));
        });
    }

    pub fn main() {
        let log = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("win_probe.log")))
            .unwrap_or_else(|| "win_probe.log".into());
        match File::create(&log) {
            Ok(f) => *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(f),
            Err(e) => println!("cannot create {}: {e}", log.display()),
        }
        out!("snaptap win_probe {}", env!("CARGO_PKG_VERSION"));
        system_info();
        devices();
        out!("");
        out!("== Interactive part: keep THIS window focused and follow the >>> prompts.");
        println!("Press Enter to start...");
        let stdin = std::io::stdin();
        let _ = stdin.lock().read_line(&mut String::new());
        if interactive() {
            summary();
        }
        // SAFETY: drop keys typed during the test so they don't answer the prompt below.
        unsafe { FlushConsoleInputBuffer(GetStdHandle(STD_INPUT_HANDLE)) };
        println!();
        println!("Saved to {}. Press Enter to exit.", log.display());
        let _ = stdin.lock().read_line(&mut String::new());
    }
}
