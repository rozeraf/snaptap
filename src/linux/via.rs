//! Minimal VIA (QMK) raw HID client: finds a keyboard's VIA interface and reads
//! layer 0 of its dynamic keymap. Protocol: qmk_firmware quantum/via.{h,c}.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::keys;

const CMD_GET_PROTOCOL_VERSION: u8 = 0x01;
const CMD_DYNAMIC_KEYMAP_GET_KEYCODE: u8 = 0x04;
const CMD_UNHANDLED: u8 = 0xff;
const REPORT_LEN: usize = 32;
const TIMEOUT_MS: i32 = 500;
pub const MAX_MATRIX: usize = 32;

const UNK: u8 = 240; // KEY_UNKNOWN

/// HID keyboard usage -> Linux key code: hid_keyboard[] from drivers/hid/hid-input.c.
#[rustfmt::skip]
const HID_KEYBOARD: [u8; 256] = [
      0,  0,  0,  0, 30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38,
     50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44,  2,  3,
      4,  5,  6,  7,  8,  9, 10, 11, 28,  1, 14, 15, 57, 12, 13, 26,
     27, 43, 43, 39, 40, 41, 51, 52, 53, 58, 59, 60, 61, 62, 63, 64,
     65, 66, 67, 68, 87, 88, 99, 70,119,110,102,104,111,107,109,106,
    105,108,103, 69, 98, 55, 74, 78, 96, 79, 80, 81, 75, 76, 77, 71,
     72, 73, 82, 83, 86,127,116,117,183,184,185,186,187,188,189,190,
    191,192,193,194,134,138,130,132,128,129,131,137,133,135,136,113,
    115,114,UNK,UNK,UNK,121,UNK, 89, 93,124, 92, 94, 95,UNK,UNK,UNK,
    122,123, 90, 91, 85,UNK,UNK,UNK,UNK,UNK,UNK,UNK,111,UNK,UNK,UNK,
    UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,
    UNK,UNK,UNK,UNK,UNK,UNK,179,180,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,
    UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,
    UNK,UNK,UNK,UNK,UNK,UNK,UNK,UNK,111,UNK,UNK,UNK,UNK,UNK,UNK,UNK,
     29, 42, 56,125, 97, 54,100,126,164,166,165,163,161,115,114,113,
    150,158,159,128,136,177,178,176,142,152,173,140,UNK,UNK,UNK,UNK,
];

/// QMK keycode -> Linux key code. Basic keycodes are HID usages; modified keys
/// (LSFT(KC_A)) and layer-taps (LT(1, KC_SPC)) keep one in the low byte, in both
/// the old and the current QMK keycode ranges. Everything else (layers, macros,
/// mod-taps, RGB...) has no single key and maps to None.
fn qmk_to_linux(kc: u16) -> Option<u16> {
    let basic = match kc {
        0x0004..=0x00ff => kc,
        0x0100..=0x1fff | 0x4000..=0x4fff => kc & 0xff,
        _ => return None,
    };
    match HID_KEYBOARD[usize::from(basic)] {
        0 | UNK => None,
        code => Some(u16::from(code)),
    }
}

/// Usage Page 0xFF60 followed by Usage 0x61: QMK's raw HID interface.
fn is_via_interface(descriptor: &[u8]) -> bool {
    descriptor
        .windows(3)
        .position(|w| w == [0x06, 0x60, 0xff])
        .is_some_and(|i| descriptor[i..].windows(2).any(|w| w == [0x09, 0x61]))
}

/// "vendor:product" from a hidraw uevent line like HID_ID=0003:00001D57:0000FA60.
fn hid_id(uevent: &str) -> Option<String> {
    let value = uevent.lines().find_map(|l| l.strip_prefix("HID_ID="))?;
    let mut parts = value.split(':').skip(1);
    let last4 = |s: &str| {
        s.get(s.len().checked_sub(4)?..)
            .map(str::to_ascii_lowercase)
    };
    Some(format!(
        "{}:{}",
        last4(parts.next()?)?,
        last4(parts.next()?)?
    ))
}

/// The hidraw node of the VIA interface of device `id` ("vendor:product"), if any.
pub fn find(id: &str) -> Option<PathBuf> {
    fs::read_dir("/sys/class/hidraw")
        .ok()?
        .flatten()
        .find_map(|ent| {
            let dev = ent.path().join("device");
            if hid_id(&fs::read_to_string(dev.join("uevent")).ok()?)? != id {
                return None;
            }
            let descriptor = fs::read(dev.join("report_descriptor")).ok()?;
            is_via_interface(&descriptor).then(|| Path::new("/dev").join(ent.file_name()))
        })
}

struct Via<T>(T);

