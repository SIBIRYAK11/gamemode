// Ускорения и Очистка: предварительный подсчёт размера и безопасная очистка.
// Discord: чистим только Cache / Code Cache / GPUCache (без входа в аккаунт).
// Никаких сетевых, системных или пользовательских документов не затрагиваем.

use std::fs;
use std::path::{Path, PathBuf};

pub const ITEMS: [(&str, &str, &str, &str); 6] = [
    ("Очистка системного мусора", "System junk cleanup (Temp & Windows cache)", "Temp, INetCache и кэш Windows", "Temp, INetCache and Windows cache"),
    ("Очистка кэша Discord", "Discord cache cleanup", "Только Cache / Code Cache / GPUCache — без выхода из аккаунта", "Only Cache / Code Cache / GPUCache — stays logged in"),
    ("Очистка кэша шейдеров GPU", "GPU shader cache cleanup", "NVIDIA DXCache/GLCache, AMD DxCache, DirectX D3DSCache", "NVIDIA DXCache/GLCache, AMD DxCache, DirectX D3DSCache"),
    ("Очистка кэша эскизов и иконок", "Explorer thumbnails & icons cleanup", "thumbcache_*.db и iconcache_*.db Проводника", "Explorer thumbcache_*.db and iconcache_*.db"),
    ("Очистка логов и дампов сбоев", "Crash logs & dumps cleanup", "CrashDumps, WER ReportArchive/Queue, Minidump", "CrashDumps, WER ReportArchive/Queue, Minidump"),
    ("Быстрая очистка ОЗУ", "Fast RAM cleanup", "Standby-список + WorkingSet фоновых процессов", "Standby list + background WorkingSet"),
];

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
}

fn temp_targets() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = env_dir("TEMP") {
        if p != Path::new(r"F:\AI\temp") {
            v.push(p);
        }
    }
    if let Some(p) = env_dir("TMP") {
        if p != Path::new(r"F:\AI\temp") && !v.contains(&p) {
            v.push(p);
        }
    }
    v.push(PathBuf::from(r"C:\Windows\Temp"));
    if let Some(local) = env_dir("LOCALAPPDATA") {
        v.push(local.join(r"Microsoft\Windows\INetCache"));
    }
    v
}

fn discord_targets() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(roaming) = env_dir("APPDATA") {
        for app in ["discord", "discordptb", "discordcanary"] {
            let base = roaming.join(app);
            for sub in ["Cache", "Code Cache", "GPUCache"] {
                let p = base.join(sub);
                if p.exists() {
                    v.push(p);
                }
            }
        }
    }
    v
}

fn shader_targets() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(local) = env_dir("LOCALAPPDATA") {
        for rel in [
            r"NVIDIA\DXCache",
            r"NVIDIA\GLCache",
            r"AMD\DxCache",
            r"AMD\GLCache",
            r"D3DSCache",
            r"D3DShaderCache",
            r"Intel\ShaderCache",
        ] {
            let p = local.join(rel);
            if p.exists() {
                v.push(p);
            }
        }
    }
    v
}

fn crash_targets() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(local) = env_dir("LOCALAPPDATA") {
        for rel in [
            r"CrashDumps",
            r"Microsoft\Windows\WER\ReportArchive",
            r"Microsoft\Windows\WER\ReportQueue",
        ] {
            let p = local.join(rel);
            if p.exists() {
                v.push(p);
            }
        }
    }
    for p in [r"C:\Windows\Minidump", r"C:\Windows\LiveKernelReports"] {
        let pb = PathBuf::from(p);
        if pb.exists() {
            v.push(pb);
        }
    }
    v
}

fn dir_size(p: &Path, depth: u32) -> u64 {
    if depth == 0 {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(p) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    let mut total = 0u64;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            total += dir_size(&e.path(), depth - 1);
        }
    }
    total
}

fn targets_for(idx: usize) -> Vec<PathBuf> {
    match idx {
        0 => temp_targets(),
        1 => discord_targets(),
        2 => shader_targets(),
        4 => crash_targets(),
        _ => Vec::new(),
    }
}

