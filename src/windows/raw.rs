//! Raw Input: the keyboard list for the UI and which device sent a key.
//!
//! The hook can't tell devices apart; Raw Input can, and it sees what the hook
//! let through about 0.25 ms later, which also tells whether the hook still runs.

use std::{io, mem, ptr};

use super::device_id;
use super::ffi::*;
use crate::web::DeviceInfo;

/// Keyboards without a USB/Bluetooth id (built-in PS/2 ones) share this id.
const BUILTIN_ID: &str = "0000:0000";

/// Delivers keyboard WM_INPUT and WM_INPUT_DEVICE_CHANGE to `hwnd`, also in the background.
pub fn register(hwnd: Handle) -> io::Result<()> {
    let dev = RawInputDevice {
        usage_page: 1,
        usage: 6,
        flags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
        target: hwnd,
    };
    // SAFETY: one valid RAWINPUTDEVICE.
    let ok = unsafe { RegisterRawInputDevices(&dev, 1, mem::size_of::<RawInputDevice>() as u32) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A key event: (device, make code, RI_KEY_* flags). Device 0 means injected.
pub fn read(lparam: isize) -> Option<(Handle, u16, u16)> {
    let mut raw = mem::MaybeUninit::<RawInputKbd>::zeroed();
    let mut size = mem::size_of::<RawInputKbd>() as u32;
    // SAFETY: raw has room for size bytes; lparam is the HRAWINPUT of a WM_INPUT.
    let got = unsafe {
        GetRawInputData(
            lparam,
            RID_INPUT,
            raw.as_mut_ptr().cast(),
            &mut size,
            mem::size_of::<RawInputHeader>() as u32,
        )
    };
    if got == u32::MAX || got == 0 {
        return None;
    }
    // SAFETY: zero-initialised and filled by GetRawInputData.
    let raw = unsafe { raw.assume_init() };
    (raw.header.kind == RIM_TYPEKEYBOARD).then_some((
        raw.header.device,
        raw.kbd.make_code,
        raw.kbd.flags,
    ))
}

pub fn device_name(dev: Handle) -> String {
    let mut size = 0u32;
    // SAFETY: the first call asks for the size in characters.
    unsafe { GetRawInputDeviceInfoW(dev, RIDI_DEVICENAME, ptr::null_mut(), &mut size) };
    let mut buf = vec![0u16; size as usize + 1];
    // SAFETY: buf holds size characters.
    unsafe { GetRawInputDeviceInfoW(dev, RIDI_DEVICENAME, buf.as_mut_ptr().cast(), &mut size) };
    from_wide(&buf)
}

fn product_string(path: &str) -> Option<String> {
    let p = wide(path);
    // SAFETY: opened with no access rights, only to read HID strings.
    let h = unsafe {
        CreateFileW(
            p.as_ptr(),
            0,
            FILE_SHARE_READ_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        )
    };
    if h == INVALID_HANDLE {
        return None;
    }
    let mut buf = [0u16; 128];
    // SAFETY: buf is 256 bytes; h is valid until closed below.
    let ok = unsafe { HidD_GetProductString(h, buf.as_mut_ptr().cast(), 256) } != 0;
    // SAFETY: h is valid.
    unsafe { CloseHandle(h) };
    let name = from_wide(&buf).trim().to_owned();
    (ok && !name.is_empty()).then_some(name)
}

/// Connected keyboards, their collections grouped by vendor:product.
pub fn keyboards() -> Vec<DeviceInfo> {
    let size = mem::size_of::<RawInputDeviceList>() as u32;
    let mut n = 0u32;
    // SAFETY: the first call asks for the count.
    unsafe { GetRawInputDeviceList(ptr::null_mut(), &mut n, size) };
    let mut list = vec![RawInputDeviceList { device: 0, kind: 0 }; n as usize];
    // SAFETY: list holds n entries.
    let got = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut n, size) };
    let got = if got == u32::MAX { 0 } else { got as usize };

    let mut devices: Vec<DeviceInfo> = Vec::new();
    for d in list.iter().take(got).filter(|d| d.kind == RIM_TYPEKEYBOARD) {
        let path = device_name(d.device);
        let id = device_id(&path).unwrap_or_else(|| BUILTIN_ID.to_owned());
        match devices.iter_mut().find(|x| x.id == id) {
            Some(x) => x.nodes.push(path),
            None => devices.push(DeviceInfo {
                name: product_string(&path).unwrap_or_else(|| {
                    if id == BUILTIN_ID {
                        "Built-in keyboard"
                    } else {
                        "Keyboard"
                    }
                    .to_owned()
                }),
                id,
                nodes: vec![path],
                grabbed: true,
                via: false,
            }),
        }
    }
    devices
}
