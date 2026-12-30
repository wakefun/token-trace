//! Pipe-safe parent-console attachment for Windows `windows_subsystem = "windows"` CLI runs.

/// Attaches the current process to its parent console for CLI invocations on Windows while
/// preserving any pre-existing redirected stdout or stderr pipe/file handles.
///
/// Must only be called when non-GUI CLI arguments are present so GUI launches never allocate
/// or flash a console window. On non-Windows platforms this is a zero-cost no-op.
#[cfg(windows)]
pub fn attach_parent_console_for_cli() {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType};
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
        STD_OUTPUT_HANDLE, SetStdHandle,
    };

    fn prebound_std_handle(kind: STD_HANDLE) -> Option<HANDLE> {
        // SAFETY: Querying standard handle IDs and their Win32 file types is thread-safe and
        // does not take ownership of the handle.
        unsafe {
            let handle = GetStdHandle(kind).ok()?;
            if handle.is_invalid() || handle.0.is_null() {
                return None;
            }
            if GetFileType(handle) == FILE_TYPE_UNKNOWN {
                return None;
            }
            Some(handle)
        }
    }

    let orig_out = prebound_std_handle(STD_OUTPUT_HANDLE);
    let orig_err = prebound_std_handle(STD_ERROR_HANDLE);

    // If both stdout and stderr are already bound to valid redirected pipes, files, or an
    // inherited console, skip `AttachConsole` entirely so neither handle can be clobbered.
    if orig_out.is_some() && orig_err.is_some() {
        return;
    }

    // SAFETY: Attaching to the parent process's console is a standard Win32 CLI bootstrap step.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };

    // Immediately restore whichever individual stream was already redirected before `AttachConsole`
    // (for example `token-trace --version > out.txt` where stdout is a disk file and stderr is not).
    if let Some(handle) = orig_out {
        // SAFETY: `handle` was just returned by `GetStdHandle(STD_OUTPUT_HANDLE)` and verified valid.
        let _ = unsafe { SetStdHandle(STD_OUTPUT_HANDLE, handle) };
    }
    if let Some(handle) = orig_err {
        // SAFETY: `handle` was just returned by `GetStdHandle(STD_ERROR_HANDLE)` and verified valid.
        let _ = unsafe { SetStdHandle(STD_ERROR_HANDLE, handle) };
    }
}

/// No-op on non-Windows platforms where stdout/stderr attach directly to the invoking terminal or pipe.
#[cfg(not(windows))]
#[inline]
pub fn attach_parent_console_for_cli() {}
