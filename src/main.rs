// GameMode — двухпозиционный твикер для Windows 11 с одиночным экземпляром,
// строгим WhiteList, откатом состояния и встроенной очисткой памяти.
// Без сетевых изменений, без правки реестра, без инъекций в игры, без окна консоли.
#![windows_subsystem = "windows"]

mod accessibility;
mod audit;
mod backup;
mod cleaner;
mod games;
mod gdiplus;
mod gpupref;
mod headset;
mod ipc;
mod memory;
mod metrics;
mod nvapi;
mod settings;
mod state;
mod sysinfo;
mod sysops;
mod timer;
mod tweaks;
mod ui;
mod whitelist;

use std::collections::HashSet;
use std::ffi::c_void;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::IsUserAnAdmin;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG, WM_TIMER,
};

use crate::ipc::Command as IpcCommand;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const AUTO_CLEAN_COOLDOWN: Duration = Duration::from_secs(60);

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetDiskFreeSpaceExW(
        path: *const u16,
        free_available: *mut u64,
        total: *mut u64,
        free_total: *mut u64,
    ) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn SetProcessAffinityMask(process: *mut c_void, mask: usize) -> i32;
    fn GetActiveProcessorCount(group: u32) -> u32;
}

const PROCESS_SET_INFORMATION: u32 = 0x0200;

fn full_cpu_mask() -> usize {
    let n = unsafe { GetActiveProcessorCount(0xFFFF) } as usize;
    if n == 0 {
        1
    } else if n >= usize::BITS as usize {
        usize::MAX
    } else {
        (1usize << n) - 1
    }
}

/// Привязка процесса игры к ядрам: при `exclude_cpu0` исключаем CPU 0,
/// чтобы системные прерывания не вызывали фризы. Возвращает true при успехе.
pub fn apply_game_affinity(pid: u32, exclude_cpu0: bool) -> bool {
    let mask_full = full_cpu_mask();
    let mask = if exclude_cpu0 && mask_full.count_ones() > 1 {
        mask_full & !1usize
    } else {
        mask_full
    };
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = SetProcessAffinityMask(h, mask) != 0;
        CloseHandle(h);
        log(&format!(
            "CPU affinity pid={} exclude_cpu0={} mask=0x{:X} ok={}",
            pid, exclude_cpu0, mask, ok
        ));
        ok
    }
}

#[link(name = "psapi")]
extern "system" {
    #[allow(dead_code)]
    fn EmptyWorkingSet(handle: *mut c_void) -> i32;
}

pub fn stamp() -> String {
    format!(
        "{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    )
}

fn write_log(name: &str, msg: &str) {
    let dir = r"Logs";
    let _ = fs::create_dir_all(dir);
    let path = format!("{}\\{}_{}.log", dir, name, stamp());
    let line = format!("{} {}\r\n", stamp(), msg);
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn log(msg: &str) {
    write_log("gamemode", msg);
}

fn wlog(msg: &str) {
    write_log("gamewatch", msg);
}

fn run_quiet(program: &str, args: &[&str]) -> Option<String> {
    match Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => {
            let mut s = String::from_utf8_lossy(&o.stdout).to_string();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            Some(s)
        }
        Err(_) => None,
    }
}

#[allow(dead_code)]
fn tasklist() -> Vec<(String, u32)> {
    let raw = run_quiet("tasklist", &["/fo", "csv", "/nh"]).unwrap_or_default();
    let mut rows = Vec::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.trim().split("\",\"").collect();
        if parts.len() < 2 {
            continue;
        }
        let name = parts[0].trim_matches('"').to_lowercase();
        let pid = parts[1].trim_matches('"').parse::<u32>().unwrap_or(0);
        if pid != 0 {
            rows.push((name, pid));
        }
    }
    rows
}

