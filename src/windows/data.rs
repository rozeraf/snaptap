//! The folders snaptap uses, and who may write there.
//!
//! The elevated snaptap writes its files to ProgramData, where any user may create folders.
//! So it only uses one that just admins can change. Paths come from the system rather than
//! from environment variables, which programs without admin rights can set for us.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, io, ptr};

use super::ffi::*;
use super::install;
use crate::config::{self, Config};

const OLD_FOLDER: &str = "snaptap.old-";

fn known_folder(id: &Guid) -> PathBuf {
    let mut path: *mut u16 = ptr::null_mut();
    // SAFETY: on success path is a NUL-terminated string, freed once after copying.
    unsafe {
        let rc = SHGetKnownFolderPath(id, 0, 0, &mut path);
        let text = if rc == 0 {
            from_ptr(path)
        } else {
            String::new()
        };
        CoTaskMemFree(path.cast());
        text.into()
    }
}

pub fn program_files() -> PathBuf {
    known_folder(&FOLDER_PROGRAM_FILES)
}

pub fn start_menu() -> PathBuf {
    known_folder(&FOLDER_COMMON_PROGRAMS)
}

pub fn public_desktop() -> PathBuf {
    known_folder(&FOLDER_PUBLIC_DESKTOP)
}

fn system_folder(get: unsafe extern "system" fn(*mut u16, u32) -> u32) -> PathBuf {
    let mut buf = [0u16; 260];
    // SAFETY: buf holds 260 characters.
    unsafe { get(buf.as_mut_ptr(), 260) };
    from_wide(&buf).into()
}

/// By full path: a bare name is searched next to our exe first, and that may be Downloads.
pub fn system_program(name: &str) -> PathBuf {
    system_folder(GetSystemDirectoryW).join(name)
}

pub fn explorer() -> PathBuf {
    system_folder(GetSystemWindowsDirectoryW).join("explorer.exe")
}

/// This process is the daemon rather than one that talks to it.
static DAEMON: AtomicBool = AtomicBool::new(false);

pub fn set_daemon() {
    DAEMON.store(true, Ordering::Relaxed);
}

/// With admin rights in the protected folder, without them in one of the user's own.
pub fn config_path() -> PathBuf {
    let (protected, own) = (protected_config(), own_config());
    if install::is_admin() {
        return protected;
    }
    if DAEMON.load(Ordering::Relaxed) {
        return own;
    }
    // That of the running daemon, which wrote its token last.
    let started = |config: &Path| {
        let token = fs::metadata(config.with_file_name("token"));
        token.and_then(|m| m.modified()).ok()
    };
    match (started(&protected), started(&own)) {
        (None, None) if install::is_present() => protected,
        (p, o) if p > o => protected,
        _ => own,
    }
}

fn protected_config() -> PathBuf {
    known_folder(&FOLDER_PROGRAM_DATA).join(r"snaptap\config.json")
}

fn own_config() -> PathBuf {
    env::var_os("SNAPTAP_CONFIG").map_or_else(
        || known_folder(&FOLDER_LOCAL_APP_DATA).join(r"snaptap\config.json"),
        PathBuf::from,
    )
}

