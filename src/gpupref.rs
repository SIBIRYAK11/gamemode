// Безопасная настройка GPU-предпочтения для игровых exe в
// HKCU\Software\Microsoft\DirectX\UserGpuPreferences (GpuPreference=2 = RTX 3050).
// Исходное значение или факт отсутствия ключа сохраняется в state-файл и возвращается при OFF.

use windows::core::PCWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, REG_SAM_FLAGS, REG_SZ,
};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};

use crate::state::{GpuPrefEntry, Snapshot};

const SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
const KEY_ACCESS: REG_SAM_FLAGS = REG_SAM_FLAGS(0x0002_001F);
const ERROR_FILE_NOT_FOUND: u32 = 2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_utf16_bytes(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn to_utf16_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for u in s.encode_utf16().chain(std::iter::once(0)) {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

/// Возвращает полный путь процесса в исходном регистре (для имени значения реестра).
pub fn exe_path_original_case(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 4096];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            windows::Win32::System::Threading::PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(h);
        if ok.is_err() {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

fn open_key() -> Option<HKEY> {
    let name = wide(SUBKEY);
    let mut h = HKEY::default();
    unsafe {
        let err = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(name.as_ptr()),
            None,
            KEY_ACCESS,
            &mut h,
        );
        if err.0 == 0 {
            Some(h)
        } else {
            None
        }
    }
}

fn read_value(h: HKEY, name: &str) -> Result<Option<String>, u32> {
    let wname = wide(name);
    let mut size = 0u32;
    let mut ty = REG_SZ;
    unsafe {
        let err = RegQueryValueExW(
            h,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
        if err.0 == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if err.0 != 0 {
            return Err(err.0);
        }
        let mut buf = vec![0u8; size as usize];
        let err = RegQueryValueExW(
            h,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        if err.0 != 0 {
            return Err(err.0);
        }
        Ok(Some(from_utf16_bytes(&buf)))
    }
}

fn write_value(h: HKEY, name: &str, value: &str) -> u32 {
    let wname = wide(name);
    let data = to_utf16_bytes(value);
    unsafe {
        RegSetValueExW(h, PCWSTR(wname.as_ptr()), None, REG_SZ, Some(&data)).0
    }
}

fn delete_value(h: HKEY, name: &str) -> u32 {
    let wname = wide(name);
    unsafe { RegDeleteValueW(h, PCWSTR(wname.as_ptr())).0 }
}

fn merge_gpu_pref(old: &str) -> String {
    let mut parts: Vec<&str> = old
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.to_lowercase().starts_with("gpupreference="))
        .collect();
    parts.push("GpuPreference=2");
    format!("{};", parts.join(";"))
}

pub fn apply_for_game(exe_path: &str, snap: &mut Snapshot, log: &dyn Fn(&str)) {
    if snap.gpu_prefs.iter().any(|g| g.exe_path == exe_path) {
        return;
    }
    let Some(h) = open_key() else {
        log("WARN: UserGpuPreferences key unavailable");
        return;
    };
    match read_value(h, exe_path) {
        Ok(Some(old)) => {
            if old.to_lowercase().contains("gpupreference=2") {
                let _ = unsafe { RegCloseKey(h) };
                return;
            }
            let new_value = merge_gpu_pref(&old);
            let err = write_value(h, exe_path, &new_value);
            if err == 0 {
                snap.gpu_prefs.push(GpuPrefEntry {
                    exe_path: exe_path.to_string(),
                    had_value: true,
                    old_value: old,
                });
                log(&format!("GPU preference set for {}: {}", exe_path, new_value));
            } else {
                log(&format!("WARN GpuPreference write for {}: err={}", exe_path, err));
            }
        }
        Ok(None) => {
            let new_value = "GpuPreference=2;";
            let err = write_value(h, exe_path, new_value);
            if err == 0 {
                snap.gpu_prefs.push(GpuPrefEntry {
                    exe_path: exe_path.to_string(),
                    had_value: false,
                    old_value: String::new(),
                });
                log(&format!("GPU preference created for {}: {}", exe_path, new_value));
            } else {
                log(&format!("WARN GpuPreference create for {}: err={}", exe_path, err));
            }
        }
        Err(err) => log(&format!("WARN GpuPreference read for {}: err={}", exe_path, err)),
    }
    let _ = unsafe { RegCloseKey(h) };
}

pub fn restore(entries: &[GpuPrefEntry], log: &dyn Fn(&str)) {
    if entries.is_empty() {
        return;
    }
    let Some(h) = open_key() else {
        log("WARN: UserGpuPreferences key unavailable for rollback");
        return;
    };
    for e in entries {
        let err = if e.had_value {
            write_value(h, &e.exe_path, &e.old_value)
        } else {
            delete_value(h, &e.exe_path)
        };
        log(&format!(
            "GPU preference restored for {} (had_value={}, err={})",
            e.exe_path, e.had_value, err
        ));
    }
    let _ = unsafe { RegCloseKey(h) };
}
