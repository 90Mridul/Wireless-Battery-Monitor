//! Least-privilege local configuration in %AppData%\WirelessBattery\config.ini,
//! DPAPI encryption helper for sensitive local data, HKCU startup toggle, and clean uninstaller.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
};

use crate::win32_raii::to_wide;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "WirelessBattery";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisplayMode {
    Widget = 0,
    Tray = 1,
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub display_mode: DisplayMode,
    pub poll_interval_ms: u32,
    pub missed_threshold: u32,
    pub low_battery_pct: i32,
    pub hidden_keys: HashSet<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            display_mode: DisplayMode::Widget,
            poll_interval_ms: 300_000, // 5 minutes
            missed_threshold: 3,
            low_battery_pct: 15,
            hidden_keys: HashSet::new(),
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("WirelessBattery");
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from(".")
}

fn config_path() -> PathBuf {
    app_data_dir().join("config.ini")
}

pub fn log_line(msg: &str) {
    let path = app_data_dir().join("app.log");
    // Keep log file bounded (< 64 KB) so it never grows unbounded
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 65_536 {
            let _ = fs::write(&path, b"");
        }
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write;
        let _ = writeln!(f, "{}", msg);
    }
}

pub fn load_config() -> AppConfig {
    let mut cfg = AppConfig::default();
    let Ok(content) = fs::read_to_string(config_path()) else {
        return cfg;
    };
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        match k {
            "display_mode" => {
                cfg.display_mode = if v == "1" {
                    DisplayMode::Tray
                } else {
                    DisplayMode::Widget
                };
            }
            "poll_interval_ms" => {
                if let Ok(ms) = v.parse::<u32>() {
                    cfg.poll_interval_ms = ms.clamp(10_000, 3_600_000);
                }
            }
            "missed_threshold" => {
                if let Ok(t) = v.parse::<u32>() {
                    cfg.missed_threshold = t.clamp(1, 20);
                }
            }
            "low_battery_pct" => {
                if let Ok(p) = v.parse::<i32>() {
                    cfg.low_battery_pct = p.clamp(5, 50);
                }
            }
            "hidden" => {
                if !v.is_empty() {
                    cfg.hidden_keys.insert(v.to_string());
                }
            }
            _ => {}
        }
    }
    cfg
}

pub fn save_config(cfg: &AppConfig) {
    let mut out = String::new();
    out.push_str("# Wireless Battery Configuration\n");
    out.push_str(&format!("display_mode={}\n", cfg.display_mode as u32));
    out.push_str(&format!("poll_interval_ms={}\n", cfg.poll_interval_ms));
    out.push_str(&format!("missed_threshold={}\n", cfg.missed_threshold));
    out.push_str(&format!("low_battery_pct={}\n", cfg.low_battery_pct));
    for key in &cfg.hidden_keys {
        out.push_str(&format!("hidden={}\n", key));
    }
    let _ = fs::write(config_path(), out);
}

/// Encrypts sensitive bytes using Windows DPAPI (current user credentials).
#[allow(dead_code)]
pub fn dpapi_protect(plain: &[u8]) -> Option<Vec<u8>> {
    let mut in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &mut in_blob,
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe { LocalFree(out_blob.pbData as _) };
    Some(res)
}

/// Decrypts bytes protected with `dpapi_protect`.
#[allow(dead_code)]
pub fn dpapi_unprotect(cipher: &[u8]) -> Option<Vec<u8>> {
    let mut in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut in_blob,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe { LocalFree(out_blob.pbData as _) };
    Some(res)
}

pub fn is_startup_enabled() -> bool {
    let subkey = to_wide(RUN_KEY);
    let val = to_wide(RUN_VALUE);
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut typ = 0u32;
        let mut cb = 0u32;
        let ok = RegQueryValueExW(
            hkey,
            val.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            std::ptr::null_mut(),
            &mut cb,
        ) == 0;
        RegCloseKey(hkey);
        ok
    }
}

pub fn set_startup_enabled(enable: bool) {
    let subkey = to_wide(RUN_KEY);
    let val = to_wide(RUN_VALUE);
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        let open_result = RegCreateKeyW(HKEY_CURRENT_USER, subkey.as_ptr(), &mut hkey);
        if open_result != 0 {
            log_line(&format!(
                "Could not open or create Windows startup registry key (error {open_result})"
            ));
            return;
        }
        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.to_string_lossy());
                let wcmd = to_wide(&cmd);
                let byte_len = (wcmd.len() * 2) as u32;
                let result = RegSetValueExW(
                    hkey,
                    val.as_ptr(),
                    0,
                    REG_SZ,
                    wcmd.as_ptr() as *const u8,
                    byte_len,
                );
                if result != 0 {
                    log_line(&format!(
                        "Could not enable Windows startup (error {result})"
                    ));
                }
            } else {
                log_line("Could not enable Windows startup: executable path is unavailable");
            }
        } else {
            let result = RegDeleteValueW(hkey, val.as_ptr());
            if result != 0 {
                log_line(&format!(
                    "Could not disable Windows startup (error {result})"
                ));
            }
        }
        RegCloseKey(hkey);
    }
}

/// Cleanly removes startup registry entry and %AppData%\WirelessBattery folder.
pub fn uninstall_cleanup() {
    set_startup_enabled(false);
    let dir = app_data_dir();
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
}
