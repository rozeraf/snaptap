use std::ffi::{CStr, c_int};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{mem, ptr, slice, thread};

use crate::core::{Ev, SnapTap};

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REP: u16 = 0x14;
const EV_MAX: usize = 0x1f;
const KEY_MAX: usize = 0x2ff;
const SYN_REPORT: u16 = 0;
const BUS_USB: u16 = 0x03;
const INPUT_DIR: &str = "/dev/input";
const VIRTUAL_NAME: &str = "SnapTap Virtual Keyboard";

const KEY_W: u16 = 17;
const KEY_A: u16 = 30;
const KEY_S: u16 = 31;
const KEY_D: u16 = 32;
const KEY_UP: u16 = 103;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_DOWN: u16 = 108;

// _IOC encoding from <asm-generic/ioctl.h>; libc doesn't provide the evdev/uinput requests.
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

const fn ioc(dir: u32, ty: u8, nr: u32, size: usize) -> libc::Ioctl {
    ((dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr) as libc::Ioctl
}

const fn eviocgbit(ev: u16, len: usize) -> libc::Ioctl {
    ioc(IOC_READ, b'E', 0x20 + ev as u32, len)
}

const fn eviocgname(len: usize) -> libc::Ioctl {
    ioc(IOC_READ, b'E', 0x06, len)
}

const EVIOCGRAB: libc::Ioctl = ioc(IOC_WRITE, b'E', 0x90, mem::size_of::<c_int>());
const UI_SET_EVBIT: libc::Ioctl = ioc(IOC_WRITE, b'U', 100, mem::size_of::<c_int>());
const UI_SET_KEYBIT: libc::Ioctl = ioc(IOC_WRITE, b'U', 101, mem::size_of::<c_int>());
const UI_DEV_SETUP: libc::Ioctl = ioc(IOC_WRITE, b'U', 3, mem::size_of::<libc::uinput_setup>());
const UI_DEV_CREATE: libc::Ioctl = ioc(0, b'U', 1, 0);

static RUNNING: AtomicBool = AtomicBool::new(true);

extern "C" fn on_signal(_: c_int) {
    RUNNING.store(false, Ordering::Relaxed);
}

// --- device detection ---

fn test_bit(bits: &[u8], n: usize) -> bool {
    (bits[n / 8] >> (n % 8)) & 1 == 1
}

fn is_keyboard(f: &File) -> bool {
    let fd = f.as_raw_fd();
    let mut ev = [0u8; EV_MAX / 8 + 1];
    let mut key = [0u8; KEY_MAX / 8 + 1];
    // SAFETY: buffers are exactly the length encoded in the request.
    unsafe {
        if libc::ioctl(fd, eviocgbit(0, ev.len()), ev.as_mut_ptr()) < 0 {
            return false;
        }
        if !test_bit(&ev, EV_KEY as usize) {
            return false;
        }
        if libc::ioctl(fd, eviocgbit(EV_KEY, key.len()), key.as_mut_ptr()) < 0 {
            return false;
        }
    }
    [KEY_A, KEY_D, KEY_LEFT, KEY_RIGHT]
        .iter()
        .all(|&k| test_bit(&key, k as usize))
}

fn device_name(f: &File) -> String {
    let mut name = [0u8; 256];
    // SAFETY: buffer length matches the request.
    unsafe { libc::ioctl(f.as_raw_fd(), eviocgname(name.len()), name.as_mut_ptr()) };
    CStr::from_bytes_until_nul(&name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn try_grab(path: &Path) -> Option<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !is_keyboard(&f) {
        return None;
    }
    let name = device_name(&f);
    // Our own virtual device looks like a keyboard too; grabbing it would loop events back.
    if name == VIRTUAL_NAME {
        return None;
    }

    // SAFETY: EVIOCGRAB takes an int argument by value.
    if unsafe { libc::ioctl(f.as_raw_fd(), EVIOCGRAB, 1 as c_int) } < 0 {
        eprintln!(
            "Cannot grab {} - add user to 'input' group or run with sudo",
            path.display()
        );
        return None;
    }

    println!("Grabbed: {} ({name})", path.display());
    Some(f)
}

fn open_keyboards() -> Vec<File> {
    let entries = match fs::read_dir(INPUT_DIR) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Cannot open {INPUT_DIR}: {e}");
            return Vec::new();
        }
    };

    entries
        .flatten()
        .filter(|ent| ent.file_name().to_string_lossy().starts_with("event"))
        .filter_map(|ent| try_grab(&ent.path()))
        .collect()
}

fn watch_input_dir() -> Option<File> {
    // SAFETY: plain syscalls; the fd is owned by the returned File.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let f = File::from(OwnedFd::from_raw_fd(fd));
        if libc::inotify_add_watch(fd, c"/dev/input".as_ptr(), libc::IN_CREATE) < 0 {
            return None;
        }
        Some(f)
    }
}

/// Drains pending inotify events and returns newly created /dev/input/event* paths.
fn created_devices(mut ino: &File) -> Vec<PathBuf> {
    const HDR: usize = mem::size_of::<libc::inotify_event>();
    let mut buf = [0u8; 4096];
    let mut paths = Vec::new();
    while let Ok(n) = ino.read(&mut buf) {
        if n == 0 {
            break;
        }
        let mut off = 0;
        while off + HDR <= n {
            // SAFETY: the kernel writes whole inotify_event records.
            let ev: libc::inotify_event =
                unsafe { ptr::read_unaligned(buf[off..].as_ptr().cast()) };
            let name_end = (off + HDR + ev.len as usize).min(n);
            if let Ok(name) = CStr::from_bytes_until_nul(&buf[off + HDR..name_end]) {
                let name = name.to_string_lossy();
                if name.starts_with("event") {
                    paths.push(Path::new(INPUT_DIR).join(&*name));
                }
            }
            off += HDR + ev.len as usize;
        }
    }
    paths
}

