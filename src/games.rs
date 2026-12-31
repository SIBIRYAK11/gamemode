// Библиотека игр: добавление .exe, автопоиск установленных игр, запуск с отслеживанием
// и индивидуальные настройки (отключение CPU 0, выбор пресета).

use std::collections::HashSet;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

const LIB_FILE: &str = r"State\games_lib.txt";

#[derive(Clone, Debug)]
pub struct GameEntry {
    pub path: String,
    pub exclude_cpu0: bool,
    pub preset: u8, // 0 = авто, 1 = лёгкий, 2 = мощный
}

impl GameEntry {
    pub fn name(&self) -> String {
        Path::new(&self.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.path.clone())
    }
    pub fn folder(&self) -> String {
        Path::new(&self.path)
            .parent()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

fn slot() -> &'static Mutex<Vec<GameEntry>> {
    static LIB: OnceLock<Mutex<Vec<GameEntry>>> = OnceLock::new();
    LIB.get_or_init(|| Mutex::new(load()))
}

fn load() -> Vec<GameEntry> {
    let Ok(txt) = fs::read_to_string(LIB_FILE) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in txt.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 3 || parts[0].is_empty() {
            continue;
        }
        out.push(GameEntry {
            path: parts[0].to_string(),
            exclude_cpu0: parts[1] == "1",
            preset: parts[2].parse::<u8>().unwrap_or(0).min(2),
        });
    }
    out
}

fn save(list: &[GameEntry]) {
    let _ = fs::create_dir_all(r"State");
    let lines: Vec<String> = list
        .iter()
        .map(|g| format!("{}|{}|{}", g.path, if g.exclude_cpu0 { 1 } else { 0 }, g.preset))
        .collect();
    let _ = fs::write(LIB_FILE, lines.join("\n") + "\n");
}

pub fn list() -> Vec<GameEntry> {
    slot().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn exe_names() -> Vec<String> {
    list()
        .into_iter()
        .filter_map(|g| {
            Path::new(&g.path)
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
        })
        .collect()
}

pub fn add_path(path: &str) -> bool {
    let clean = path.trim().trim_matches('"').to_string();
    if clean.is_empty() || !Path::new(&clean).exists() {
        return false;
    }
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if guard.iter().any(|g| g.path.eq_ignore_ascii_case(&clean)) {
        return false;
    }
    guard.push(GameEntry {
        path: clean,
        exclude_cpu0: false,
        preset: 0,
    });
    save(&guard);
    crate::audit::record(&format!("Библиотека игр: добавлена {}", path));
    true
}

pub fn remove(index: usize) -> bool {
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if index < guard.len() {
        let g = guard.remove(index);
        save(&guard);
        crate::audit::record(&format!("Библиотека игр: удалена {}", g.path));
        return true;
    }
    false
}

pub fn update(index: usize, exclude_cpu0: bool, preset: u8) -> bool {
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(g) = guard.get_mut(index) {
        g.exclude_cpu0 = exclude_cpu0;
        g.preset = preset.min(2);
        save(&guard);
        return true;
    }
    false
}

pub fn cycle_preset(index: usize) -> u8 {
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(g) = guard.get_mut(index) {
        g.preset = (g.preset + 1) % 3;
        let p = g.preset;
        save(&guard);
        return p;
    }
    0
}

/// Стандартный диалог Windows «Выбрать .exe игры».
pub fn pick_exe_dialog(owner: isize) -> Option<String> {
    let mut buf = [0u16; 1024];
    let filter: Vec<u16> = "Игры (*.exe)\0*.exe\0Все файлы (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Выберите .exe игры\0".encode_utf16().collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: windows::Win32::Foundation::HWND(owner as *mut c_void),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if !ok.as_bool() {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn read_game_names() -> HashSet<String> {
    let mut names = HashSet::new();
    if let Ok(txt) = fs::read_to_string(r"games.json") {
        let mut rest = txt.as_str();
        while let Some(pos) = rest.find('"') {
            let after = &rest[pos + 1..];
            let Some(end) = after.find('"') else {
                break;
            };
            let token = &after[..end];
            if token.to_lowercase().ends_with(".exe") {
                names.insert(token.to_lowercase());
            }
            rest = &after[end + 1..];
        }
    }
    for extra in [
        "cs2.exe",
        "huntgame.exe",
        "deadbydaylight-win64-shipping.exe",
        "stalcraft.exe",
        "worldoftanks.exe",
        "r5apex.exe",
        "tanki.exe",
        "war thunder.exe",
        "caliber.exe",
        "minecraft.exe",
        "javaw.exe",
    ] {
        names.insert(extra.to_string());
    }
    names
}

fn scan_root(root: &Path, names: &HashSet<String>, out: &mut Vec<String>, budget: &mut usize) {
    if *budget == 0 || !root.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            scan_root(&p, names, out, budget);
        } else if let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_lowercase()) {
            if names.contains(&name) {
                let s = p.to_string_lossy().to_string();
                if !out.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                    out.push(s);
                }
            }
        }
    }
}

/// Автопоиск установленных игр в типичных папках Steam/лаунчеров.
pub fn autodetect() -> usize {
    let names = read_game_names();
    let roots = [
        r"F:\SteamLibrary\steamapps\common",
        r"D:\SteamLibrary\steamapps\common",
        r"E:\SteamLibrary\steamapps\common",
        r"G:\SteamLibrary\steamapps\common",
        r"C:\Program Files (x86)\Steam\steamapps\common",
        r"D:\Games",
        r"F:\Games",
        r"D:\VK Play",
        r"D:\Tanki",
        r"D:\WarThunder",
        r"D:\Wargaming.net",
        r"F:\Tanki",
        r"F:\WarThunder",
        r"G:\Minecraft",
    ];
    let mut found = Vec::new();
    let mut budget = 45_000usize;
    for r in roots {
        scan_root(Path::new(r), &names, &mut found, &mut budget);
        if found.len() >= 24 {
            break;
        }
    }
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    let mut added = 0usize;
    for p in found {
        if guard.iter().any(|g| g.path.eq_ignore_ascii_case(&p)) {
            continue;
        }
        if guard.len() >= 24 {
            break;
        }
        guard.push(GameEntry {
            path: p,
            exclude_cpu0: false,
            preset: 0,
        });
        added += 1;
    }
    if added > 0 {
        save(&guard);
    }
    crate::log(&format!("Автопоиск игр: найдено и добавлено {}", added));
    added
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
}

pub struct Launched {
    pub pid: u32,
    pub handle: isize,
}

/// Запускает игру и возвращает PID + хэндл процесса (для ожидания выхода и affinity).
pub fn launch(index: usize) -> Option<Launched> {
    let entry = list().get(index).cloned()?;
    if !Path::new(&entry.path).exists() {
        crate::log(&format!("Launch failed: файл не найден {}", entry.path));
        return None;
    }
    let child = Command::new(&entry.path).spawn().ok()?;
    let pid = child.id();
    // Child не убивает процесс при Drop; хэндл нужен для ожидания выхода.
    let raw = unsafe {
        OpenProcess(
            0x0010_0000 | 0x0000_1000 | 0x0200, // SYNCHRONIZE | QUERY_LIMITED | SET_INFORMATION
            0,
            pid,
        )
    };
    let _ = child;
    let handle = if raw.is_null() { 0 } else { raw as isize };
    crate::log(&format!("Игра запущена: {} (pid={})", entry.path, pid));
    crate::audit::record(&format!("Запуск игры: {}", entry.name()));
    Some(Launched { pid, handle })
}
