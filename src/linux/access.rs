//! Hands the API token to the user at the screen.
//!
//! Other local users, and sandboxed apps that share the network but not /run, must not see
//! what is typed. The socket tells us who connects.

use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, mem, ptr, thread};

const SOCKET: &str = "/run/snaptap/token.sock";

/// For a daemon run by hand without root.
fn user_socket() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR").map(|dir| Path::new(&dir).join("snaptap-token.sock"))
}

fn own_uid() -> u32 {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() }
}

pub fn serve(token: String) -> io::Result<()> {
    let path = if own_uid() == 0 {
        PathBuf::from(SOCKET)
    } else {
        user_socket().ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set"))?
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Left over from an earlier run. Ours is the only one: we hold the port.
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666))?;
    thread::spawn(move || {
        for client in listener.incoming() {
            match client {
                Ok(mut s) if peer_uid(&s).is_some_and(is_allowed) => {
                    let _ = s.write_all(token.as_bytes());
                }
                Ok(_) => {}
                Err(_) => thread::sleep(Duration::from_secs(1)),
            }
        }
    });
    Ok(())
}

fn peer_uid(s: &UnixStream) -> Option<u32> {
    // SAFETY: ucred is plain data and len is its size.
    unsafe {
        let mut cred: libc::ucred = mem::zeroed();
        let mut len = mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            ptr::from_mut(&mut cred).cast(),
            &mut len,
        );
        (rc == 0).then_some(cred.uid)
    }
}

fn is_allowed(uid: u32) -> bool {
    uid == 0 || uid == own_uid() || at_a_screen(uid)
}

/// Whether the session shown on one of the seats is this user's, from the files that
/// libsystemd's sd_seat_get_active() reads.
fn at_a_screen(uid: u32) -> bool {
    let Ok(seats) = fs::read_dir("/run/systemd/seats") else {
        return false;
    };
    seats
        .flatten()
        .filter_map(|seat| fs::read_to_string(seat.path()).ok())
        .any(|seat| active_uid(&seat) == Some(uid))
}

fn active_uid(seat: &str) -> Option<u32> {
    let uid = seat.lines().find_map(|l| l.strip_prefix("ACTIVE_UID="))?;
    uid.parse().ok()
}

/// The running daemon's token.
pub fn token() -> io::Result<String> {
    let mut s = UnixStream::connect(SOCKET).or_else(|e| match user_socket() {
        Some(path) => UnixStream::connect(path),
        None => Err(e),
    })?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut token = String::new();
    s.read_to_string(&mut token)?;
    if token.is_empty() {
        return Err(io::Error::other("only for the user at the screen"));
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_user_of_a_seat() {
        let seat = "# This is private data. Do not parse.\nIS_SEAT0=1\nACTIVE=3\nACTIVE_UID=1000\nUIDS=1000 1001\n";
        assert_eq!(active_uid(seat), Some(1000));
        assert_eq!(active_uid("IS_SEAT0=1\nUIDS=1001\n"), None);
    }
}
