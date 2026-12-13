use std::ffi::{CStr, c_int};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{mem, ptr, slice, thread};

use crate::config::{self, Config};
use crate::core::{Ev, SnapTap};
use crate::keys;
use crate::web::{self, DeviceInfo, Shared};

mod access;
pub mod install;
pub mod tray;
pub mod via;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;
const EV_REP: u16 = 0x14;
const EV_MAX: usize = 0x1f;
const KEY_MAX: usize = 0x2ff;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const BUS_USB: u16 = 0x03;
const INPUT_DIR: &str = "/dev/input";
const VIRTUAL_NAME: &str = "SnapTap Virtual Keyboard";

const KEY_A: u16 = 30;
const KEY_D: u16 = 32;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;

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

const fn eviocgkey(len: usize) -> libc::Ioctl {
    ioc(IOC_READ, b'E', 0x18, len)
}

const EVIOCGID: libc::Ioctl = ioc(IOC_READ, b'E', 0x02, mem::size_of::<libc::input_id>());
const EVIOCGRAB: libc::Ioctl = ioc(IOC_WRITE, b'E', 0x90, mem::size_of::<c_int>());
const UI_SET_EVBIT: libc::Ioctl = ioc(IOC_WRITE, b'U', 100, mem::size_of::<c_int>());
const UI_SET_KEYBIT: libc::Ioctl = ioc(IOC_WRITE, b'U', 101, mem::size_of::<c_int>());
const UI_DEV_SETUP: libc::Ioctl = ioc(IOC_WRITE, b'U', 3, mem::size_of::<libc::uinput_setup>());
const UI_DEV_CREATE: libc::Ioctl = ioc(0, b'U', 1, 0);

static RUNNING: AtomicBool = AtomicBool::new(true);
static RELOAD: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: c_int) {
    RUNNING.store(false, Ordering::Relaxed);
}

extern "C" fn on_reload(_: c_int) {
    RELOAD.store(true, Ordering::Relaxed);
}

// --- device detection ---

fn test_bit(bits: &[u8], n: usize) -> bool {
    (bits[n / 8] >> (n % 8)) & 1 == 1
}

fn is_keyboard(f: &File) -> bool {
    let fd = f.as_raw_fd();
    let mut ev = [0u8; EV_MAX / 8 + 1];
    let mut key = [0u8; KEY_MAX / 8 + 1];
    let (mut rel, mut abs) = ([0u8; 2], [0u8; 8]);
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
        // These fail if the device has no such axes.
        libc::ioctl(fd, eviocgbit(EV_REL, rel.len()), rel.as_mut_ptr());
        libc::ioctl(fd, eviocgbit(EV_ABS, abs.len()), abs.as_mut_ptr());
    }
    // It also moves the pointer (X and Y axes). Our virtual keyboard can't, so grabbing it
    // would leave the user without a mouse or touchpad.
    if [rel[0], abs[0]].iter().any(|axes| axes & 0b11 == 0b11) {
        return false;
    }
    [KEY_A, KEY_D, KEY_LEFT, KEY_RIGHT]
        .iter()
        .all(|&k| test_bit(&key, k as usize))
}

