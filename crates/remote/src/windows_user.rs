//! Which user a process runs as on Windows, to check the peer of a named pipe: the pipe
//! namespace is shared by every user of the machine.

use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetLengthSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// The SID of the user process `pid` runs as, as bytes. `None` when it can't be read: the
/// process is gone, or belongs to another user whose processes we may not open. An exited
/// process stays readable while any program still holds a handle to it.
pub fn process_sid(pid: u32) -> Option<Vec<u8>> {
    // SAFETY: `OpenProcess` takes no pointers; a null handle is checked before use.
    let process = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if process.0.is_null() {
        return None;
    }
    let mut token = Handle(ptr::null_mut());
    // SAFETY: `process.0` is a valid process handle and `token.0` outlives the call.
    if unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token.0) } == 0 {
        return None;
    }
    let mut size = 0;
    // SAFETY: a size query: no buffer, and `size` outlives the call. It fails by design.
    unsafe { GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut size) };
    if (size as usize) < size_of::<TOKEN_USER>() {
        return None;
    }
    // u64 items keep the buffer aligned for TOKEN_USER.
    let mut buffer = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buffer` holds at least `size` bytes and outlives the call.
    let read = unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        )
    };
    if read == 0 {
        return None;
    }
    // SAFETY: the call filled `buffer` with a TOKEN_USER, whose SID points inside `buffer`.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    // SAFETY: `sid` is a valid SID, so it holds `GetLengthSid` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize) };
    Some(bytes.to_vec())
}

/// This process's user SID in its text form (`S-1-5-21-…`), unique on the machine unlike
/// the user name, which a local and a domain account can share.
pub fn own_sid_string() -> Option<String> {
    let mut sid = process_sid(std::process::id())?;
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: `sid` holds a valid SID; on success `text` is a LocalAlloc'd string.
    if unsafe { ConvertSidToStringSidW(sid.as_mut_ptr().cast(), &mut text) } == 0 {
        return None;
    }
    // SAFETY: `text` is a nul-terminated UTF-16 string allocated by the call above.
    let len = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
    // SAFETY: `len` u16 values were just read before the nul.
    let string = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    // SAFETY: `text` was allocated with LocalAlloc and is freed exactly once, here.
    unsafe { LocalFree(text.cast()) };
    Some(string)
}

/// Closed when dropped, if not null.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a valid handle, closed exactly once, here.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_runs_as_our_user_and_a_process_we_cannot_open_has_none() {
        let own = process_sid(std::process::id()).unwrap();
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let theirs = process_sid(pid);
        child.wait().unwrap();
        // The child may have exited before the lookup; when it was read, it is ours.
        if let Some(theirs) = theirs {
            assert_eq!(theirs, own);
        }
        // Not the exited child: another program (the CI runner, an antivirus) can still hold a
        // handle that keeps it readable. Pid 0, the idle process, can never be opened.
        assert_eq!(process_sid(0), None);
    }

    #[test]
    fn the_sid_string_is_in_text_form() {
        let sid = own_sid_string().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
    }
}
