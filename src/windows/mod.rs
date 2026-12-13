//! Windows: snap tap through a low-level keyboard hook, no driver needed.

#[cfg(windows)]
mod data;
#[cfg(windows)]
mod ffi;
#[cfg(windows)]
mod hook;
#[cfg(windows)]
pub mod install;
#[cfg(windows)]
mod raw;
pub mod scancode;
#[cfg(windows)]
mod setup;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod window;

#[cfg(windows)]
pub use data::config_path;
#[cfg(windows)]
pub use ffi::{GetUserDefaultUILanguage as user_language, random};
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

/// Whether the scheduled task, as XML from schtasks, starts at logon.
pub fn starts_at_logon(task_xml: &str) -> bool {
    task_xml
        .split_once("<LogonTrigger")
        .and_then(|(_, rest)| rest.split_once("</LogonTrigger>"))
        .is_some_and(|(trigger, _)| !trigger.contains("<Enabled>false</Enabled>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logon_trigger_state() {
        let task =
            |t: &str| format!("<Task><Triggers>{t}</Triggers><Enabled>false</Enabled></Task>");
        let on = "<LogonTrigger><Enabled>true</Enabled><UserId>a</UserId></LogonTrigger>";
        assert!(starts_at_logon(&task(on)));
        assert!(starts_at_logon(&task(
            "<LogonTrigger><UserId>a</UserId></LogonTrigger>"
        )));
        assert!(!starts_at_logon(&task(&on.replace("true", "false"))));
        assert!(!starts_at_logon(&task("")));
    }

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