fn free_space_gb() -> Option<f64> {
    let path: Vec<u16> = r"F:\".encode_utf16().chain(std::iter::once(0)).collect();
    let mut free_available: u64 = 0;
    let mut total: u64 = 0;
    let mut free_total: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut free_available,
            &mut total,
            &mut free_total,
        )
    };
    if ok != 0 {
        Some(free_available as f64 / 1024.0 / 1024.0 / 1024.0)
    } else {
        None
    }
}

fn all_processes() -> Vec<(u32, String)> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    unsafe {
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let len = entry.sz_exe_file.iter().position(|c| *c == 0).unwrap_or(260);
                let name = String::from_utf16_lossy(&entry.sz_exe_file[..len]).to_lowercase();
                if entry.th32_process_id != 0 && !name.is_empty() {
                    rows.push((entry.th32_process_id, name));
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    rows
}

const EXTRA_BACKGROUND: &[&str] = &[
    "steamwebhelper.exe",
    "telegram.exe",
    "obs64.exe",
    "msedgewebview2.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
];

fn is_quiet_target(name: &str) -> bool {
    if whitelist::is_protected_process(name) {
        return false;
    }
    whitelist::is_background_ai(name)
        || whitelist::is_heavy_background(name)
        || EXTRA_BACKGROUND.iter().any(|p| name.contains(p))
}

struct Controller {
    on: bool,
    snap: state::Snapshot,
    last_clean: Option<Instant>,
    hwnd: Option<HWND>,
    on_flag: Arc<AtomicBool>,
    last_clean_shared: Arc<Mutex<Option<Instant>>>,
}

impl Controller {
    fn new(hwnd: Option<HWND>, on_flag: Arc<AtomicBool>, last_clean_shared: Arc<Mutex<Option<Instant>>>) -> Self {
        Self {
            on: false,
            snap: state::Snapshot::default(),
            last_clean: None,
            hwnd,
            on_flag,
            last_clean_shared,
        }
    }

    fn set_on_state(&mut self, on: bool) {
        self.on = on;
        self.on_flag.store(on, Ordering::Relaxed);
        // Трей обновляется в потоке UI по сообщению WM_GAMEMODE_UI_STATE.
    }

    fn turn_on(&mut self) {
        if self.on {
            settings::update(|s| s.game_mode_enabled = true);
            log("GameMode already ON (game_mode_enabled=true)");
            return;
        }
        log("=== GameMode ON ===");
        if let Some(gb) = free_space_gb() {
            log(&format!("F: free {:.1} GB", gb));
        }
        if let Some(s) = run_quiet(
            "nvidia-smi",
            &[
                "--query-gpu=name,memory.used,memory.total",
                "--format=csv,noheader",
            ],
        ) {
            log(&format!("GPU: {}", s.trim()));
        }

        let procs = all_processes();
        let roots = build_roots();
        let games = game_processes(&roots);
        let game_pids: HashSet<u32> = games.iter().map(|(p, _)| *p).collect();
        let mods = *state::modules().lock().unwrap_or_else(|e| e.into_inner());
        let cfg = settings::get();
        log(&format!(
            "Processes: {}, detected games: {}, active modules: {}/5",
            procs.len(),
            games.len(),
            mods.count_enabled()
        ));

        for (pid, name) in &games {
            state::set_game_boost(*pid, name, &mut self.snap, &log);
            if !whitelist::is_protected_process(name) {
                if let Some(path) = gpupref::exe_path_original_case(*pid) {
                    gpupref::apply_for_game(&path, &mut self.snap, &log);
                }
                if cfg.boosters[1] {
                    apply_game_affinity(*pid, true);
                }
            }
        }
        if mods.clean {
            for (pid, name) in &procs {
                if matches!(
                    name.as_str(),
                    "snippingtool.exe" | "screenclippinghost.exe" | "snapix.exe"
                ) {
                    state::ensure_screenshot_priority(*pid, name, &mut self.snap, &log);
                    continue;
                }
                if game_pids.contains(pid) || !is_quiet_target(name) {
                    continue;
                }
                state::apply_background_isolation(*pid, name, &mut self.snap, &log);
            }
        }
        let admin = is_admin();
        log(&format!("Admin privileges: {}", admin));
        if admin {
            if mods.clean {
                state::apply_service_profile(&mut self.snap, &log);
                nvapi::apply(&mut self.snap, &log);
            }
            if mods.netboost || cfg.boosters[2] {
                state::apply_mmcss(&mut self.snap, &log);
            }
        } else {
            log("WARN: no admin rights — service profile, NVIDIA DRS and MMCSS skipped");
        }
        if mods.timer {
            timer::apply(&mut self.snap, &log);
        }
        if mods.clean {
            accessibility::apply(&mut self.snap, &log);
            state::apply_raw_mouse(&mut self.snap, &log);
        }
        self.snap.save();
        self.set_on_state(true);
        settings::update(|s| s.game_mode_enabled = true);
        log("game_mode_enabled=true сохранён (State\\settings.ini)");
        audit::record("Игровой режим включён: движок запущен, game_mode_enabled=true");

        // Очистка памяти один раз при включении (умный триггер отдельно в фоне).
        if mods.clean {
            self.clean_memory(false);
        }

        let state_dir = r"State";
        let _ = fs::create_dir_all(state_dir);
        let _ = fs::write(format!("{}\\prepared.flag", state_dir), stamp());
        log("Whitelist active. TCP/IP, power, WpnService, MinAnimate and wallpaper untouched.");
        log("=== GameMode ON done ===");
    }

    /// Автовосстановление после запуска/перезагрузки: только рантайм-параметры
    /// (таймер, приоритеты, фон, мышь) — реестр, службы, tweaks и sysops не трогаются.
    fn resume_saved(&mut self) {
        if self.on {
            log("GameMode resume: already ON");
            return;
        }
        log("=== GameMode RESUME (game_mode_enabled=true, runtime-only, registry untouched) ===");
        let mods = *state::modules().lock().unwrap_or_else(|e| e.into_inner());
        let cfg = settings::get();
        let procs = all_processes();
        let roots = build_roots();
        let games = game_processes(&roots);
        let game_pids: HashSet<u32> = games.iter().map(|(p, _)| *p).collect();
        log(&format!(
            "Resume: процессов {}, игр {}, активных модулей {}/5",
            procs.len(),
            games.len(),
            mods.count_enabled()
        ));

        for (pid, name) in &games {
            state::set_game_boost(*pid, name, &mut self.snap, &log);
            if !whitelist::is_protected_process(name) {
                if cfg.boosters[1] {
                    apply_game_affinity(*pid, true);
                }
            }
        }
        if mods.clean {
            for (pid, name) in &procs {
                if matches!(
                    name.as_str(),
                    "snippingtool.exe" | "screenclippinghost.exe" | "snapix.exe"
                ) {
                    state::ensure_screenshot_priority(*pid, name, &mut self.snap, &log);
                    continue;
                }
                if game_pids.contains(pid) || !is_quiet_target(name) {
                    continue;
                }
                state::apply_background_isolation(*pid, name, &mut self.snap, &log);
            }
        }
        if mods.timer {
            timer::apply(&mut self.snap, &log);
        }
        if mods.clean {
            state::apply_raw_mouse(&mut self.snap, &log);
        }
        state::verify_mmcss_readonly(&log);
        self.snap.save();
        self.set_on_state(true);
        settings::update(|s| s.game_mode_enabled = true);
        audit::record("Автовосстановление Игрового режима: рантайм-твики повторно применены, реестр не изменялся");
        log("=== GameMode RESUME done: GAME MODE ON ===");
    }

    fn turn_off_internal(&mut self, persist_off: bool) {
        log("=== GameMode OFF (rollback) ===");
        if self.on {
            self.set_on_state(false);
            self.snap.rollback(&log);
            // Возвращаем всем ещё работающим играм полный набор ядер.
            let roots = build_roots();
            for (pid, _) in game_processes(&roots) {
                apply_game_affinity(pid, false);
            }
        } else {
            log("GameMode already OFF");
        }
        if persist_off {
            settings::update(|s| s.game_mode_enabled = false);
            log("game_mode_enabled=false сохранён (ручное выключение)");
            audit::record("Игровой режим выключен вручную: game_mode_enabled=false");
        } else {
            log("game_mode_enabled сохранён без изменений (авто-выключение или выход)");
        }
        log("=== GameMode OFF done ===");
    }

    fn turn_off(&mut self) {
        self.turn_off_internal(true);
    }

    fn toggle(&mut self) {
        if self.on {
            self.turn_off();
        } else {
            self.turn_on();
        }
    }

    fn clean_memory(&mut self, force: bool) {
        if !force {
            if let Some(last) = self.last_clean {
                if last.elapsed() < AUTO_CLEAN_COOLDOWN {
                    return;
                }
            }
        }
        self.last_clean = Some(Instant::now());
        if let Ok(mut shared) = self.last_clean_shared.lock() {
            *shared = self.last_clean;
        }
        let roots = build_roots();
        let game_pids: HashSet<u32> = game_processes(&roots).into_iter().map(|(p, _)| p).collect();
        let procs: Vec<(u32, String)> = all_processes()
            .into_iter()
            .filter(|(pid, name)| !game_pids.contains(pid) && !whitelist::is_protected_process(name))
            .collect();
        log(&format!("Admin check before memory cleanup: {}", is_admin()));
        let report = memory::cleanup_all(&procs, &log);
        log(&format!("Cleanup report: {:?}", report));
        ui::post_clean_status(report.freed_mb);
    }

    fn trim_unfocused_heavy(&self) {
        if !self.on {
            return;
        }
        let roots = build_roots();
        let game_pids: HashSet<u32> = game_processes(&roots).into_iter().map(|(p, _)| p).collect();
        let procs: Vec<(u32, String)> = all_processes()
            .into_iter()
            .filter(|(pid, name)| !game_pids.contains(pid) && !whitelist::is_protected_process(name))
            .collect();
        memory::trim_unfocused_heavy(&procs, &log);
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    fn auto_optimize(&mut self) {
        let info = sysinfo::detect();
        let mode = if info.ram_gb <= 8.0 {
            "усиленная очистка (<=8 ГБ)"
        } else {
            "мягкий режим (>=16 ГБ)"
        };
        let msg = format!(
            "Подбор оптимума: {} | {} | {} | {} | {:.1} ГБ | {} | {} (без правки питания/сети/Defender)",
            info.device, info.os, info.cpu, info.gpu, info.ram_gb, info.net, mode
        );
        log(&msg);
        audit::record(&msg);
        {
            let mut m = state::modules().lock().unwrap_or_else(|e| e.into_inner());
            m.clean = true;
            m.timer = true;
            m.autogame = true;
            m.netboost = true;
            m.battery = true;
            m.save_all();
        }
        if self.on {
            self.turn_off_internal(false);
        }
        self.turn_on();
        log("Автоподбор профиля завершён");
    }

    fn handle(&mut self, cmd: IpcCommand) -> bool {
        match cmd {
            IpcCommand::AutoOptimize => self.auto_optimize(),
            IpcCommand::CleanCaches => {
                audit::record("Очистка Temp / шейдерного кэша");
                let freed = cleaner::run_all(settings::get().clean_extended, &log);
                ui::post_clean_status(freed);
            }
            IpcCommand::CleanAll => {
                let extended = settings::get().clean_extended;
                audit::record("Запустить Все Ускорения");
                log(&format!(
                    "CleanAll: режим {}",
                    if extended { "расширенный" } else { "простой" }
                ));
                let freed = cleaner::run_all(extended, &log);
                self.clean_memory(true);
                log(&format!("CleanAll: файловые кэши освободили {} МБ", freed));
            }
            IpcCommand::FullRollback => {
                audit::record("Ручное восстановление: исходные значения из бэкапа + откат твиков GameMode");
                let s = sysops::restore_source_values(&log);
                settings::update(|s| s.game_mode_enabled = false);
                audit::full_rollback();
                self.snap = state::Snapshot::default();
                let n = tweaks::rollback_all();
                log(&format!(
                    "FullRollback: блоков исходных значений {}, твиков откачено {}, game_mode_enabled=false",
                    s, n
                ));
                self.set_on_state(false);
                ui::post_ui_state(false);
            }
            IpcCommand::ReloadModules => {
                if self.on {
                    log("Modules changed — transactional reapply");
                    self.turn_off_internal(false);
                    self.turn_on();
                }
            }
            IpcCommand::Trim => self.trim_unfocused_heavy(),
            IpcCommand::Toggle => self.toggle(),
            IpcCommand::On => self.turn_on(),
            IpcCommand::Off => self.turn_off(),
            IpcCommand::AutoOff => self.turn_off_internal(false),
            IpcCommand::ResumeSaved => self.resume_saved(),
            IpcCommand::Clean => self.clean_memory(true),
            IpcCommand::Show => {
                if let Some(hwnd) = self.hwnd {
                    ui::show_window(hwnd);
                }
            }
            IpcCommand::Exit => return false,
        }
        true
    }
}

fn add_root(roots: &mut Vec<String>, p: &str) {
    if p.is_empty() {
        return;
    }
    let trimmed = p.trim_end_matches(['\\', '/']);
    if Path::new(trimmed).exists() {
        let root = format!("{}\\", trimmed.to_lowercase());
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
}

pub(crate) fn build_roots() -> Vec<String> {
    let mut roots = Vec::new();
    let steam_candidates = [
        r"C:\Program Files (x86)\Steam",
        r"C:\Program Files\Steam",
        r"D:\SteamLibrary",
        r"E:\SteamLibrary",
        r"F:\SteamLibrary",
        r"G:\SteamLibrary",
    ];
    for s in steam_candidates {
        if Path::new(s).exists() {
            add_root(&mut roots, s);
            add_root(&mut roots, &format!("{}\\steamapps\\common", s));
            let vdf = format!("{}\\config\\libraryfolders.vdf", s);
            if let Ok(txt) = fs::read_to_string(&vdf) {
                let mut rest = txt.as_str();
                while let Some(pos) = rest.find("\"path\"") {
                    let after = &rest[pos + 6..];
                    if let Some(q1) = after.find('"') {
                        let after2 = &after[q1 + 1..];
                        if let Some(q2) = after2.find('"') {
                            let raw = &after2[..q2];
                            let unescaped = raw.replace("\\\\", "\\");
                            add_root(&mut roots, &unescaped);
                            add_root(&mut roots, &format!("{}\\steamapps\\common", unescaped));
                            rest = &after2[q2 + 1..];
                            continue;
                        }
                    }
                    break;
                }
            }
        }
    }
    for extra in [
        r"D:\Games",
        r"D:\VK Play",
        r"D:\Tanki",
        r"D:\WarThunder",
        r"D:\Wargaming.net",
        r"F:\Games",
        r"G:\Minecraft",
        r"G:\AnomalyStalker",
        r"G:\Xminecraft",
        r"G:\PrismLauncher-Windows-MSVC-Portable-10.0.5",
    ] {
        add_root(&mut roots, extra);
    }
    roots
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 4096];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..size as usize]).to_lowercase())
    }
}

