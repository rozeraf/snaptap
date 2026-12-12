//! Remembers where the UI's app window was and how large.
//!
//! The window belongs to the browser, which takes --window-position and --window-size only
//! when it isn't running yet. So whoever starts the browser catches the new window, before it
//! shows if possible (Opening). The daemon tracks it from then on (Tracker).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, mem, ptr, thread};

use serde::{Deserialize, Serialize};

use super::ffi::*;
use super::install::same_path;
use crate::config;

/// Chromium's windows. App windows are titled like the page, tabs get " - <browser>" added.
const CLASS: &str = "Chrome_WidgetWin_1";
const TITLE: &str = "snaptap";
/// Save once the user has finished dragging.
const SETTLED: Duration = Duration::from_secs(1);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
struct Place {
    /// Left, top, right, bottom while not maximized.
    rect: [i32; 4],
    maximized: bool,
}

fn file() -> PathBuf {
    config::path().with_file_name("window.json")
}

fn load() -> Option<Place> {
    serde_json::from_slice(&fs::read(file()).ok()?).ok()
}

/// Puts the window of a browser we are about to start in its place.
pub struct Opening {
    place: Place,
    existing: Vec<Handle>,
}

impl Opening {
    /// Call before starting the browser. None if there is no place to restore.
    pub fn prepare() -> Option<Self> {
        Some(Self {
            place: load()?,
            existing: browser_windows(),
        })
    }

    /// Call right after starting the browser; returns once its window is in place.
    pub fn finish(self, browser: &Path) {
        // SAFETY: plain calls; only this thread is switched, and back again.
        let old = unsafe { SetThreadDpiAwarenessContext(DPI_PER_MONITOR_V2) };
        if let Some(hwnd) = self.wait_for_window(browser) {
            self.settle(hwnd);
        }
        unsafe { SetThreadDpiAwarenessContext(old) };
    }