/// Folders that protect() has put aside.
pub fn remove_old_folders() {
    let Ok(entries) = fs::read_dir(known_folder(&FOLDER_PROGRAM_DATA)) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(OLD_FOLDER) {
            // Doesn't follow links.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// For a first installation: what the user has set up while trying it out.
pub fn import_own_config() {
    let (from, to) = (own_config(), config::path());
    if from.is_file()
        && !to.exists()
        && let Err(e) = Config::load(&from).save(&to)
    {
        eprintln!("Settings not taken over: {e}");
    }
}

fn token_path() -> PathBuf {
    config::path().with_file_name("token")
}

pub fn save_token(token: &str) -> io::Result<()> {
    let path = token_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, token)
}

pub fn token() -> io::Result<String> {
    fs::read_to_string(token_path())
}

/// Of whichever snaptap may be running, with admin rights or not. Older ones need none.
pub fn tokens() -> Vec<String> {
    let found = [protected_config(), own_config()]
        .map(|config| fs::read_to_string(config.with_file_name("token")));
    found.into_iter().flatten().chain([String::new()]).collect()
}

/// The account as a SID string.
fn sid(user: &str) -> Option<String> {
    let mut sid = [0u8; 68];
    let mut domain = [0u16; 256];
    let (mut sid_len, mut domain_len, mut kind) = (68, 256, 0);
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: the buffers have the given lengths; text is freed once after copying.
    unsafe {
        let found = LookupAccountNameW(
            ptr::null(),
            wide(user).as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut sid_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut kind,
        );
        if found == 0 || ConvertSidToStringSidW(sid.as_ptr().cast(), &mut text) == 0 {
            return None;
        }
        let s = from_ptr(text);
        LocalFree(text.cast());
        Some(s)
    }
}

/// Owner and permissions as SDDL text.
fn security(dir: &Path) -> Option<String> {
    let path = wide(&dir.to_string_lossy());
    let mut sd: *mut std::ffi::c_void = ptr::null_mut();
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: the out-pointers are valid; both results are freed once.
    unsafe {
        let none = ptr::null_mut();
        let info = OWNER_AND_DACL;
        if GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            info,
            none,
            none,
            none,
            none,
            &mut sd,
        ) != 0
        {
            return None;
        }
        let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            1,
            info,
            &mut text,
            ptr::null_mut(),
        );
        LocalFree(sd);
        if ok == 0 {
            return None;
        }
        let s = from_ptr(text);
        LocalFree(text.cast());
        Some(s)
    }
}

/// Makes sure that only admins can change the data folder, and that only `user` and admins
/// can read it: the token in it gives access to what is typed. `installing`: the user may
/// have changed since the folder was made.
pub fn protect(user: &str, installing: bool) -> Result<(), String> {
    let path = config::path();
    let Some(dir) = path.parent() else {
        return Ok(());
    };
    let user_sid = || sid(user).ok_or_else(|| format!("Unknown user {user}"));
    let reader = if installing {
        user_sid()?
    } else {
        String::new()
    };
    let mut config = None;
    if let Ok(meta) = fs::symlink_metadata(dir) {
        // Only an admin can make Administrators (BA) the owner; P: nothing is inherited.
        let ours = meta.is_dir()
            && security(dir)
                .is_some_and(|s| s.starts_with("O:BA") && s.contains("D:P") && s.contains(&reader));
        if ours {
            return Ok(());
        }
        // Somebody else may control what is in it: take over the settings, which get
        // validated, and put the rest aside.
        if path.is_file() {
            config = Some(Config::load(&path));
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let old = format!("{OLD_FOLDER}{}", now.map_or(0, |d| d.as_secs()));
        // The old process may take a moment to exit and release its log.
        install::rename_patiently(dir, &dir.with_file_name(old))
            .map_err(|e| format!("Cannot replace {}: {e}", dir.display()))?;
    }
    // Full access for Administrators and SYSTEM, read for the user.
    let sddl = format!(
        "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;{})",
        user_sid()?
    );
    create_dir(dir, &sddl).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    if let Some(config) = config {
        config
            .save(&path)
            .map_err(|e| format!("Cannot save {}: {e}", path.display()))?;
    }
    Ok(())
}

/// Fails if it exists, so nobody can slip in their own.
fn create_dir(dir: &Path, sddl: &str) -> io::Result<()> {
    let mut sd = ptr::null_mut();
    // SAFETY: the strings and attributes outlive the calls; sd is freed once.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(sddl).as_ptr(),
            1,
            &mut sd,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let attributes = SecurityAttributes {
            len: size_of::<SecurityAttributes>() as u32,
            descriptor: sd,
            inherit: 0,
        };
        let ok = CreateDirectoryW(wide(&dir.to_string_lossy()).as_ptr(), &attributes);
        let result = if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
        LocalFree(sd);
        result
    }
}