// --- virtual device ---

fn create_virtual() -> Option<File> {
    let Ok(f) = OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open("/dev/uinput")
    else {
        eprintln!("Cannot open /dev/uinput. Try: sudo modprobe uinput");
        return None;
    };
    let fd = f.as_raw_fd();

    // SAFETY: plain ioctls on an open uinput fd; setup struct is fully initialized.
    unsafe {
        for ev in [EV_KEY, EV_SYN, EV_REP] {
            libc::ioctl(fd, UI_SET_EVBIT, ev as c_int);
        }
        for k in 0..KEY_MAX {
            libc::ioctl(fd, UI_SET_KEYBIT, k as c_int);
        }

        let mut us: libc::uinput_setup = mem::zeroed();
        us.id.bustype = BUS_USB;
        us.id.vendor = 0x1234;
        us.id.product = 0x5678;
        for (dst, &src) in us.name.iter_mut().zip(VIRTUAL_NAME.as_bytes()) {
            *dst = src as libc::c_char;
        }

        if libc::ioctl(fd, UI_DEV_SETUP, &us) < 0 || libc::ioctl(fd, UI_DEV_CREATE) < 0 {
            eprintln!("Cannot create virtual device");
            return None;
        }
    }
    Some(f)
}

fn emit(mut out: &File, type_: u16, code: u16, value: i32) {
    // SAFETY: input_event is plain data; all-zero is valid.
    let mut ev: libc::input_event = unsafe { mem::zeroed() };
    ev.type_ = type_;
    ev.code = code;
    ev.value = value;
    // SAFETY: viewing a plain repr(C) struct as bytes.
    let bytes = unsafe {
        slice::from_raw_parts(
            ptr::from_ref(&ev).cast::<u8>(),
            mem::size_of::<libc::input_event>(),
        )
    };
    let _ = out.write(bytes);
}

fn emit_key(out: &File, code: u16, ev: Ev) {
    let value = match ev {
        Ev::Up => 0,
        Ev::Down => 1,
        Ev::Repeat => 2,
    };
    emit(out, EV_KEY, code, value);
    emit(out, EV_SYN, SYN_REPORT, 0);
}

pub fn run() -> ExitCode {
    // SAFETY: the handler only touches an atomic.
    unsafe {
        let handler = on_signal as extern "C" fn(c_int) as libc::sighandler_t;
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }

    // Closing the fds releases the grabs and destroys the virtual device.
    let mut kbds = open_keyboards();
    if kbds.is_empty() {
        eprintln!("No keyboards found or none could be grabbed.");
        return ExitCode::FAILURE;
    }

    let Some(out) = create_virtual() else {
        return ExitCode::FAILURE;
    };

    // wait for virtual device to appear in /dev/input
    thread::sleep(Duration::from_millis(100));

    // Watch after the virtual device exists so its own creation isn't reported.
    let Some(ino) = watch_input_dir() else {
        eprintln!("Cannot watch {INPUT_DIR} for new devices");
        return ExitCode::FAILURE;
    };

    let mut tap = SnapTap::new(&[
        (KEY_A, KEY_D),
        (KEY_W, KEY_S),
        (KEY_LEFT, KEY_RIGHT),
        (KEY_UP, KEY_DOWN),
    ]);

    println!("Snap Tap active. Press Ctrl+C to stop.");

    let mut buf = [0u8; mem::size_of::<libc::input_event>()];
    while RUNNING.load(Ordering::Relaxed) {
        let mut pfds: Vec<libc::pollfd> = std::iter::once(&ino)
            .chain(&kbds)
            .map(|f| libc::pollfd {
                fd: f.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();

        // SAFETY: pfds is a valid array of pollfd of the given length.
        if unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, 100) } <= 0 {
            continue;
        }

        for (pfd, mut f) in pfds[1..].iter().zip(&kbds) {
            // A disconnected device reports HUP/ERR forever, which would spin poll().
            // Exit with failure so systemd (Restart=on-failure) restarts us and re-grabs.
            if pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                eprintln!("Input device disconnected, exiting to re-grab keyboards.");
                return ExitCode::FAILURE;
            }
            if pfd.revents & libc::POLLIN == 0 {
                continue;
            }
            while matches!(f.read(&mut buf), Ok(n) if n == buf.len()) {
                // SAFETY: buf holds a full input_event written by the kernel.
                let ev: libc::input_event = unsafe { ptr::read_unaligned(buf.as_ptr().cast()) };
                match ev.type_ {
                    EV_KEY => {
                        let e = match ev.value {
                            0 => Ev::Up,
                            1 => Ev::Down,
                            _ => Ev::Repeat,
                        };
                        for (code, e) in tap.handle(ev.code, e).into_iter().flatten() {
                            emit_key(&out, code, e);
                        }
                    }
                    EV_SYN => {} // we emit our own SYN
                    _ => emit(&out, ev.type_, ev.code, ev.value),
                }
            }
        }

        if pfds[0].revents & libc::POLLIN != 0 {
            kbds.extend(created_devices(&ino).iter().filter_map(|p| try_grab(p)));
        }
    }

    println!("\nShutting down.");
    ExitCode::SUCCESS
}