fn device_name(f: &File) -> String {
    let mut name = [0u8; 256];
    // SAFETY: buffer length matches the request.
    unsafe { libc::ioctl(f.as_raw_fd(), eviocgname(name.len()), name.as_mut_ptr()) };
    let name = CStr::from_bytes_until_nul(&name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Some devices pad their names with spaces ("COMPANY  USB DEVICE  ").
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "vendor:product" in lowercase hex, the key used by the config's ignore list.
fn device_id(f: &File) -> String {
    // SAFETY: input_id is plain data; all-zero is valid.
    let mut id: libc::input_id = unsafe { mem::zeroed() };
    // SAFETY: the struct size matches the request.
    if unsafe { libc::ioctl(f.as_raw_fd(), EVIOCGID, &mut id) } < 0 {
        return String::new();
    }
    format!("{:04x}:{:04x}", id.vendor, id.product)
}

/// The keys held on a device. The kernel also drops the device's unread key events, as
/// they are older than this.
fn pressed_keys(f: &File) -> Option<[u8; KEY_MAX / 8 + 1]> {
    let mut keys = [0u8; KEY_MAX / 8 + 1];
    // SAFETY: buffer length matches the request.
    let r = unsafe { libc::ioctl(f.as_raw_fd(), eviocgkey(keys.len()), keys.as_mut_ptr()) };
    (r >= 0).then_some(keys)
}

/// Grabbing while a key is held would swallow its release, so the compositor
/// would see it stuck (e.g. the Enter that launched us). Wait up to 1 s.
fn wait_keys_released(f: &File) {
    for _ in 0..100 {
        if pressed_keys(f).is_none_or(|keys| keys.iter().all(|&b| b == 0)) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

struct Node {
    path: PathBuf,
    name: String,
    id: String,
}

struct Keyboard {
    node: Node,
    file: File,
}

enum Probe {
    Grabbed(Keyboard),
    /// A keyboard-like node whose device is in the ignore list.
    Ignored(Node),
    Skip,
}

fn probe(path: &Path, ignore: &[String]) -> Probe {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    else {
        return Probe::Skip;
    };
    if !is_keyboard(&file) {
        return Probe::Skip;
    }
    let node = Node {
        path: path.to_owned(),
        name: device_name(&file),
        id: device_id(&file),
    };
    // Our own virtual device looks like a keyboard too; grabbing it would loop events back.
    if node.name == VIRTUAL_NAME {
        return Probe::Skip;
    }
    if ignore.contains(&node.id) {
        return Probe::Ignored(node);
    }

    wait_keys_released(&file);
    // SAFETY: EVIOCGRAB takes an int argument by value.
    if unsafe { libc::ioctl(file.as_raw_fd(), EVIOCGRAB, 1 as c_int) } < 0 {
        eprintln!(
            "Cannot grab {} - add user to 'input' group or run with sudo",
            path.display()
        );
        return Probe::Skip;
    }

    println!("Grabbed: {} ({}, {})", path.display(), node.name, node.id);
    Probe::Grabbed(Keyboard { node, file })
}

fn watch_input_dir() -> Option<File> {
    // SAFETY: plain syscalls; the fd is owned by the returned File.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let f = File::from(OwnedFd::from_raw_fd(fd));
        let mask = libc::IN_CREATE | libc::IN_DELETE;
        if libc::inotify_add_watch(fd, c"/dev/input".as_ptr(), mask) < 0 {
            return None;
        }
        Some(f)
    }
}

/// Drains pending inotify events: (/dev/input/event* path, true if created, false if deleted).
fn input_dir_changes(mut ino: &File) -> Vec<(PathBuf, bool)> {
    const HDR: usize = mem::size_of::<libc::inotify_event>();
    let mut buf = [0u8; 4096];
    let mut changes = Vec::new();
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
                    let created = ev.mask & libc::IN_CREATE != 0;
                    changes.push((Path::new(INPUT_DIR).join(&*name), created));
                }
            }
            off += HDR + ev.len as usize;
        }
    }
    changes
}

// --- virtual device ---

struct Output {
    file: File,
    /// Keys currently pressed on the virtual device, so they can be released
    /// when their source device disappears or snap tap is turned off.
    down: Vec<bool>,
}

impl Output {
    fn create() -> Option<Self> {
        let Ok(file) = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
        else {
            eprintln!("Cannot open /dev/uinput. Try: sudo modprobe uinput");
            return None;
        };
        let fd = file.as_raw_fd();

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
        Some(Self {
            file,
            down: vec![false; KEY_MAX + 1],
        })
    }

