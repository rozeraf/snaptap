//! Windows: snap tap through a low-level keyboard hook, no driver needed.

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
pub use ffi::GetUserDefaultUILanguage as user_language;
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

/// The folder to install to for what the user typed or picked. Always a folder of our
/// own: its permissions get changed and uninstalling removes it.
pub fn install_path(input: &str) -> Option<String> {
    let s = input.trim().trim_matches('"').replace('/', r"\");
    let s = s.trim_end_matches('\\');
    let (drive, rest) = s.split_once(':')?;
    let ok = drive.len() == 1
        && drive.bytes().all(|b| b.is_ascii_alphabetic())
        && (rest.is_empty() || rest.starts_with('\\'))
        && !rest.contains(|c: char| c.is_control() || "<>:\"|?*".contains(c))
        && rest
            .split('\\')
            .skip(1)
            .all(|p| !p.is_empty() && p != "." && p != "..");
    if !ok {
        return None;
    }
    let own = rest
        .rsplit('\\')
        .next()
        .is_some_and(|last| last.eq_ignore_ascii_case("snaptap"));
    Some(if own {
        s.to_owned()
    } else {
        format!(r"{s}\snaptap")
    })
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
    fn install_path_is_our_own_folder() {
        let p = |s| install_path(s);
        assert_eq!(
            p(r"C:\Program Files\snaptap").as_deref(),
            Some(r"C:\Program Files\snaptap")
        );
        assert_eq!(p(r"D:\Games\").as_deref(), Some(r"D:\Games\snaptap"));
        assert_eq!(
            p("\"e:/apps/SnapTap/\" ").as_deref(),
            Some(r"e:\apps\SnapTap")
        );
        assert_eq!(p(r"D:\").as_deref(), Some(r"D:\snaptap"));
        for bad in [
            "",
            "snaptap",
            r"\\server\share",
            r"C:foo",
            r"C:\a\..\b",
            r"C:\a?b",
            r"C:\\a",
            r"CD:\a",
        ] {
            assert_eq!(p(bad), None, "{bad}");
        }
    }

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
