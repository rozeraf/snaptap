//! Remembers where the UI's app window was and how large.
//!
//! The window belongs to the browser, which takes --window-position and --window-size only
//! when it isn't running yet. So the daemon finds the window and moves it itself.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{fs, mem};

use serde::{Deserialize, Serialize};

use super::ffi::*;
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

pub struct Tracker {
    path: PathBuf,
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
        let path = config::path().with_file_name("window.json");
        Self {
            saved: fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok()),
            path,
            changed: None,
            seen: Vec::new(),
            placing: None,
            class: wide(CLASS),
            title: wide(TITLE),
        }
    }

    /// Call often: a new window visibly jumps to its place at the next call.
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
            && let Err(e) = fs::write(&self.path, json)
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
