//! UAC elevation for the one fixed platform install step.
//!
//! The only privilege boundary here is `ShellExecuteExW` with `runas` on Windows, and it receives
//! constants only: the trusted system `wsl.exe`, `--install --no-distribution`, and the trusted
//! `System32` directory. Before elevation it asks Windows for the actual system directory and
//! requires it to match `C:\Windows\System32`, failing closed on installs elsewhere. No caller,
//! journal or plan argument reaches this module. Everywhere else, and for every failure (system
//! directory mismatch, declined UAC, launch error, missing process handle, wait or exit-code
//! failure), it returns an error rather than a false success.

use crate::CommandOutput;

/// The plan's fixed WSL program; the same string the executor validates before dispatch.
const PLATFORM_PROGRAM: &str = crate::provision::WSL_PROGRAM;
/// The only arguments allowed with elevation, as separate argv tokens for validation.
const PLATFORM_ARGS: [&str; 2] = ["--install", "--no-distribution"];
/// The trusted working directory for the elevated process, never an inherited or caller one.
#[cfg(any(windows, test))]
const PLATFORM_DIRECTORY: &str = r"C:\Windows\System32";
#[cfg(any(windows, test))]
const VERB_RUNAS: &str = "runas";

/// True only for the exact platform install command, program and argument order.
pub(crate) fn is_platform_install_argv(argv: &[String]) -> bool {
    argv.len() == 3
        && argv[0] == PLATFORM_PROGRAM
        && argv[1] == PLATFORM_ARGS[0]
        && argv[2] == PLATFORM_ARGS[1]
}

/// The single fixed command run elevated. It ignores every caller and journal argument.
#[cfg(windows)]
pub(crate) fn run_elevated_platform_install() -> Result<CommandOutput, String> {
    use std::ffi::c_void;

    // Constants verified against the local mingw-w64 headers:
    // shellapi.h: SEE_MASK_NOCLOSEPROCESS 0x40, SEE_MASK_NOASYNC 0x100,
    // SEE_MASK_FLAG_NO_UI 0x400; winuser.h: SW_SHOWNORMAL 1;
    // winbase.h/winnt.h: INFINITE 0xffffffff, WAIT_OBJECT_0 0, WAIT_FAILED 0xffffffff;
    // winerror.h: ERROR_CANCELLED 1223.
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
    const SEE_MASK_NOASYNC: u32 = 0x100;
    const SEE_MASK_FLAG_NO_UI: u32 = 0x400;
    const SW_SHOWNORMAL: i32 = 1;
    const INFINITE: u32 = 0xffff_ffff;
    const WAIT_OBJECT_0: u32 = 0;
    const ERROR_CANCELLED: u32 = 1223;

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut c_void,
        lp_id_list: *mut c_void,
        lp_class: *const u16,
        hkey_class: *mut c_void,
        dw_hot_key: u32,
        h_icon_monitor: *mut c_void,
        h_process: *mut c_void,
    }

    // The x86_64 layout of SHELLEXECUTEINFOW in shellapi.h (112 bytes, h_process at offset 104).
    #[cfg(target_pointer_width = "64")]
    const _: () = {
        assert!(std::mem::size_of::<ShellExecuteInfoW>() == 112);
        assert!(std::mem::offset_of!(ShellExecuteInfoW, h_process) == 104);
    };

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(handle: *mut c_void, exit_code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }

    struct ProcessHandle(*mut c_void);
    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // Closing the process handle never terminates the process; the result is taken
                // before this drop runs on every path.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    let system_directory = query_system_directory()?;
    verify_system_directory(&system_directory)?;
    let parameters = PLATFORM_ARGS.join(" ");
    let verb = wide(VERB_RUNAS);
    let file = wide(PLATFORM_PROGRAM);
    let params = wide(&parameters);
    let directory = wide(system_directory.trim_end_matches(|c| c == '\\' || c == '/'));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: std::ptr::null_mut(),
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(),
        lp_directory: directory.as_ptr(),
        n_show: SW_SHOWNORMAL,
        h_inst_app: std::ptr::null_mut(),
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: std::ptr::null_mut(),
        dw_hot_key: 0,
        h_icon_monitor: std::ptr::null_mut(),
        h_process: std::ptr::null_mut(),
    };
    let started = unsafe { ShellExecuteExW(&mut info) };
    let launch_code = (started == 0).then(|| unsafe { GetLastError() });
    let handle = ProcessHandle(info.h_process);
    if let Some(code) = launch_code {
        return Err(launch_error(code, ERROR_CANCELLED));
    }
    if handle.0.is_null() {
        return Err("the elevated process handle is missing".to_string());
    }
    let waited = unsafe { WaitForSingleObject(handle.0, INFINITE) };
    if waited != WAIT_OBJECT_0 {
        return Err(format!("waiting for the elevated process failed ({waited})"));
    }
    let mut code: u32 = 0;
    if unsafe { GetExitCodeProcess(handle.0, &mut code) } == 0 {
        let error = unsafe { GetLastError() };
        return Err(format!("the elevated process exit code could not be read (error {error})"));
    }
    Ok(CommandOutput {
        exit_code: Some(code as i32),
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out: false,
        truncated: false,
    })
}

/// Outside Windows nothing can elevate, and the CLI/Linux path never tries.
#[cfg(not(windows))]
pub(crate) fn run_elevated_platform_install() -> Result<CommandOutput, String> {
    Err("UAC elevation needs Windows".to_string())
}

