#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Ru,
    En,
}

impl Lang {
    pub fn pick<'a>(self, ru: &'a str, en: &'a str) -> &'a str {
        match self {
            Lang::Ru => ru,
            Lang::En => en,
        }
    }
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn load_default_lang() -> Lang {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
        REG_SZ,
    };

    let subkey_w = to_wide(r"SOFTWARE\RustMgr");
    let val_w = to_wide("DefaultLanguage");
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != 0
        {
            return Lang::Ru;
        }
        let mut reg_type = 0u32;
        let mut buf = [0u16; 16];
        let mut bytes = (buf.len() * 2) as u32;
        let ok = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut bytes,
        );
        RegCloseKey(hkey);
        if ok == 0 && reg_type == REG_SZ && bytes >= 2 {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..n]);
            if s.eq_ignore_ascii_case("en") {
                return Lang::En;
            }
        }
        Lang::Ru
    }
}

#[cfg(not(windows))]
pub fn load_default_lang() -> Lang {
    Lang::Ru
}

#[cfg(windows)]
pub fn save_default_lang(lang: Lang) {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_SZ,
    };

    let subkey_w = to_wide(r"SOFTWARE\RustMgr");
    let val_w = to_wide("DefaultLanguage");
    let data_w = to_wide(match lang {
        Lang::Ru => "ru",
        Lang::En => "en",
    });
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        ) == 0
        {
            let _ = RegSetValueExW(
                hkey,
                val_w.as_ptr(),
                0,
                REG_SZ,
                data_w.as_ptr() as *const u8,
                (data_w.len() * 2) as u32,
            );
            RegCloseKey(hkey);
        }
    }
}

#[cfg(not(windows))]
pub fn save_default_lang(_lang: Lang) {}
