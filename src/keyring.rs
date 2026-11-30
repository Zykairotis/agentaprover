//! Short-lived storage for the last sudo password, in the Linux kernel's
//! per-user keyring.
//!
//! The password never touches disk and needs no daemon: the kernel keeps it in
//! memory and deletes it when the timeout passes or the user's last session
//! ends. Every function fails soft; if the keyring is unavailable the user just
//! types the password again.

use std::ffi::CString;
use std::time::Duration;

const KEY_SPEC_USER_KEYRING: libc::c_long = -4;
const KEYCTL_REVOKE: libc::c_long = 3;
const KEYCTL_SEARCH: libc::c_long = 10;
const KEYCTL_READ: libc::c_long = 11;
const KEYCTL_SET_TIMEOUT: libc::c_long = 15;
const KEY_TYPE: &str = "user";
const KEY_DESC: &str = "agentaprover:sudo-password";

fn find() -> Option<libc::c_long> {
    let key_type = CString::new(KEY_TYPE).ok()?;
    let desc = CString::new(KEY_DESC).ok()?;
    // SAFETY: both pointers are valid NUL-terminated strings for the call.
    let id = unsafe {
        libc::syscall(
            libc::SYS_keyctl,
            KEYCTL_SEARCH,
            KEY_SPEC_USER_KEYRING,
            key_type.as_ptr(),
            desc.as_ptr(),
            0,
        )
    };
    (id >= 0).then_some(id)
}

/// The saved password, if one exists and has not expired.
pub fn load() -> Option<String> {
    let id = find()?;
    // SAFETY: a null buffer asks the kernel only for the payload length.
    let len = unsafe { libc::syscall(libc::SYS_keyctl, KEYCTL_READ, id, 0, 0) };
    if len < 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: `buf` is valid for `len` bytes.
    let read = unsafe { libc::syscall(libc::SYS_keyctl, KEYCTL_READ, id, buf.as_mut_ptr(), len) };
    if read < 0 {
        return None;
    }
    buf.truncate(read as usize);
    String::from_utf8(buf).ok()
}

/// Save `password` for `ttl`, replacing any earlier one.
pub fn save(password: &str, ttl: Duration) {
    let (Ok(key_type), Ok(desc)) = (CString::new(KEY_TYPE), CString::new(KEY_DESC)) else {
        return;
    };
    // SAFETY: the strings are NUL-terminated and the payload pointer is valid
    // for its stated length.
    let id = unsafe {
        libc::syscall(
            libc::SYS_add_key,
            key_type.as_ptr(),
            desc.as_ptr(),
            password.as_ptr(),
            password.len(),
            KEY_SPEC_USER_KEYRING,
        )
    };
    if id >= 0 {
        let seconds = ttl.as_secs().clamp(1, u32::MAX as u64);
        // SAFETY: plain integer arguments.
        unsafe { libc::syscall(libc::SYS_keyctl, KEYCTL_SET_TIMEOUT, id, seconds) };
    }
}

/// Forget the saved password.
pub fn clear() {
    if let Some(id) = find() {
        // SAFETY: plain integer arguments.
        unsafe { libc::syscall(libc::SYS_keyctl, KEYCTL_REVOKE, id) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_clears() {
        save("correct horse", Duration::from_secs(30));
        // The keyring can be unavailable in sandboxes; only assert on success.
        if let Some(saved) = load() {
            assert_eq!(saved, "correct horse");
            clear();
            assert_eq!(load(), None);
        }
    }
}
