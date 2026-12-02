//! Questions about other processes: whether one still runs, which program it runs, and who
//! this one runs as.

use std::ffi::{OsStr, OsString};

#[cfg(unix)]
use std::io;

/// Whether a process with `pid` may still run. Only a pid known to be free counts as gone:
/// one the check can't answer for (permission denied) counts as running.
#[cfg(unix)]
pub fn is_running(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return true;
    };
    // SAFETY: `kill` has no memory-safety preconditions; signal zero only checks that the pid
    // exists, it sends nothing.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Whether a process with `pid` may still run. Only a pid known to be free counts as gone:
/// one the check can't answer for (access denied) counts as running.
#[cfg(windows)]
pub fn is_running(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, STILL_ACTIVE,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: `OpenProcess` takes no pointers; a null handle is checked before use.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        // SAFETY: reads this thread's last error, right after the failed call.
        return unsafe { GetLastError() } != ERROR_INVALID_PARAMETER;
    }
    let mut code = 0;
    // SAFETY: `handle` is a valid process handle opened above and `code` outlives the call.
    let queried = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
    // SAFETY: `handle` is valid and closed exactly once, here.
    unsafe { CloseHandle(handle) };
    !queried || code == STILL_ACTIVE as u32
}

/// The file name of the program `pid` runs (on Linux its `comm`, cut to 15 bytes); `None`
/// when it can't be read (gone, another user's, or not supported here).
#[cfg(target_os = "linux")]
pub fn program_name(pid: u32) -> Option<OsString> {
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(comm.trim_end_matches('\n').into())
}

/// The file name of the program `pid` runs; `None` when it can't be read (gone, or
/// another user's elevated process).
#[cfg(windows)]
pub fn program_name(pid: u32) -> Option<OsString> {
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };

    /// Long enough for any path the `\\?\\` form allows.
    const MAX_IMAGE_PATH: usize = 32_768;
    // SAFETY: `OpenProcess` takes no pointers; a null handle is checked before use.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buffer = vec![0u16; MAX_IMAGE_PATH];
    let mut len = MAX_IMAGE_PATH as u32;
    // SAFETY: `handle` is valid, `buffer` holds `len` u16 values and both outlive the call.
    let queried = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut len)
    } != 0;
    // SAFETY: `handle` is valid and closed exactly once, here.
    unsafe { CloseHandle(handle) };
    if !queried {
        return None;
    }
    let path = PathBuf::from(OsString::from_wide(&buffer[..len as usize]));
    path.file_name().map(OsString::from)
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn program_name(_pid: u32) -> Option<OsString> {
    None
}

/// Whether two names from [`program_name`] are the same program: Windows file names ignore
/// case.
pub fn same_program(theirs: &OsStr, ours: &OsStr, windows: bool) -> bool {
    if windows {
        theirs.to_string_lossy().to_lowercase() == ours.to_string_lossy().to_lowercase()
    } else {
        theirs == ours
    }
}

/// The user this process runs as.
#[cfg(unix)]
pub fn effective_uid() -> libc::uid_t {
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_processes_run_and_exited_ones_do_not() {
        assert!(is_running(std::process::id()));
        #[cfg(unix)]
        let mut command = std::process::Command::new("sh");
        #[cfg(windows)]
        let mut command = std::process::Command::new("cmd");
        #[cfg(unix)]
        command.args(["-c", "exit 0"]);
        #[cfg(windows)]
        command.args(["/C", "exit 0"]);
        let mut child = command.spawn().unwrap();
        let pid = child.id();
        assert!(child.wait().unwrap().success());
        assert!(!is_running(pid));
    }

    #[test]
    fn our_own_program_name_is_read() {
        let name = program_name(std::process::id());
        if cfg!(any(target_os = "linux", windows)) {
            assert!(name.is_some_and(|name| !name.is_empty()));
        }
    }

    #[test]
    fn program_names_ignore_case_only_on_windows() {
        let (upper, lower) = (
            OsStr::new("Agent-Workspace.EXE"),
            OsStr::new("agent-workspace.exe"),
        );
        assert!(same_program(upper, lower, true));
        assert!(!same_program(upper, lower, false));
        assert!(!same_program(OsStr::new("cmd.exe"), lower, true));
    }
}