    fn emit(&self, type_: u16, code: u16, value: i32) -> io::Result<()> {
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
        loop {
            match (&self.file).write(bytes) {
                Ok(n) if n == bytes.len() => return Ok(()),
                Ok(_) => return Err(io::Error::other("short write")),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let mut pfd = libc::pollfd {
                        fd: self.file.as_raw_fd(),
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    // SAFETY: single valid pollfd.
                    if unsafe { libc::poll(&mut pfd, 1, 100) } <= 0 {
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn key(&mut self, code: u16, ev: Ev) -> io::Result<()> {
        let value = match ev {
            Ev::Up => 0,
            Ev::Down => 1,
            Ev::Repeat => 2,
        };
        if let Some(d) = self.down.get_mut(code as usize) {
            match ev {
                Ev::Up => *d = false,
                Ev::Down => *d = true,
                Ev::Repeat => {}
            }
        }
        self.emit(EV_KEY, code, value)?;
        self.emit(EV_SYN, SYN_REPORT, 0)
    }

    fn release_all(&mut self) -> io::Result<()> {
        for code in set_codes(&self.down) {
            self.key(code, Ev::Up)?;
        }
        Ok(())
    }
}

// --- daemon ---

fn snap_tap(cfg: &Config) -> SnapTap<u16> {
    let pairs: Vec<(u16, u16)> = cfg
        .pairs
        .iter()
        .filter_map(|p| Some((keys::code(&p.a)?, keys::code(&p.b)?)))
        .collect();
    SnapTap::new(&pairs)
}

fn set_codes(flags: &[bool]) -> Vec<u16> {
    (0..flags.len())
        .filter(|&c| flags[c])
        .map(|c| c as u16)
        .collect()
}

struct Daemon {
    shared: Arc<Shared>,
    config_path: PathBuf,
    out: Output,
    ino: File,
    kbds: Vec<Keyboard>,
    ignored: Vec<Node>,
    ignore: Vec<String>,
    tap: SnapTap<u16>,
    enabled: bool,
    applied_rev: Option<u64>,
    /// Keys physically held on the grabbed keyboards, for the live view.
    held: Vec<bool>,
    last_live: (Vec<u16>, Vec<u16>),
}

impl Daemon {
    fn publish_devices(&self) {
        let mut devices: Vec<DeviceInfo> = Vec::new();
        let nodes = self
            .kbds
            .iter()
            .map(|k| (&k.node, true))
            .chain(self.ignored.iter().map(|n| (n, false)));
        for (node, grabbed) in nodes {
            let path = node.path.display().to_string();
            match devices.iter_mut().find(|d| d.id == node.id) {
                Some(d) => {
                    d.nodes.push(path);
                    // Interfaces of one device add suffixes ("... Keyboard"); show the base name.
                    if node.name.len() < d.name.len() {
                        d.name.clone_from(&node.name);
                    }
                }
                None => devices.push(DeviceInfo {
                    id: node.id.clone(),
                    name: node.name.clone(),
                    nodes: vec![path],
                    grabbed,
                    via: via::find(&node.id).is_some(),
                }),
            }
        }
        self.shared.lock().devices = devices;
    }

    /// Sends pressed keys to the UI when they changed or a key was just pressed.
    fn publish_live(&mut self, source: Option<(&Path, u16)>) {
        let snapshot = (set_codes(&self.held), set_codes(&self.out.down));
        if source.is_none() && snapshot == self.last_live {
            return;
        }
        let source = source.map(|(p, c)| (p.display().to_string(), c));
        self.shared.set_live(
            &snapshot.0,
            &snapshot.1,
            source.as_ref().map(|(p, c)| (p.as_str(), *c)),
        );
        self.last_live = snapshot;
    }

    fn probe_into(&mut self, path: &Path) -> bool {
        match probe(path, &self.ignore) {
            Probe::Grabbed(k) => self.kbds.push(k),
            Probe::Ignored(n) => self.ignored.push(n),
            Probe::Skip => return false,
        }
        true
    }

    /// Releases everything we hold on the virtual device and forgets key state.
    fn reset_output(&mut self) -> io::Result<()> {
        self.tap.reset();
        self.held.fill(false);
        self.out.release_all()?;
        self.publish_live(None);
        Ok(())
    }

    /// Drops all grabs and, if enabled, grabs every keyboard not in the ignore list.
    fn regrab(&mut self) -> io::Result<()> {
        // Dropping the files releases the grabs.
        self.kbds.clear();
        self.ignored.clear();
        if self.enabled {
            match fs::read_dir(INPUT_DIR) {
                Ok(entries) => {
                    for ent in entries.flatten() {
                        if ent.file_name().to_string_lossy().starts_with("event") {
                            self.probe_into(&ent.path());
                        }
                    }
                }
                Err(e) => eprintln!("Cannot open {INPUT_DIR}: {e}"),
            }
            if self.kbds.is_empty() {
                eprintln!("No keyboards found or none could be grabbed.");
            }
        }
        self.reset_output()?;
        self.publish_devices();
        Ok(())
    }

    /// Applies commands from the web UI / signals. Returns false to quit.
    fn sync(&mut self) -> io::Result<bool> {
        if RELOAD.swap(false, Ordering::Relaxed) {
            let cfg = Config::load(&self.config_path);
            self.shared.lock().set_config(cfg);
            println!("Config reloaded from {}", self.config_path.display());
        }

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
            println!("Kill requested from web UI.");
            return Ok(false);
        }

        if let Some(cfg) = cfg {
            self.applied_rev = Some(rev);
            self.tap = snap_tap(&cfg);
            println!(
                "Config applied: {} pair(s), {} ignored device(s)",
                cfg.pairs.len(),
                cfg.ignore.len()
            );
            if cfg.ignore != self.ignore {
                self.ignore = cfg.ignore;
                self.regrab()?;
            } else {
                self.reset_output()?;
            }
        }

        if enabled != self.enabled {
            self.enabled = enabled;
            self.regrab()?;
            println!("Snap tap {}", if enabled { "enabled" } else { "disabled" });
        }
        Ok(true)
    }

    /// Catches up with the keyboards after the kernel dropped events, which may have
    /// included key releases.
    fn resync(&mut self) -> io::Result<()> {
        let states: Vec<_> = self
            .kbds
            .iter()
            .filter_map(|k| pressed_keys(&k.file))
            .collect();
        let now: Vec<bool> = (0..self.held.len())
            .map(|code| states.iter().any(|keys| test_bit(keys, code)))
            .collect();
        // Releases first, so a key released meanwhile doesn't count as the opposing one.
        for ev in [Ev::Up, Ev::Down] {
            let down = ev == Ev::Down;
            for (code, &is_down) in now.iter().enumerate() {
                if is_down == down && self.held[code] != down {
                    self.held[code] = down;
                    for (code, e) in self.tap.handle(code as u16, ev).into_iter().flatten() {
                        self.out.key(code, e)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn poll_input(&mut self) -> io::Result<()> {
        let mut pfds: Vec<libc::pollfd> = std::iter::once(&self.ino)
            .chain(self.kbds.iter().map(|k| &k.file))
            .map(|f| libc::pollfd {
                fd: f.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        // SAFETY: pfds is a valid array of pollfd of the given length.
        if unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, 100) } <= 0 {
            return Ok(());
        }

        let mut dead = Vec::new();
        let mut dropped = false;
        let mut pressed: Option<(PathBuf, u16)> = None;
        let mut buf = [0u8; mem::size_of::<libc::input_event>()];
        for (i, (pfd, kbd)) in pfds[1..].iter().zip(&self.kbds).enumerate() {
            if pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                dead.push(i);
                continue;
            }
            if pfd.revents & libc::POLLIN == 0 {
                continue;
            }
            loop {
                match (&kbd.file).read(&mut buf) {
                    Ok(n) if n == buf.len() => {}
                    Err(e) if e.kind() != io::ErrorKind::WouldBlock => {
                        dead.push(i);
                        break;
                    }
                    _ => break,
                }
                // SAFETY: buf holds a full input_event written by the kernel.
                let ev: libc::input_event = unsafe { ptr::read_unaligned(buf.as_ptr().cast()) };
                match ev.type_ {
                    EV_KEY => {
                        let e = match ev.value {
                            0 => Ev::Up,
                            1 => Ev::Down,
                            _ => Ev::Repeat,
                        };
                        if let Some(h) = self.held.get_mut(ev.code as usize) {
                            match e {
                                Ev::Up => *h = false,
                                Ev::Down => *h = true,
                                Ev::Repeat => {}
                            }
                        }
                        if e == Ev::Down {
                            pressed = Some((kbd.node.path.clone(), ev.code));
                        }
                        for (code, e) in self.tap.handle(ev.code, e).into_iter().flatten() {
                            self.out.key(code, e)?;
                        }
                    }
                    EV_SYN => dropped |= ev.code == SYN_DROPPED, // we emit our own SYN
                    _ => self.out.emit(ev.type_, ev.code, ev.value)?,
                }
            }
        }

        if dropped {
            self.resync()?;
        }

        if !dead.is_empty() {
            for &i in dead.iter().rev() {
                let k = self.kbds.remove(i);
                eprintln!("Disconnected: {} ({})", k.node.path.display(), k.node.name);
            }
            self.reset_output()?;
            self.publish_devices();
        }

        if pfds[0].revents & libc::POLLIN != 0 {
            let mut changed = false;
            for (path, created) in input_dir_changes(&self.ino) {
                if !created {
                    let before = self.ignored.len();
                    self.ignored.retain(|n| n.path != path);
                    changed |= self.ignored.len() != before;
                } else if self.enabled {
                    changed |= self.probe_into(&path);
                }
            }
            if changed {
                self.publish_devices();
            }
        }

        self.publish_live(pressed.as_ref().map(|(p, c)| (p.as_path(), *c)));
        Ok(())
    }
}

pub fn run() -> ExitCode {
    // SAFETY: the handlers only touch atomics.
    unsafe {
        let stop = on_signal as extern "C" fn(c_int) as libc::sighandler_t;
        libc::signal(libc::SIGINT, stop);
        libc::signal(libc::SIGTERM, stop);
        let reload = on_reload as extern "C" fn(c_int) as libc::sighandler_t;
        libc::signal(libc::SIGHUP, reload);
    }

    let config_path = config::path();
    let shared = match Shared::new(Config::load(&config_path), config_path.clone()) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("Cannot create an access token: {e}");
            return ExitCode::FAILURE;
        }
    };

    let Some(out) = Output::create() else {
        return ExitCode::FAILURE;
    };
    // wait for virtual device to appear in /dev/input
    thread::sleep(Duration::from_millis(100));

    // Watch after the virtual device exists so its own creation isn't reported.
    let Some(ino) = watch_input_dir() else {
        eprintln!("Cannot watch {INPUT_DIR} for new devices");
        return ExitCode::FAILURE;
    };

    shared.lock().autostart = install::autostart();
    if web::spawn(shared.clone())
        && let Err(e) = access::serve(shared.token.clone())
    {
        eprintln!("Nobody can open the web UI: {e}");
    }
    println!("Web UI: {}, open it with: snaptap open", web::url());

    let mut d = Daemon {
        shared,
        config_path,
        out,
        ino,
        kbds: Vec::new(),
        ignored: Vec::new(),
        ignore: Vec::new(),
        tap: SnapTap::new(&[]),
        enabled: false,
        applied_rev: None,
        held: vec![false; KEY_MAX + 1],
        last_live: (Vec::new(), Vec::new()),
    };

    let result = (|| -> io::Result<()> {
        while RUNNING.load(Ordering::Relaxed) && d.sync()? {
            d.poll_input()?;
        }
        Ok(())
    })();

    match result {
        Ok(()) => {
            println!("Shutting down.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Virtual keyboard write failed: {e}");
            ExitCode::FAILURE
        }
    }
}
