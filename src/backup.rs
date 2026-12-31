// Стартовая защита: бэкап реестра + Точка восстановления Windows (Win32 SRSetRestorePointW),
// проверенные официальные сайты через ShellExecuteW. Без рекламы и партнёрок.

use std::sync::OnceLock;

use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{GetLastError, HWND};
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::UI::Shell::ShellExecuteW;

use crate::{run_quiet, stamp};

pub const BACKUPS_DIR: &str = r"Backups";

pub const DISCLAIMER: &str = "💬 Важно от разработчика Suslik (без рекламы и партнёрок):\n\
В этой программе НЕТ никакой рекламы, платных подписок или партнёрских ссылок. \
Все программы и официальные сайты добавлены сюда исключительно как дружеская рекомендация \
для вашей безопасности. Я сам делаю всё максимально осторожно и с полными бэкапами, \
потому что не хочу, чтобы ваш ПК сломался или возникли проблемы с Windows. \
Выбирайте только то, чему доверяете, и всегда держите систему в безопасности!";

pub const BACKUP_PROGRAMS: [(&str, &str); 4] = [
    ("Hasleo Backup Suite Free", "https://www.easyuefi.com/backup-software/backup-suite-free.html"),
    ("Veeam Agent for Windows Free", "https://www.veeam.com/windows-endpoint-server-backup-free.html"),
    ("EaseUS Todo Backup Free", "https://www.easeus.com/backup-software/tb-free.html"),
    ("Rescuezilla", "https://rescuezilla.com/"),
];

pub const GAME_PROGRAMS: [(&str, &str); 6] = [
    ("Microsoft Visual C++ Redistributable", "https://aka.ms/vs/17/release/vc_redist.x64.exe"),
    ("DirectX Runtime", "https://www.microsoft.com/en-us/download/details.aspx?id=35"),
    ("MSI Afterburner + RivaTuner", "https://www.msi.com/Landing/afterburner/graphics-cards"),
    ("CrystalDiskInfo", "https://crystalmark.info/en/software/crystaldiskinfo/"),
    ("NVIDIA App", "https://www.nvidia.com/en-us/software/nvidia-app/"),
    ("AMD Adrenalin", "https://www.amd.com/en/support"),
];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn has_backup() -> bool {
    match std::fs::read_dir(BACKUPS_DIR) {
        Ok(entries) => entries.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            name.starts_with("suslik_") && name.ends_with(".reg")
        }),
        Err(_) => false,
    }
}

#[repr(C)]
struct RestorePointInfoW {
    event_type: u32,
    restore_pt_type: u32,
    sequence_number: i64,
    description: [u16; 64],
}

#[repr(C)]
struct StateMgrStatus {
    status: u32,
    last_error: u32,
}

type SrSetRestorePointFn = unsafe extern "system" fn(*mut RestorePointInfoW, *mut StateMgrStatus) -> i32;

fn sr_set_restore_point() -> Option<SrSetRestorePointFn> {
    static CACHE: OnceLock<Option<SrSetRestorePointFn>> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let dll = wide("srclient.dll");
        let m = windows::Win32::System::LibraryLoader::LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
        let f = GetProcAddress(m, PCSTR(b"SRSetRestorePointW\0".as_ptr()))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, SrSetRestorePointFn>(f))
    })
}

fn create_restore_point(log: &dyn Fn(&str)) {
    let Some(f) = sr_set_restore_point() else {
        log("Точка восстановления: SRSetRestorePointW недоступен");
        return;
    };
    let mut info = RestorePointInfoW {
        event_type: 100, // BEGIN_SYSTEM_CHANGE
        restore_pt_type: 12, // MODIFY_SETTINGS
        sequence_number: 0,
        description: [0; 64],
    };
    for (dst, src) in info.description.iter_mut().zip("GameMode Suslik Backup".encode_utf16()) {
        *dst = src;
    }
    let mut st = StateMgrStatus { status: 0, last_error: 0 };
    unsafe {
        let ok = f(&mut info, &mut st);
        log(&format!(
            "Точка восстановления Windows: ok={}, status={}, err={}",
            ok,
            st.status,
            st.last_error
        ));
        if ok == 0 {
            let _ = GetLastError();
        }
    }
}

/// Экспорт веток реестра в Backups\ и создание Точки восстановления.
pub fn create_backup(log: &dyn Fn(&str)) -> bool {
    let _ = std::fs::create_dir_all(BACKUPS_DIR);
    let path = format!("{}\\suslik_registry_backup_{}.reg", BACKUPS_DIR, stamp());
    let hives = [
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer",
        r"HKCU\Software\Microsoft\Multimedia\Audio",
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        r"HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters",
    ];
    let mut exported = 0usize;
    // reg.exe на Windows 11 пишет UTF-16LE (BOM FF FE) — объединяем файлы побайтово.
    let mut all_bytes: Vec<u8> = vec![0xFF, 0xFE];
    for ch in "Windows Registry Editor Version 5.00\r\n\r\n; GameMode Suslik backup\r\n\r\n".encode_utf16() {
        all_bytes.extend_from_slice(&ch.to_le_bytes());
    }
    for (idx, hive) in hives.iter().enumerate() {
        let tmp = format!("{}\\part_{}.reg", BACKUPS_DIR, idx);
        let out = run_quiet(
            r"C:\Windows\System32\reg.exe",
            &["export", hive, &tmp, "/y"],
        )
        .unwrap_or_default();
        match std::fs::read(&tmp) {
            Ok(bytes) if bytes.len() > 100 => {
                // Пропускаем BOM и заголовок «Windows Registry Editor Version 5.00» повторных файлов
                let body = if bytes.starts_with(&[0xFF, 0xFE]) { &bytes[2..] } else { &bytes[..] };
                all_bytes.extend_from_slice(body);
                exported += 1;
            }
            _ => log(&format!("WARN: экспорт {} не удался: {}", hive, out.trim())),
        }
        let _ = std::fs::remove_file(&tmp);
    }
    if exported == 0 {
        log("ОШИБКА: не удалось экспортировать ветки реестра");
        return false;
    }
    let wrote = std::fs::write(&path, all_bytes).is_ok();
    if wrote {
        log(&format!("Бэкап реестра Suslik создан: {} ({} ветвей)", path, exported));
        crate::sysops::save_all_sources(log);
        create_restore_point(log);
    }
    wrote
}

pub fn open_restore_ui() {
    unsafe {
        let _ = ShellExecuteW(
            Some(HWND::default()),
            w!("open"),
            w!("rstrui.exe"),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD(1),
        );
    }
}

pub fn open_url(url: &str) {
    let wurl = wide(url);
    unsafe {
        let _ = ShellExecuteW(
            Some(HWND::default()),
            w!("open"),
            PCWSTR(wurl.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD(1),
        );
    }
}

/// Открывает штатную страницу Параметров Windows (восстановление, сеть и т.п.).
pub fn open_settings_page(uri: &str) {
    open_url(uri);
}

/// Проверка целостности системы: DISM CheckHealth + SFC в отдельном окне pwsh (не автоматический ремонт).
pub fn run_integrity_check() {
    let params = "-NoLogo -NoProfile -NoExit -Command \"DISM /Online /Cleanup-Image /CheckHealth; sfc /scannow\"";
    let wverb = wide("runas");
    let wfile = wide("pwsh.exe");
    let wparams = wide(params);
    unsafe {
        let _ = ShellExecuteW(
            Some(HWND::default()),
            PCWSTR(wverb.as_ptr()),
            PCWSTR(wfile.as_ptr()),
            PCWSTR(wparams.as_ptr()),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD(1),
        );
    }
}
