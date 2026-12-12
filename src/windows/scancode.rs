//! Windows keyboard events in Linux key codes, and what the hook does with each.
//!
//! Pure logic without FFI so it is tested on Linux too.

use crate::core::{Ev, SnapTap};

/// Extended (E0-prefixed) scan codes and their Linux codes. Scan codes
/// without E0 equal the Linux code (1..=88); the low-level hook reports
/// NumLock with the extended flag and Pause without it.
const EXTENDED: &[(u16, u16)] = &[
    (0x1C, 96),  // KPENTER
    (0x1D, 97),  // RIGHTCTRL
    (0x35, 98),  // KPSLASH
    (0x37, 99),  // SYSRQ
    (0x38, 100), // RIGHTALT
    (0x45, 69),  // NUMLOCK
    (0x47, 102), // HOME
    (0x48, 103), // UP
    (0x49, 104), // PAGEUP
    (0x4B, 105), // LEFT
    (0x4D, 106), // RIGHT
    (0x4F, 107), // END
    (0x50, 108), // DOWN
    (0x51, 109), // PAGEDOWN
    (0x52, 110), // INSERT
    (0x53, 111), // DELETE
    (0x5B, 125), // LEFTMETA
    (0x5C, 126), // RIGHTMETA
    (0x5D, 127), // COMPOSE
];
const KEY_PAUSE: u16 = 119;

pub fn to_code(scan: u16, extended: bool) -> Option<u16> {
    if extended {
        return EXTENDED.iter().find(|e| e.0 == scan).map(|e| e.1);
    }
    match scan {
        0x45 => Some(KEY_PAUSE),
        1..=88 => Some(scan),
        _ => None,
    }
}

/// A Raw Input key. NumLock and Pause share make code 0x45 there (Pause as an
/// E1 sequence), unlike in the hook, so both are left out rather than guessed.
pub fn from_raw(make: u16, e0: bool, e1: bool) -> Option<u16> {
    if e1 || make == 0x45 {
        return None;
    }
    to_code(make, e0)
}

/// Scan code and extended flag to inject for a Linux key code.
pub fn to_scan(code: u16) -> Option<(u16, bool)> {
    if let Some(e) = EXTENDED.iter().find(|e| e.1 == code) {
        return Some((e.0, true));
    }
    (1..=88).contains(&code).then_some((code, false))
}

const KEYS: usize = 256;

/// What to do with one physical key event: let it through or swallow it,
/// and which events to inject first. Injected events reach applications
/// before the original one, so the original may only pass as the last event.
#[derive(Debug, PartialEq, Default)]
pub struct Decision {
    pub swallow: bool,
    /// (Linux code, down)
    pub inject: [Option<(u16, bool)>; 2],
}

pub struct Filter {
    tap: SnapTap<u16>,
    held: [bool; KEYS],
    out: [bool; KEYS],
    /// The held key we pressed again ourselves. The keyboard only repeats the key
    /// pressed last, so its repeats have to come from us.
    restored: Option<u16>,
}

impl Filter {
    pub fn new(pairs: &[(u16, u16)]) -> Self {
        Self {
            tap: SnapTap::new(pairs),
            held: [false; KEYS],
            out: [false; KEYS],
            restored: None,
        }
    }

    /// Forgets held keys, e.g. after the session was locked and key releases were missed.
    pub fn reset(&mut self) {
        self.tap.reset();
        self.held = [false; KEYS];
        self.out = [false; KEYS];
        self.restored = None;
    }

    pub fn key(&mut self, code: u16, down: bool) -> Decision {
        let i = usize::from(code).min(KEYS - 1);
        // The hook doesn't mark repeats: a down for a held key is one.
        let ev = match (down, self.held[i]) {
            (true, true) => Ev::Repeat,
            (true, false) => Ev::Down,
            (false, _) => Ev::Up,
        };
        self.held[i] = down;
        // With both keys of a pair held, only the active one may repeat.
        if ev == Ev::Repeat {
            return Decision {
                swallow: !self.out[i],
                ..Decision::default()
            };
        }
        // A new press takes over repeating, like on a keyboard.
        if down || self.restored == Some(code) {
            self.restored = None;
        }
        let outs = self.tap.handle(code, ev);
        let n = outs.iter().flatten().count();
        let mut d = Decision::default();
        for (k, (key, e)) in outs.into_iter().flatten().enumerate() {
            self.out[usize::from(key).min(KEYS - 1)] = e != Ev::Up;
            if k == n - 1 && key == code && e == ev {
                return d;
            }
            d.inject[k] = Some((key, e != Ev::Up));
            if e == Ev::Down && key != code {
                self.restored = Some(key);
            }
        }
        d.swallow = true;
        d
    }