impl<T: Read + Write + AsRawFd> Via<T> {
    fn command(&mut self, args: &[u8]) -> io::Result<[u8; REPORT_LEN]> {
        // Report ID 0, then the 32-byte report starting with the command id.
        let mut req = [0u8; REPORT_LEN + 1];
        req[1..=args.len()].copy_from_slice(args);
        self.0.write_all(&req)?;

        let mut resp = [0u8; REPORT_LEN];
        // A few tries: skip a late answer to an earlier, timed-out request.
        for _ in 0..4 {
            let mut pfd = libc::pollfd {
                fd: self.0.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: single valid pollfd.
            if unsafe { libc::poll(&mut pfd, 1, TIMEOUT_MS) } <= 0 {
                break;
            }
            let n = self.0.read(&mut resp)?;
            if n > 0 && resp[0] == CMD_UNHANDLED {
                return Err(io::Error::other(
                    "keyboard does not support this VIA command",
                ));
            }
            if n >= args.len() && resp[0] == args[0] {
                return Ok(resp);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no answer from the keyboard's VIA interface",
        ))
    }

    fn keymap(&mut self, rows: usize, cols: usize) -> io::Result<Vec<Vec<Option<&'static str>>>> {
        self.command(&[CMD_GET_PROTOCOL_VERSION])?;
        (0..rows)
            .map(|row| {
                (0..cols)
                    .map(|col| {
                        let r = self.command(&[
                            CMD_DYNAMIC_KEYMAP_GET_KEYCODE,
                            0,
                            row as u8,
                            col as u8,
                        ])?;
                        let kc = u16::from_be_bytes([r[4], r[5]]);
                        Ok(qmk_to_linux(kc).and_then(keys::name))
                    })
                    .collect()
            })
            .collect()
    }
}

/// Key names on layer 0 by matrix position, None for keys that aren't a plain key.
pub fn read_keymap(
    id: &str,
    rows: usize,
    cols: usize,
) -> io::Result<Vec<Vec<Option<&'static str>>>> {
    let path = find(id).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no VIA interface found for this device",
        )
    })?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&path)?;
    Via(file).keymap(rows, cols)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::thread;

    #[test]
    fn maps_qmk_keycodes() {
        let name = |kc| qmk_to_linux(kc).and_then(keys::name);
        assert_eq!(name(0x0004), Some("KEY_A")); // KC_A
        assert_eq!(name(0x0029), Some("KEY_ESC")); // KC_ESC
        assert_eq!(name(0x00e0), Some("KEY_LEFTCTRL")); // KC_LCTL
        assert_eq!(name(0x0052), Some("KEY_UP")); // KC_UP
        assert_eq!(name(0x0059), Some("KEY_KP1")); // KC_P1
        assert_eq!(name(0x0204), Some("KEY_A")); // LSFT(KC_A)
        assert_eq!(name(0x412c), Some("KEY_SPACE")); // LT(1, KC_SPC)
        assert_eq!(name(0x0000), None); // KC_NO
        assert_eq!(name(0x0001), None); // KC_TRNS
        assert_eq!(name(0x5221), None); // MO(1)
    }

    #[test]
    fn parses_hid_id_and_descriptor() {
        assert_eq!(
            hid_id("DRIVER=hid-generic\nHID_ID=0003:00001D57:0000FA60\nHID_NAME=x").as_deref(),
            Some("1d57:fa60")
        );
        assert_eq!(hid_id("HID_NAME=x"), None);
        let qmk_raw = [0x06, 0x60, 0xff, 0x09, 0x61, 0xa1, 0x01];
        assert!(is_via_interface(&qmk_raw));
        let keyboard = [0x05, 0x01, 0x09, 0x06, 0xa1, 0x01];
        assert!(!is_via_interface(&keyboard));
    }

    /// Talks to a fake firmware over a socket pair: checks framing and byte order.
    #[test]
    fn reads_keymap_from_firmware() {
        let (host, mut fw) = UnixStream::pair().unwrap();
        // 1x2 matrix: KC_A, MO(1)
        let firmware = thread::spawn(move || {
            for _ in 0..3 {
                let mut req = [0u8; REPORT_LEN + 1];
                fw.read_exact(&mut req).unwrap();
                assert_eq!(req[0], 0, "report id");
                let mut resp = [0u8; REPORT_LEN];
                resp.copy_from_slice(&req[1..]);
                match req[1] {
                    CMD_GET_PROTOCOL_VERSION => resp[1..3].copy_from_slice(&[0x00, 0x0d]),
                    CMD_DYNAMIC_KEYMAP_GET_KEYCODE => {
                        let kc: u16 = if req[4] == 0 { 0x0004 } else { 0x5221 };
                        resp[4..6].copy_from_slice(&kc.to_be_bytes());
                    }
                    _ => resp[0] = CMD_UNHANDLED,
                }
                fw.write_all(&resp).unwrap();
            }
        });
        let map = Via(host).keymap(1, 2).unwrap();
        assert_eq!(map, vec![vec![Some("KEY_A"), None]]);
        firmware.join().unwrap();
    }
}
