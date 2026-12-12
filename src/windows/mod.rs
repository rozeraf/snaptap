//! Windows: snap tap through a low-level keyboard hook, no driver needed.

#[cfg(windows)]
mod ffi;
#[cfg(windows)]
mod hook;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod raw;
pub mod scancode;
#[cfg(windows)]
mod tray;

#[cfg(windows)]
pub use install::main;

/// "vendor:product" from a device path like `\\?\HID#VID_1CA6&PID_0529&MI_00#...`.
pub fn device_id(path: &str) -> Option<String> {
    let upper = path.to_ascii_uppercase();
    let hex = |tag: &str| {
        let at = upper.find(tag)? + tag.len();
        let h = upper.get(at..at + 4)?;
        h.bytes()
            .all(|b| b.is_ascii_hexdigit())
            .then(|| h.to_ascii_lowercase())
    };
    Some(format!("{}:{}", hex("VID_")?, hex("PID_")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_id_from_path() {
        assert_eq!(
            device_id(r"\\?\HID#VID_1CA6&PID_0529&MI_00#7&25e1adb0&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}")
                .as_deref(),
            Some("1ca6:0529")
        );
        assert_eq!(
            device_id(r"\\?\hid#vid_248a&pid_5b2f#x").as_deref(),
            Some("248a:5b2f")
        );
        assert_eq!(device_id(r"\\?\ACPI#MSF0001#4&1e5d5c8&0#{884b96c3}"), None);
        assert_eq!(device_id(r"\\?\HID#VID_12G4&PID_0001#x"), None);
    }
}