    fn wait_for_window(&self, browser: &Path) -> Option<Handle> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            let new = browser_windows()
                .into_iter()
                .find(|h| !self.existing.contains(h) && belongs_to(*h, browser));
            if new.is_some() {
                return new;
            }
            thread::sleep(Duration::from_millis(2));
        }
        None
    }

    fn settle(&self, hwnd: Handle) {
        let [left, top, right, bottom] = self.place.rect;
        // SetWindowPlacement would show it too early, so it has to wait.
        // SAFETY: plain calls; a stale handle is harmless.
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                let (w, h) = (right - left, bottom - top);
                SetWindowPos(hwnd, 0, left, top, w, h, SWP_ONLY_PLACE);
            }
            let start = Instant::now();
            while IsWindowVisible(hwnd) == 0 {
                if IsWindow(hwnd) == 0 || start.elapsed() > Duration::from_secs(5) {
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
        // While opening, the browser may still apply its own position.
        let shown = Instant::now();
        let mut last_put: Option<Instant> = None;
        while shown.elapsed() < Duration::from_millis(500) {
            if place_of(hwnd).is_some_and(|now| now != self.place)
                && last_put.is_none_or(|t| t.elapsed() > Duration::from_millis(50))
            {
                put(hwnd, self.place);
                last_put = Some(Instant::now());
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Closes the UI's app windows. Browser tabs have other titles and stay.
pub fn close_all() {
    let (class, title) = (wide(CLASS), wide(TITLE));
    let mut hwnd = 0;
    // SAFETY: the strings outlive the calls; a handle that went away just ends the search.
    unsafe {
        loop {
            hwnd = FindWindowExW(0, hwnd, class.as_ptr(), title.as_ptr());
            if hwnd == 0 {
                return;
            }
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
}

/// Normal top-level Chromium windows, not its menus and tooltips.
fn browser_windows() -> Vec<Handle> {
    let class = wide(CLASS);
    let mut found = Vec::new();
    let mut hwnd = 0;
    // SAFETY: class outlives the calls; a handle that went away just ends the search.
    unsafe {
        loop {
            hwnd = FindWindowExW(0, hwnd, class.as_ptr(), ptr::null());
            if hwnd == 0 {
                return found;
            }
            if GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_THICKFRAME != 0 {
                found.push(hwnd);
            }
        }
    }
}

/// Other programs (Electron) use the same window class.
fn belongs_to(hwnd: Handle, exe: &Path) -> bool {
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    // SAFETY: buf holds len characters; the process handle is closed.
    let ok = unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process == 0 {
            return false;
        }
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        ok
    };
    ok && same_path(Path::new(&from_wide(&buf)), exe)
}

pub struct Tracker {
    saved: Option<Place>,
    changed: Option<(Place, Instant)>,
    /// Windows already put in place; any other one was just opened.
    seen: Vec<Handle>,
    /// A new window being put in place, and until when: while it opens, the browser may
    /// still apply its own position.
    placing: Option<(Place, Instant)>,
    class: Vec<u16>,
    title: Vec<u16>,
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            saved: load(),
            changed: None,
            seen: Vec::new(),
            placing: None,
            class: wide(CLASS),
            title: wide(TITLE),
        }
    }

    /// Call every 100 ms or so.
    pub fn tick(&mut self) {
        // SAFETY: plain Win32 calls; stale handles are harmless.
        let hwnd = unsafe {
            self.seen.retain(|&h| IsWindow(h) != 0);
            let hwnd = FindWindowW(self.class.as_ptr(), self.title.as_ptr());
            if hwnd != 0 && IsWindowVisible(hwnd) == 0 {
                return;
            }
            hwnd
        };
        if hwnd == 0 {
            if let Some((place, _)) = self.changed.take() {
                self.save(place);
            }
            return;
        }
        if !self.seen.contains(&hwnd) {
            self.seen.push(hwnd);
            self.placing = self.saved.map(|place| (place, Instant::now() + SETTLED));
        }
        let Some(now) = place_of(hwnd) else { return };
        if let Some((place, until)) = self.placing {
            if now != place {
                put(hwnd, place);
            }
            if Instant::now() >= until {
                self.placing = None;
            }
            return;
        }
        if self.saved == Some(now) {
            self.changed = None;
            return;
        }
        match self.changed {
            Some((place, since)) if place == now => {
                if since.elapsed() >= SETTLED {
                    self.changed = None;
                    self.save(now);
                }
            }
            _ => self.changed = Some((now, Instant::now())),
        }
    }

    fn save(&mut self, place: Place) {
        self.saved = Some(place);
        if let Ok(json) = serde_json::to_vec(&place)
            && let Err(e) = fs::write(file(), json)
        {
            eprintln!("Window position not remembered: {e}");
        }
    }
}

/// None while minimized.
fn place_of(hwnd: Handle) -> Option<Place> {
    // SAFETY: WINDOWPLACEMENT is plain data with its length set.
    let p = unsafe {
        let mut p: WindowPlacement = mem::zeroed();
        p.len = mem::size_of::<WindowPlacement>() as u32;
        if GetWindowPlacement(hwnd, &mut p) == 0 {
            return None;
        }
        p
    };
    (p.show != SW_SHOWMINIMIZED).then_some(Place {
        rect: p.normal,
        maximized: p.show == SW_SHOWMAXIMIZED,
    })
}

/// Windows itself moves it back into view if its monitor is gone.
fn put(hwnd: Handle, place: Place) {
    let none = || Point { x: -1, y: -1 };
    let p = WindowPlacement {
        len: mem::size_of::<WindowPlacement>() as u32,
        // Don't wait for the browser.
        flags: WPF_ASYNCWINDOWPLACEMENT,
        show: if place.maximized {
            SW_SHOWMAXIMIZED
        } else {
            SW_SHOWNORMAL as u32
        },
        min: none(),
        max: none(),
        normal: place.rect,
    };
    // SAFETY: p outlives the call.
    unsafe { SetWindowPlacement(hwnd, &p) };
}