    /// The key to send repeats for.
    pub fn repeating(&self) -> Option<u16> {
        self.restored
    }

    /// Whether applications see the key as down.
    pub fn is_down(&self, code: u16) -> bool {
        self.out[usize::from(code).min(KEYS - 1)]
    }

    /// Physically held keys and keys applications see as down.
    pub fn snapshot(&self) -> (Vec<u16>, Vec<u16>) {
        let codes = |v: &[bool; KEYS]| (0..KEYS as u16).filter(|&c| v[usize::from(c)]).collect();
        (codes(&self.held), codes(&self.out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys;

    const A: u16 = 30;
    const D: u16 = 32;
    const X: u16 = 45;

    fn pass() -> Decision {
        Decision::default()
    }

    #[test]
    fn every_key_round_trips() {
        for &(name, code, _) in keys::KEYS {
            let (scan, ext) = to_scan(code).unwrap_or_else(|| panic!("{name} has no scan code"));
            assert_eq!(to_code(scan, ext), Some(code), "{name}");
        }
        assert_eq!(to_code(0x4B, true), Some(105));
        assert_eq!(to_code(0x4B, false), Some(0x4B));
        assert_eq!(to_code(0x2A, true), None, "fake shift");
        assert_eq!(to_code(0x45, false), Some(KEY_PAUSE));
    }

    #[test]
    fn raw_input_keys() {
        assert_eq!(from_raw(0x1E, false, false), Some(A));
        assert_eq!(from_raw(0x4B, true, false), Some(105));
        assert_eq!(from_raw(0x45, false, false), None, "NumLock or Pause");
        assert_eq!(from_raw(0x1D, false, true), None, "Pause prefix");
        assert_eq!(from_raw(0x2A, true, false), None, "fake shift");
    }

    #[test]
    fn opposing_key_releases_the_older_one_first() {
        let mut f = Filter::new(&[(A, D)]);
        assert_eq!(f.key(A, true), pass());
        // Inject A up, then let the real D through: it arrives after the injection.
        assert_eq!(
            f.key(D, true),
            Decision {
                swallow: false,
                inject: [Some((A, false)), None]
            }
        );
        assert_eq!(f.snapshot(), (vec![A, D], vec![D]));
        assert!(!f.is_down(A) && f.is_down(D));
        // D up must come before A down, so D is swallowed and both are injected.
        assert_eq!(
            f.key(D, false),
            Decision {
                swallow: true,
                inject: [Some((D, false)), Some((A, true))]
            }
        );
        assert_eq!(f.snapshot(), (vec![A], vec![A]));
        assert_eq!(f.key(A, false), pass());
        assert_eq!(f.snapshot(), (vec![], vec![]));
    }

    #[test]
    fn only_the_active_key_repeats() {
        let mut f = Filter::new(&[(A, D)]);
        f.key(A, true);
        assert_eq!(f.key(A, true), pass(), "repeat while alone");
        f.key(D, true);
        let swallowed = Decision {
            swallow: true,
            inject: [None, None],
        };
        assert_eq!(f.key(A, true), swallowed);
        assert_eq!(f.key(D, true), pass());
    }

    #[test]
    fn restored_key_repeats_until_released_or_taken_over() {
        let mut f = Filter::new(&[(A, D)]);
        f.key(A, true);
        f.key(D, true);
        assert_eq!(f.repeating(), None, "the keyboard repeats D itself");
        f.key(D, false);
        assert_eq!(f.repeating(), Some(A));
        f.key(X, false);
        assert_eq!(f.repeating(), Some(A), "another key's release");
        f.key(A, false);
        assert_eq!(f.repeating(), None);

        for takeover in [X, D] {
            let mut f = Filter::new(&[(A, D)]);
            f.key(A, true);
            f.key(D, true);
            f.key(D, false);
            f.key(takeover, true);
            assert_eq!(f.repeating(), None);
        }
    }

    #[test]
    fn unpaired_keys_pass() {
        let mut f = Filter::new(&[(A, D)]);
        assert_eq!(f.key(X, true), pass());
        assert_eq!(f.key(X, true), pass());
        assert_eq!(f.key(X, false), pass());
    }

    #[test]
    fn reset_forgets_held_keys() {
        let mut f = Filter::new(&[(A, D)]);
        f.key(A, true);
        f.reset();
        // A's release was missed; D must not bring A back on its release.
        assert_eq!(f.key(D, true), pass());
        assert_eq!(f.key(D, false), pass());
    }
}