fn explorer_cache_size() -> u64 {
    let Some(local) = env_dir("LOCALAPPDATA") else {
        return 0;
    };
    let dir = local.join(r"Microsoft\Windows\Explorer");
    let Ok(rd) = fs::read_dir(&dir) else {
        return 0;
    };
    let mut total = 0u64;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if (name.starts_with("thumbcache_") || name.starts_with("iconcache_")) && name.ends_with(".db") {
            if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

/// Предварительный подсчёт размера для всех карточек (в байтах).
pub fn scan(extended: bool) -> [u64; 6] {
    let mut sizes = [0u64; 6];
    let depth = if extended { 8 } else { 2 };
    for idx in [0usize, 1, 2, 4] {
        for p in targets_for(idx) {
            sizes[idx] += dir_size(&p, depth);
        }
    }
    sizes[3] = explorer_cache_size();
    // ОЗУ: показываем объём занятой памяти, который можно освободить (оценка 12% занятого).
    sizes[5] = crate::memory::memory_status()
        .map(|m| ((m.total_gb - m.avail_gb).max(0.0) * 0.12 * 1024.0 * 1024.0 * 1024.0) as u64)
        .unwrap_or(0);
    sizes
}

fn clean_path(p: &Path, depth: u32) -> u64 {
    if depth == 0 {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(p) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        let len = meta.len();
        return if fs::remove_file(p).is_ok() { len } else { 0 };
    }
    let mut freed = 0u64;
    let Ok(rd) = fs::read_dir(p) else {
        return 0;
    };
    let entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    for entry in entries {
        let Ok(em) = fs::symlink_metadata(&entry) else {
            continue;
        };
        if em.file_type().is_symlink() {
            continue;
        }
        if em.is_dir() {
            if depth > 1 {
                freed += clean_path(&entry, depth - 1);
                let _ = fs::remove_dir(&entry);
            }
        } else {
            let len = em.len();
            if fs::remove_file(&entry).is_ok() {
                freed += len;
            }
        }
    }
    freed
}

fn clean_explorer_cache() -> u64 {
    let Some(local) = env_dir("LOCALAPPDATA") else {
        return 0;
    };
    let dir = local.join(r"Microsoft\Windows\Explorer");
    let Ok(rd) = fs::read_dir(&dir) else {
        return 0;
    };
    let mut freed = 0u64;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if (name.starts_with("thumbcache_") || name.starts_with("iconcache_")) && name.ends_with(".db") {
            let p = e.path();
            if let Ok(m) = fs::metadata(&p) {
                if fs::remove_file(&p).is_ok() {
                    freed += m.len();
                }
            }
        }
    }
    freed
}

/// Очищает одну категорию (0..4 — файлы, 5 — ОЗУ выполняется контроллером). Возвращает освобождённые байты.
pub fn clean_item(idx: usize, extended: bool, log: &dyn Fn(&str)) -> u64 {
    let depth = if extended { 8 } else { 2 };
    let freed = match idx {
        0..=2 | 4 => {
            let mut total = 0u64;
            for p in targets_for(idx) {
                // Для корня Temp чистим содержимое, а не саму папку.
                if idx == 0 {
                    total += clean_path(&p, depth);
                } else {
                    total += clean_path(&p, depth);
                }
            }
            total
        }
        3 => clean_explorer_cache(),
        _ => 0,
    };
    log(&format!(
        "Cleaner item {}: освобождено {:.1} МБ (режим {})",
        idx,
        freed as f64 / 1_048_576.0,
        if extended { "расширенный" } else { "простой" }
    ));
    freed
}

/// Запускает все файловые очистки (0..4), возвращает освобождённые МБ.
pub fn run_all(extended: bool, log: &dyn Fn(&str)) -> i64 {
    let mut bytes = 0u64;
    for idx in 0..5 {
        bytes += clean_item(idx, extended, log);
    }
    (bytes / 1_048_576) as i64
}

pub fn format_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.2} ГБ", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.1} МБ", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} КБ", bytes as f64 / 1024.0)
    } else {
        format!("{} Б", bytes)
    }
}