/// Редактируемый список игр рядом с gamemode.exe (games.json).
/// Читается без внешних crates: строки внутри массива "games".
fn load_game_names() -> Vec<String> {
    let path = Path::new(r"games.json");
    let Ok(txt) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let mut in_games = false;
    let mut rest = txt.as_str();
    while let Some(pos) = rest.find('"') {
        let after = &rest[pos + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        let token = &after[..end];
        if token == "games" {
            in_games = true;
        } else if in_games && token.ends_with(".exe") {
            names.push(token.to_lowercase());
        }
        rest = &after[end + 1..];
    }
    for name in games::exe_names() {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub(crate) fn game_processes(roots: &[String]) -> Vec<(u32, String)> {
    let excluded = [
        "steam.exe", "steamwebhelper.exe", "steamservice.exe", "steamcmd.exe",
        "gameoverlayui.exe", "gameoverlayui64.exe", "steamoverlay.exe",
        "gamecenter.exe", "vkgame", "epicgameslauncher.exe", "epicwebhelper.exe",
        "origin.exe", "galaxyclient.exe", "battle.net.exe", "riotclientservices.exe",
        "ealauncher.exe", "hoyopla*", "lgc.exe", "wallpaper64.exe", "wallpaper32.exe",
        "webwallpaper64.exe", "webwallpaper32.exe", "wallpaperservice64.exe",
        "wallpaper_engine.exe", "rainmeter.exe", "soundpad.exe", "voicemeeter.exe",
        "unitycrashhandler64.exe", "crashreportcaliber.exe", "crashreport.exe",
        "explorer.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "conhost.exe", "svchost.exe",
    ];
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() {
        return Vec::new();
    }
    let game_names = load_game_names();
    let mut found = Vec::new();
    unsafe {
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let name_len = entry.sz_exe_file.iter().position(|c| *c == 0).unwrap_or(260);
                let name = String::from_utf16_lossy(&entry.sz_exe_file[..name_len]).to_lowercase();
                let pid = entry.th32_process_id;
                let skip = excluded.iter().any(|e| {
                    if e.contains('*') {
                        name.starts_with(e.trim_end_matches('*'))
                    } else {
                        name == *e
                    }
                });
                if !skip && pid != 0 {
                    let by_name = game_names.iter().any(|g| g == &name);
                    let by_path = process_path(pid)
                        .map(|path| roots.iter().any(|r| path.starts_with(r)))
                        .unwrap_or(false);
                    if by_name || by_path {
                        found.push((pid, name));
                    }
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    found
}

#[allow(dead_code)]
fn recently_prepared() -> bool {
    let p = Path::new(r"State\prepared.flag");
    if let Ok(meta) = fs::metadata(p) {
        if let Ok(t) = meta.modified() {
            if let Ok(age) = SystemTime::now().duration_since(t) {
                return age < Duration::from_secs(30 * 60);
            }
        }
    }
    false
}

fn spawn_watcher(hwnd_raw: usize) {
    thread::spawn(move || {
        let roots = build_roots();
        let state = PathBuf::from(r"State");
        let _ = fs::create_dir_all(&state);
        let session = state.join("game_session.flag");
        let mut active: HashSet<u32> = HashSet::new();
        let mut auto_active = false;
        let mut empty_since: Option<Instant> = None;
        let mut tick = 0u32;

        wlog(&format!("Watcher armed (roots={})", roots.len()));
        for (pid, name) in game_processes(&roots) {
            active.insert(pid);
            wlog(&format!("Already running game: {} ({})", name, pid));
        }
        if !active.is_empty() {
            let _ = fs::write(&session, "active");
        }

        loop {
            thread::sleep(Duration::from_secs(3));
            let autogame = state::modules()
                .lock()
                .map(|m| m.autogame)
                .unwrap_or(true);
            let current_list = game_processes(&roots);
            let current: HashSet<u32> = current_list.iter().map(|(p, _)| *p).collect();

            for (pid, name) in &current_list {
                if !active.contains(pid) {
                    active.insert(*pid);
                    wlog(&format!("Game started: {} ({})", name, pid));
                    if !session.exists() {
                        let _ = fs::write(&session, "active");
                    }
                    empty_since = None;
                    if !auto_active && autogame {
                        ui::post_command(hwnd_raw, IpcCommand::On);
                        auto_active = true;
                        wlog("GameMode ON requested by watcher");
                    }
                }
            }
            let gone: Vec<u32> = active.iter().filter(|p| !current.contains(p)).copied().collect();
            for pid in gone {
                active.remove(&pid);
                wlog(&format!("Game exited: {}", pid));
            }
            if active.is_empty() {
                if session.exists() {
                    let _ = fs::remove_file(&session);
                    wlog("All games exited — session flag cleared.");
                }
                if auto_active {
                    let since = *empty_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= Duration::from_secs(5) && autogame {
                        ui::post_command(hwnd_raw, IpcCommand::AutoOff);
                        auto_active = false;
                        empty_since = None;
                        wlog("GameMode OFF requested by watcher (5s grace elapsed)");
                    }
                }
            } else {
                empty_since = None;
            }
            tick += 1;
            if tick % 20 == 0 {
                wlog(&format!(
                    "Heartbeat: roots={}, active={}",
                    roots.len(),
                    active.len()
                ));
            }
        }
    });
}

fn spawn_memory_monitor(
    hwnd_raw: usize,
    on_flag: Arc<AtomicBool>,
    last_clean: Arc<Mutex<Option<Instant>>>,
) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(3));
        if !on_flag.load(Ordering::Relaxed) {
            continue;
        }
        if !memory::should_auto_clean() {
            continue;
        }
        let cooldown_ok = last_clean
            .lock()
            .map(|t| t.map_or(true, |v| v.elapsed() >= AUTO_CLEAN_COOLDOWN))
            .unwrap_or(false);
        if cooldown_ok {
            log(&format!("Auto clean trigger: {:?}", memory::memory_status()));
            ui::post_command(hwnd_raw, IpcCommand::Clean);
        }
    });
}

fn self_test() {
    let roots = build_roots();
    wlog(&format!("SELF TEST: roots={}", roots.len()));
    wlog(&format!(
        "SELF TEST: Fences protected={}, Wallpaper protected={}, WpnService protected={}",
        whitelist::is_protected_process("Fences.exe"),
        whitelist::is_protected_process("wallpaper64.exe"),
        whitelist::is_protected_service("WpnService")
    ));
    wlog(&format!(
        "SELF TEST: games.json names={:?}",
        load_game_names()
    ));
    wlog("SELF TEST: single instance, toggle, rollback, timer, accessibility and memory cleanup available");
}

fn main() {
    // Рабочая папка = папка exe: State, Logs, Backups, assets ищутся рядом с программой.
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let _ = std::env::set_current_dir(dir);
    }
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        self_test();
        return;
    }
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let cmd = if has("--off") {
        IpcCommand::Off
    } else if has("--on") || has("--prepare") {
        IpcCommand::On
    } else if has("--clean") {
        IpcCommand::Clean
    } else if has("--show") {
        IpcCommand::Show
    } else if has("--exit") {
        IpcCommand::Exit
    } else if has("--watch") {
        // Задача автозапуска: если экземпляр уже есть, просто показываем окно.
        IpcCommand::Show
    } else {
        IpcCommand::Toggle
    };

    let Some(_mutex) = ipc::acquire_single_instance() else {
        log(&format!(
            "Existing instance detected, sending {:?} and exiting",
            cmd
        ));
        if !ipc::send_command(cmd) {
            log("WARN: IPC channel unavailable");
        }
        return;
    };

    log(&format!(
        "=== GameMode primary start (pid={}) ===",
        std::process::id()
    ));
    memory::prepare_privileges(&log);
    log(&format!(
        "Права администратора: {} (восстановление и откат — только вручную по кнопке)",
        if is_admin() { "да" } else { "НЕТ — часть функций недоступна" }
    ));

    let queue = Arc::new(Mutex::new(Vec::<IpcCommand>::new()));
    let ipc_log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|m| log(m));
    ipc::start_pipe_server(Arc::clone(&queue), ipc_log);

    let Some(hwnd) = ui::create_ui() else {
        log("FATAL: failed to create window UI");
        return;
    };
    metrics::start_monitor();
    headset::start_monitor();

    let on_flag = Arc::new(AtomicBool::new(false));
    let last_clean_shared = Arc::new(Mutex::new(None::<Instant>));

    // Воркер выполняет тяжёлое переключение (приоритеты, службы, очистка памяти)
    // в отдельном фоновом потоке, не блокируя цикл сообщений и трей.
    let (worker_tx, worker_rx) = std::sync::mpsc::channel::<IpcCommand>();
    let on_flag_worker = Arc::clone(&on_flag);
    let last_clean_worker = Arc::clone(&last_clean_shared);
    thread::spawn(move || {
        let mut controller = Controller::new(None, on_flag_worker, last_clean_worker);
        while let Ok(cmd) = worker_rx.recv() {
            let alive = match cmd {
                IpcCommand::Exit => {
                    // Только выключение рантайма; оптимизации, системные изменения и флаг
                    // game_mode_enabled остаются до ручного выключения/восстановления.
                    controller.turn_off_internal(false);
                    log("Выход: оптимизации сохранены, game_mode_enabled сохранён (откат — вручную)");
                    false
                }
                _ => controller.handle(cmd),
            };
            ui::post_ui_state(controller.is_on());
            if !alive {
                break;
            }
        }
        ui::post_done();
    });

    let saved_on = settings::get().game_mode_enabled;
    if saved_on {
        log("Автовосстановление: game_mode_enabled=true в State\\settings.ini — запускаю ResumeSaved");
        let _ = worker_tx.send(IpcCommand::ResumeSaved);
    }
    spawn_watcher(hwnd.0 as usize);
    spawn_memory_monitor(hwnd.0 as usize, on_flag, last_clean_shared);
    ui::update_ui_state(saved_on);

    let mut running = true;
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == ui::WM_GAMEMODE_UI_STATE {
                ui::update_ui_state(msg.wParam.0 == 1);
            } else if msg.message == ui::WM_GAMEMODE_CLEAN_STATUS {
                ui::show_clean_status(msg.wParam.0 as i64);
            } else if msg.message == ui::WM_GAMEMODE_DONE {
                running = false;
            } else if msg.message == ipc::WM_GAMEMODE_IPC {
                if let Some(c) = IpcCommand::from_u32(msg.wParam.0 as u32) {
                    log(&format!("Dispatch command: {:?}", c));
                    if c == IpcCommand::Show {
                        // Окно принадлежит потоку UI — показываем здесь, не в воркере.
                        ui::show_window(hwnd);
                    } else {
                        let _ = worker_tx.send(c);
                    }
                }
            } else if msg.message == WM_TIMER {
                if msg.wParam.0 == 1 {
                    if let Ok(mut q) = queue.lock() {
                        for c in q.drain(..) {
                            log(&format!("Dispatch IPC command: {:?}", c));
                            if c == IpcCommand::Show {
                                ui::show_window(hwnd);
                            } else {
                                let _ = worker_tx.send(c);
                            }
                        }
                    }
                } else if msg.wParam.0 == 2 {
                    let _ = worker_tx.send(IpcCommand::Trim);
                } else if msg.wParam.0 == 3 {
                    ui::clear_clean_status();
                } else if msg.wParam.0 == 4 {
                    ui::refresh_battery();
                } else if msg.wParam.0 == 5 {
                    ui::on_tick(hwnd);
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if !running {
                break;
            }
        }
    }
    ui::remove_tray_icon(hwnd);
    log("=== GameMode exit (rollback complete) ===");
}
