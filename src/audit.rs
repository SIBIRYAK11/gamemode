// Прозрачность действий: живой журнал операций, экспорт отчёта, SHA-256 сборки,
// полный откат всех изменений GameMode (без сброса Windows).

use std::fs;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::{run_quiet, state, stamp};

static LOG: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn log_entries() -> &'static Mutex<Vec<String>> {
    LOG.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn record(action: &str) {
    let line = format!("{} {}", stamp(), action);
    if let Ok(mut v) = log_entries().lock() {
        v.push(line);
        if v.len() > 300 {
            v.remove(0);
        }
    }
}

pub fn recent(limit: usize) -> Vec<String> {
    match log_entries().lock() {
        Ok(v) => v.iter().rev().take(limit).cloned().collect(),
        Err(_) => Vec::new(),
    }
}

pub fn export_report() -> String {
    let path = format!("Logs\\audit_{}.txt", stamp());
    let mut lines = vec![
        "GAME MODE — ОТЧЁТ ДЕЙСТВИЙ (Open-Source & Safety)".to_string(),
        format!("Время: {}", stamp()),
        format!("Исполняемый файл: {}", self_path()),
        format!("SHA-256: {}", sha256_self()),
        " ".to_string(),
        "Разработчик: Suslik".to_string(),
        crate::backup::DISCLAIMER.to_string(),
        " ".to_string(),
        "Записанные операции (WinAPI / реестр / pwsh):".to_string(),
    ];
    if let Ok(v) = log_entries().lock() {
        lines.extend(v.iter().cloned());
    }
    let _ = fs::create_dir_all(r"Logs");
    let _ = fs::write(&path, lines.join("\r\n"));
    record(&format!("Экспорт отчёта действий: {}", path));
    path
}

pub fn cached_sha256() -> &'static str {
    static CACHE: OnceLock<String> = OnceLock::new();
    CACHE.get_or_init(sha256_self)
}

pub fn sha256_self() -> String {
    let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from(r"gamemode.exe"));
    let exe_str = exe.to_string_lossy();
    let cmd = format!("(Get-FileHash -LiteralPath '{}' -Algorithm SHA256).Hash", exe_str);
    run_quiet("pwsh.exe", &["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &cmd])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "<не удалось вычислить>".to_string())
}

pub fn copy_to_clipboard(text: &str) -> bool {
    let safe: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    unsafe {
        if OpenClipboard(Some(HWND::default())).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let units: Vec<u16> = safe.encode_utf16().chain(std::iter::once(0)).collect();
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(mem);
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), ptr as *mut u16, units.len());
        let _ = GlobalUnlock(mem);
        let res = SetClipboardData(
            CF_UNICODETEXT.0 as u32,
            Some(HANDLE(mem.0 as *mut std::ffi::c_void)),
        );
        let ok = res.is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// Полный откат всех изменений самого GameMode (не сбрасывает Windows, DNS или защиту).
pub fn full_rollback() {
    record("ПОЛНЫЙ ОТКАТ всех изменений GameMode");
    crate::settings::update(|s| s.game_mode_enabled = false);
    if let Some(snap) = state::Snapshot::load() {
        snap.rollback(&|m| record(m));
    }
    let dir = state::STATE_DIR;
    for f in ["modules.json", "headset_battery.state", "prepared.flag", "game_session.flag"] {
        let _ = fs::remove_file(format!("{}\\{}", dir, f));
    }
    record("Откат GameMode завершён");
}

/// Путь текущего исполняемого файла (для отладки/аудита).
pub fn self_path() -> String {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, std::process::id());
        if let Ok(h) = h {
            let mut buf = [0u16; 4096];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                windows::Win32::System::Threading::PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut size,
            );
            let _ = CloseHandle(h);
            if ok.is_ok() {
                return String::from_utf16_lossy(&buf[..size as usize]);
            }
        }
    }
    String::new()
}