/// Reads the actual Windows system directory (`sysinfoapi.h`: `GetSystemDirectoryW`).
#[cfg(windows)]
fn query_system_directory() -> Result<String, String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
        fn GetLastError() -> u32;
    }

    let mut buffer = vec![0u16; 32768];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if length == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!("the Windows system directory could not be read (error {code})"));
    }
    let length = length as usize;
    if length >= buffer.len() {
        return Err("the Windows system directory path is too long".to_string());
    }
    String::from_utf16(&buffer[..length])
        .map_err(|_| "the Windows system directory path is not valid UTF-16".to_string())
}

/// The fixed trusted path is only accepted when Windows itself reports that system directory.
#[cfg(any(windows, test))]
fn verify_system_directory(actual: &str) -> Result<(), String> {
    let normalized = actual.trim_end_matches(|c| c == '\\' || c == '/');
    if normalized.eq_ignore_ascii_case(PLATFORM_DIRECTORY) {
        Ok(())
    } else {
        Err(format!(
            "the Windows system directory {actual} does not match the fixed trusted directory {PLATFORM_DIRECTORY}; elevation refused"
        ))
    }
}

#[cfg(any(windows, test))]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(any(windows, test))]
fn launch_error(code: u32, cancelled: u32) -> String {
    if code == cancelled {
        "elevation was declined".to_string()
    } else {
        format!("could not start the elevated WSL install (error {code})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_elevation_uses_only_the_fixed_trusted_constants() {
        assert_eq!(PLATFORM_PROGRAM, r"C:\Windows\System32\wsl.exe");
        assert_eq!(PLATFORM_PROGRAM, format!("{}\\wsl.exe", PLATFORM_DIRECTORY));
        assert_eq!(PLATFORM_ARGS, ["--install", "--no-distribution"]);
        assert_eq!(PLATFORM_DIRECTORY, r"C:\Windows\System32");
        assert_eq!(VERB_RUNAS, "runas");
    }

    #[test]
    fn elevation_refuses_when_the_actual_system_directory_differs() {
        assert!(verify_system_directory(r"C:\Windows\System32").is_ok());
        assert!(verify_system_directory("c:\\windows\\system32\\").is_ok());
        for bad in [
            r"D:\Windows\System32",
            r"C:\Windows",
            r"Windows\System32",
            r"C:\Windows\System32\..\Temp",
            "",
        ] {
            let error = verify_system_directory(bad).unwrap_err();
            assert!(error.contains("does not match the fixed trusted directory"), "{bad}: {error}");
        }
    }

    #[test]
    fn only_the_exact_platform_install_command_is_accepted_for_elevation() {
        let exact = [
            r"C:\Windows\System32\wsl.exe".to_string(),
            "--install".to_string(),
            "--no-distribution".to_string(),
        ];
        assert!(is_platform_install_argv(&exact));
        for changed in [
            vec![r"C:\Temp\wsl.exe".to_string(), "--install".to_string(), "--no-distribution".to_string()],
            vec![r"C:\Windows\System32\wsl.exe".to_string(), "--install".to_string()],
            vec![
                r"C:\Windows\System32\wsl.exe".to_string(),
                "--install".to_string(),
                "--no-distribution".to_string(),
                "--extra".to_string(),
            ],
            vec![
                r"C:\Windows\System32\wsl.exe".to_string(),
                "--install".to_string(),
                "Ubuntu-26.04".to_string(),
            ],
        ] {
            assert!(!is_platform_install_argv(&changed), "{changed:?}");
        }
    }

    #[test]
    fn launch_errors_distinguish_a_declined_uac_prompt() {
        assert_eq!(launch_error(1223, 1223), "elevation was declined");
        assert_eq!(
            launch_error(2, 1223),
            "could not start the elevated WSL install (error 2)"
        );
    }

    #[test]
    fn wide_strings_are_utf16_and_null_terminated() {
        let text = wide("runas");
        assert_eq!(text, [b'r' as u16, b'u' as u16, b'n' as u16, b'a' as u16, b's' as u16, 0]);
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn shell_execute_info_layout_matches_the_mingw_header() {
        use std::ffi::c_void;
        use std::mem::{offset_of, size_of};

        #[repr(C)]
        struct ShellExecuteInfoW {
            cb_size: u32,
            f_mask: u32,
            hwnd: *mut c_void,
            lp_verb: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show: i32,
            h_inst_app: *mut c_void,
            lp_id_list: *mut c_void,
            lp_class: *const u16,
            hkey_class: *mut c_void,
            dw_hot_key: u32,
            h_icon_monitor: *mut c_void,
            h_process: *mut c_void,
        }
        assert_eq!(size_of::<ShellExecuteInfoW>(), 112);
        assert_eq!(offset_of!(ShellExecuteInfoW, hwnd), 8);
        assert_eq!(offset_of!(ShellExecuteInfoW, lp_verb), 16);
        assert_eq!(offset_of!(ShellExecuteInfoW, lp_file), 24);
        assert_eq!(offset_of!(ShellExecuteInfoW, lp_parameters), 32);
        assert_eq!(offset_of!(ShellExecuteInfoW, lp_directory), 40);
        assert_eq!(offset_of!(ShellExecuteInfoW, n_show), 48);
        assert_eq!(offset_of!(ShellExecuteInfoW, h_inst_app), 56);
        assert_eq!(offset_of!(ShellExecuteInfoW, lp_id_list), 64);
        assert_eq!(offset_of!(ShellExecuteInfoW, lp_class), 72);
        assert_eq!(offset_of!(ShellExecuteInfoW, hkey_class), 80);
        assert_eq!(offset_of!(ShellExecuteInfoW, dw_hot_key), 88);
        assert_eq!(offset_of!(ShellExecuteInfoW, h_icon_monitor), 96);
        assert_eq!(offset_of!(ShellExecuteInfoW, h_process), 104);
    }
}
