use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IfeoStatus {
    ActiveThisApp(String),
    ActiveOther(String),
    DefaultTaskmgr,
    Error(String),
}

pub const IFEO_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";

pub fn current_exe_path() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("Failed to locate executable: {e}"))
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

#[cfg(windows)]
pub fn query_ifeo_status() -> IfeoStatus {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
        KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ,
    };

    let subkey_w = to_wide(IFEO_SUBKEY);
    let value_w = to_wide("Debugger");

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        );
        if status != 0 {
            return IfeoStatus::DefaultTaskmgr;
        }

        let mut reg_type = 0u32;
        let mut buf_bytes = 0u32;
        let q1 = RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut buf_bytes,
        );
        if q1 != 0 || buf_bytes == 0 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) {
            RegCloseKey(hkey);
            return IfeoStatus::DefaultTaskmgr;
        }

        let mut wide_buf = vec![0u16; (buf_bytes as usize / 2) + 2];
        let mut read_bytes = (wide_buf.len() * 2) as u32;
        let q2 = RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            wide_buf.as_mut_ptr() as *mut u8,
            &mut read_bytes,
        );
        RegCloseKey(hkey);
        if q2 != 0 {
            return IfeoStatus::Error(format!("Registry read error {q2}"));
        }

        let len = wide_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(wide_buf.len());
        let val = String::from_utf16_lossy(&wide_buf[..len]).trim().to_string();
        if val.is_empty() {
            return IfeoStatus::DefaultTaskmgr;
        }

        let unquoted = val.trim_matches('"');
        if let Ok(exe) = current_exe_path() {
            let exe_str = exe.to_string_lossy();
            if unquoted.eq_ignore_ascii_case(&exe_str) {
                return IfeoStatus::ActiveThisApp(val);
            }
        }
        IfeoStatus::ActiveOther(val)
    }
}

#[cfg(not(windows))]
pub fn query_ifeo_status() -> IfeoStatus {
    IfeoStatus::DefaultTaskmgr
}

#[cfg(windows)]
pub fn install_ifeo_direct() -> Result<String, String> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_SET_VALUE,
        KEY_WOW64_64KEY, REG_SZ,
    };

    let exe = current_exe_path()?;
    let cmd = format!("\"{}\"", exe.to_string_lossy());
    let subkey_w = to_wide(IFEO_SUBKEY);
    let value_w = to_wide("Debugger");
    let data_w = to_wide(&cmd);

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if status != 0 {
            return Err(format!("RegCreateKeyExW failed (code {status})"));
        }

        let set_status = RegSetValueExW(
            hkey,
            value_w.as_ptr(),
            0,
            REG_SZ,
            data_w.as_ptr() as *const u8,
            (data_w.len() * 2) as u32,
        );
        RegCloseKey(hkey);
        if set_status != 0 {
            return Err(format!("RegSetValueExW failed (code {set_status})"));
        }
    }
    Ok(cmd)
}

#[cfg(not(windows))]
pub fn install_ifeo_direct() -> Result<String, String> {
    Err("Windows only".into())
}

#[cfg(windows)]
pub fn uninstall_ifeo_direct() -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_SET_VALUE,
        KEY_WOW64_64KEY,
    };

    let subkey_w = to_wide(IFEO_SUBKEY);
    let value_w = to_wide("Debugger");

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        );
        if status == 2 {
            // ERROR_FILE_NOT_FOUND: already removed
            return Ok(());
        }
        if status != 0 {
            return Err(format!("RegOpenKeyExW failed (code {status})"));
        }

        let del_status = RegDeleteValueW(hkey, value_w.as_ptr());
        RegCloseKey(hkey);
        if del_status != 0 && del_status != 2 {
            return Err(format!("RegDeleteValueW failed (code {del_status})"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn uninstall_ifeo_direct() -> Result<(), String> {
    Err("Windows only".into())
}

/// Triggers either direct registry update (if elevated) or an elevated UAC child call with `--install-ifeo` / `--uninstall-ifeo`.
#[cfg(windows)]
pub fn apply_ifeo_action(install: bool) -> Result<String, String> {
    if is_elevated() {
        if install {
            install_ifeo_direct()?;
            Ok("applied".into())
        } else {
            uninstall_ifeo_direct()?;
            Ok("restored".into())
        }
    } else {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let exe = current_exe_path()?;
        let verb_w = to_wide("runas");
        let file_w = to_wide(&exe.to_string_lossy());
        let param_w = to_wide(if install {
            "--install-ifeo"
        } else {
            "--uninstall-ifeo"
        });
        let res = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb_w.as_ptr(),
                file_w.as_ptr(),
                param_w.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res as isize) <= 32 {
            Err(format!("UAC prompt cancelled or failed (code {})", res as isize))
        } else {
            Ok("uac_launched".into())
        }
    }
}

#[cfg(not(windows))]
pub fn apply_ifeo_action(_install: bool) -> Result<String, String> {
    Err("Windows only".into())
}
