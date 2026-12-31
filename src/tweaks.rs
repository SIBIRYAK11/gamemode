// Оптимизации GameMode: 16 твиков по 4 уровням, категории, поиск, пресеты.
// Каждое изменение реестра/службы сначала сохраняет прежнее значение в State\tweaks_state.txt,
// а при выключении/полном откате возвращает его обратно.

use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_BINARY, REG_DWORD, REG_OPEN_CREATE_OPTIONS,
    REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW,
    QueryServiceConfigW, QueryServiceStatusEx, StartServiceW, ENUM_SERVICE_TYPE, QUERY_SERVICE_CONFIGW,
    SC_HANDLE, SC_MANAGER_ALL_ACCESS, SC_STATUS_PROCESS_INFO, SERVICE_ALL_ACCESS,
    SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_ERROR, SERVICE_NO_CHANGE, SERVICE_RUNNING,
    SERVICE_STATUS, SERVICE_STATUS_PROCESS,
};

const STATE_DIR: &str = r"State";
const TWEAKS_FILE: &str = "tweaks_state.txt";
const PRESETS_DIR: &str = r"State\presets";
const KEY_ACCESS: REG_SAM_FLAGS = REG_SAM_FLAGS(0x0002_001F);

#[derive(Clone, Copy, Debug)]
pub struct TweakDef {
    pub id: &'static str,
    pub level: u8,    // 1..4
    pub cat: u8,      // 0..4 (0 = Все, 1 = FPS, 2 = Сеть, 3 = Качество жизни, 4 = Приватность)
    pub title_ru: &'static str,
    pub title_en: &'static str,
    pub desc_ru: &'static str,
    pub desc_en: &'static str,
    pub real: bool,   // реально меняет систему; false = безопасная памятка/настройка приложения
}

pub const CATEGORIES: [(&str, &str); 5] = [
    ("Все", "All"),
    ("FPS и задержка", "FPS & latency"),
    ("Сеть и Пинг", "Network & Ping"),
    ("Качество жизни", "Quality of life"),
    ("Конфиденциальность и Безопасность", "Privacy & Security"),
];

pub const LEVEL_TITLES: [(&str, &str); 4] = [
    ("УРОВЕНЬ 1 — БАЗОВЫЙ", "LEVEL 1 — BASIC"),
    ("УРОВЕНЬ 2 — СРЕДНИЙ", "LEVEL 2 — MEDIUM"),
    ("УРОВЕНЬ 3 — ПРОДВИНУТЫЙ", "LEVEL 3 — ADVANCED"),
    ("УРОВЕНЬ 4 — РАСШИРЕННЫЕ / ЭКСПЕРИМЕНТАЛЬНЫЕ", "LEVEL 4 — EXTENDED / EXPERIMENTAL"),
];

pub const TWEAKS: [TweakDef; 16] = [
    TweakDef { id: "l1_visual", level: 1, cat: 1, title_ru: "Визуальные эффекты для производительности", title_en: "Visual effects for performance", desc_ru: "Отключает лишние анимации окон и тени", desc_en: "Disables extra window animations and shadows", real: true },
    TweakDef { id: "l1_mouse", level: 1, cat: 1, title_ru: "Честная мышь 1:1", title_en: "True 1:1 mouse input", desc_ru: "Убирает акселерацию указателя Windows", desc_en: "Removes Windows pointer acceleration", real: true },
    TweakDef { id: "l1_menu", level: 1, cat: 3, title_ru: "Классическое меню ПКМ в Windows 11", title_en: "Classic right-click menu in Windows 11", desc_ru: "Возвращает полное контекстное меню Проводника", desc_en: "Restores the full Explorer context menu", real: true },
    TweakDef { id: "l1_compact", level: 1, cat: 3, title_ru: "Компактный Проводник + без суффикса «- ярлык»", title_en: "Compact Explorer + no '- shortcut' suffix", desc_ru: "Меньше лишних подписей у ярлыков", desc_en: "Hides redundant shortcut suffix labels", real: true },
    TweakDef { id: "l1_access", level: 1, cat: 3, title_ru: "Отключить залипание клавиш + блок клавиши Win", title_en: "Disable Sticky Keys + block Win key", desc_ru: "Игровая памятка: случайные нажатия не собьют игру", desc_en: "Game memo: accidental key presses won't interrupt play", real: false },
    TweakDef { id: "l1_ecoqos", level: 1, cat: 1, title_ru: "Оптимизация ОЗУ и EcoQoS", title_en: "RAM optimization & EcoQoS", desc_ru: "WorkingSet, standby-список и фоновый EcoQoS", desc_en: "WorkingSet, standby list and background EcoQoS", real: true },
    TweakDef { id: "l2_gamemode", level: 2, cat: 1, title_ru: "Windows Game Mode + FSO + HAGS", title_en: "Windows Game Mode + FSO + HAGS", desc_ru: "Game DVR выкл., полноэкранная оптимизация вкл.", desc_en: "Game DVR off, fullscreen optimizations on", real: true },
    TweakDef { id: "l2_timer", level: 2, cat: 1, title_ru: "Таймер 0.5 мс", title_en: "0.5 ms system timer", desc_ru: "NtSetTimerResolution 0.5 мс на время игры", desc_en: "NtSetTimerResolution 0.5 ms during play", real: true },
    TweakDef { id: "l2_netboost", level: 2, cat: 2, title_ru: "Сетевой пинг-буст (NetworkThrottlingIndex)", title_en: "Network ping boost (NetworkThrottlingIndex)", desc_ru: "0xFFFFFFFF, БЕЗ правки TCP/DNS и без конфликтов с zapret", desc_en: "0xFFFFFFFF, NO TCP/DNS changes, zapret-friendly", real: true },
    TweakDef { id: "l2_autogame", level: 2, cat: 1, title_ru: "Авто-детект игр + Защита от перегрева (>85°C)", title_en: "Auto-detect games + Overheat guard (>85°C)", desc_ru: "GameMode сам включается при старте игры", desc_en: "GameMode turns on automatically when a game starts", real: true },
    TweakDef { id: "l2_ads", level: 2, cat: 4, title_ru: "Сократить рекламу и отслеживание Windows", title_en: "Reduce Windows ads & tracking", desc_ru: "Рекламный ID и рекомендованный контент выключены", desc_en: "Advertising ID and suggested content disabled", real: true },
    TweakDef { id: "l3_sysmain", level: 3, cat: 1, title_ru: "Отключить SysMain / Superfetch (для SSD)", title_en: "Disable SysMain / Superfetch (SSD)", desc_ru: "Служба останавливается на время сессии и вернётся при откате", desc_en: "Service stops for the session and returns on rollback", real: true },
    TweakDef { id: "l3_nvtelemetry", level: 3, cat: 4, title_ru: "Отключить телеметрию NVIDIA", title_en: "Disable NVIDIA telemetry", desc_ru: "Мягкая настройка без удаления драйверов и служб", desc_en: "Soft preference without removing drivers/services", real: false },
    TweakDef { id: "l3_browserupd", level: 3, cat: 3, title_ru: "Отключить автообновление браузеров в фоне", title_en: "Disable background browser auto-updates", desc_ru: "Только на время игровой сессии", desc_en: "Only during the gaming session", real: false },
    TweakDef { id: "l4_uac", level: 4, cat: 4, title_ru: "Настройка UAC (тихий режим без затемнения)", title_en: "UAC setup (quiet mode, no dimming)", desc_ru: "Безопасная памятка: UAC не отключается автоматически", desc_en: "Safe memo: UAC is not changed automatically", real: false },
    TweakDef { id: "l4_defender", level: 4, cat: 4, title_ru: "Памятка по Исключениям Защитника Windows", title_en: "Windows Defender exclusions memo", desc_ru: "Добавляйте папки игр в Исключения вручную", desc_en: "Add game folders to exclusions manually", real: false },
];

pub fn find(id: &str) -> Option<&'static TweakDef> {
    TWEAKS.iter().find(|t| t.id == id)
}

pub fn index_of(id: &str) -> Option<usize> {
    TWEAKS.iter().position(|t| t.id == id)
}

#[derive(Clone, Debug, PartialEq)]
enum PrevData {
    None,
    Dword(u32),
    Sz(Vec<u8>),
    Bin(Vec<u8>),
}

#[derive(Clone, Debug)]
struct BackupEntry {
    tweak: String,
    hive: u8,
    path: String,
    name: String,
    prev: PrevData,
}

#[derive(Clone, Debug, Default)]
struct TweakStore {
    enabled: Vec<String>,
    backups: Vec<BackupEntry>,
    sysmain_backup: Option<(u32, bool)>,
}

fn state_path() -> PathBuf {
    PathBuf::from(STATE_DIR).join(TWEAKS_FILE)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn hex_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        let hi = (bytes[i] as char).to_digit(16).unwrap_or(0) as u8;
        let lo = (bytes[i + 1] as char).to_digit(16).unwrap_or(0) as u8;
        out.push((hi << 4) | lo);
        i += 2;
    }
    out
}

impl TweakStore {
    fn load() -> Self {
        let Ok(txt) = fs::read_to_string(state_path()) else {
            return Self::default();
        };
        let mut st = Self::default();
        for line in txt.lines() {
            let parts: Vec<&str> = line.split('|').collect();
            match parts.first().copied() {
                Some("E") if parts.len() >= 2 => {
                    if !st.enabled.iter().any(|e| e == parts[1]) {
                        st.enabled.push(parts[1].to_string());
                    }
                }
                Some("B") if parts.len() >= 7 => {
                    let hive = parts[2].parse::<u8>().unwrap_or(0);
                    let prev = match parts[5] {
                        "D" => PrevData::Dword(parts[6].parse::<u32>().unwrap_or(0)),
                        "S" => PrevData::Sz(hex_decode(parts[6])),
                        "X" => PrevData::Bin(hex_decode(parts[6])),
                        _ => PrevData::None,
                    };
                    st.backups.push(BackupEntry {
                        tweak: parts[1].to_string(),
                        hive,
                        path: parts[3].to_string(),
                        name: parts[4].to_string(),
                        prev,
                    });
                }
                Some("V") if parts.len() >= 3 => {
                    st.sysmain_backup = Some((
                        parts[1].parse::<u32>().unwrap_or(2),
                        parts[2] == "1",
                    ));
                }
                _ => {}
            }
        }
        st
    }

    fn save(&self) {
        let _ = fs::create_dir_all(STATE_DIR);
        let mut lines = Vec::new();
        for e in &self.enabled {
            lines.push(format!("E|{}", e));
        }
        for b in &self.backups {
            let (kind, data) = match &b.prev {
                PrevData::None => ("N", String::new()),
                PrevData::Dword(v) => ("D", v.to_string()),
                PrevData::Sz(bytes) => ("S", hex_encode(bytes)),
                PrevData::Bin(bytes) => ("X", hex_encode(bytes)),
            };
            lines.push(format!(
                "B|{}|{}|{}|{}|{}|{}",
                b.tweak, b.hive, b.path, b.name, kind, data
            ));
        }
        if let Some((start, running)) = self.sysmain_backup {
            lines.push(format!("V|{}|{}", start, if running { 1 } else { 0 }));
        }
        let _ = fs::write(state_path(), lines.join("\n") + "\n");
    }
}

static STORE: OnceLock<Mutex<TweakStore>> = OnceLock::new();

fn store() -> &'static Mutex<TweakStore> {
    STORE.get_or_init(|| Mutex::new(TweakStore::load()))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hive_root(hive: u8) -> HKEY {
    if hive == 0 {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    }
}

fn hive_short(hive: u8) -> &'static str {
    if hive == 0 {
        "HKCU"
    } else {
        "HKLM"
    }
}

fn reg_read_raw(hive: u8, path: &str, name: &str) -> PrevData {
    let wpath = wide(path);
    let wname = wide(name);
    let mut h = HKEY::default();
    unsafe {
        let err = RegOpenKeyExW(hive_root(hive), PCWSTR(wpath.as_ptr()), None, KEY_ACCESS, &mut h);
        if err.0 != 0 {
            return PrevData::None;
        }
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let err = RegQueryValueExW(
            h,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
        if err.0 != 0 {
            let _ = RegCloseKey(h);
            return PrevData::None;
        }
        let mut buf = vec![0u8; size as usize + 2];
        let err = RegQueryValueExW(
            h,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(h);
        if err.0 != 0 {
            return PrevData::None;
        }
        buf.truncate(size as usize);
        if ty == REG_DWORD && buf.len() >= 4 {
            PrevData::Dword(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]))
        } else if ty == REG_SZ {
            PrevData::Sz(buf)
        } else {
            PrevData::Bin(buf)
        }
    }
}

fn reg_write_raw(hive: u8, path: &str, name: &str, data: &PrevData) -> bool {
    let wpath = wide(path);
    let wname = wide(name);
    let mut h = HKEY::default();
    unsafe {
        let err = RegCreateKeyExW(
            hive_root(hive),
            PCWSTR(wpath.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPEN_CREATE_OPTIONS(0),
            KEY_ACCESS,
            None,
            &mut h,
            None,
        );
        if err.0 != 0 {
            return false;
        }
        let ok = match data {
            PrevData::None => RegDeleteValueW(h, PCWSTR(wname.as_ptr())).0 == 0,
            PrevData::Dword(v) => {
                let bytes = v.to_le_bytes();
                RegSetValueExW(h, PCWSTR(wname.as_ptr()), None, REG_DWORD, Some(&bytes)).0 == 0
            }
            PrevData::Sz(bytes) => {
                RegSetValueExW(h, PCWSTR(wname.as_ptr()), None, REG_SZ, Some(bytes)).0 == 0
            }
            PrevData::Bin(bytes) => {
                RegSetValueExW(h, PCWSTR(wname.as_ptr()), None, REG_BINARY, Some(bytes)).0 == 0
            }
        };
        let _ = RegCloseKey(h);
        ok
    }
}

fn set_reg(b: &mut TweakStore, tweak: &str, hive: u8, path: &str, name: &str, val: &PrevData) -> bool {
    let exists = b
        .backups
        .iter()
        .any(|e| e.tweak == tweak && e.hive == hive && e.path == path && e.name == name);
    if !exists {
        let prev = reg_read_raw(hive, path, name);
        b.backups.push(BackupEntry {
            tweak: tweak.to_string(),
            hive,
            path: path.to_string(),
            name: name.to_string(),
            prev,
        });
    }
    let ok = reg_write_raw(hive, path, name, val);
    crate::log(&format!(
        "TWEAK {}: {} {}\\{} -> {}",
        tweak,
        hive_short(hive),
        path,
        name,
        if ok { "OK" } else { "FAIL" }
    ));
    ok
}

fn dword(v: u32) -> PrevData {
    PrevData::Dword(v)
}

fn sz(v: &str) -> PrevData {
    let mut bytes = Vec::new();
    for u in v.encode_utf16().chain(std::iter::once(0)) {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    PrevData::Sz(bytes)
}

fn service_running(svc: SC_HANDLE) -> bool {
    let mut st = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    let size = std::mem::size_of::<SERVICE_STATUS_PROCESS>();
    let buf = unsafe { std::slice::from_raw_parts_mut(&mut st as *mut SERVICE_STATUS_PROCESS as *mut u8, size) };
    let ok = unsafe { QueryServiceStatusEx(svc, SC_STATUS_PROCESS_INFO, Some(buf), &mut needed) };
    ok.is_ok() && st.dwCurrentState == SERVICE_RUNNING
}

fn sysmain_change(enable_disable: bool, store: &mut TweakStore) -> bool {
    unsafe {
        let Ok(scm) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) else {
            crate::log("WARN: SysMain: SCM access denied");
            return false;
        };
        let name = wide("SysMain");
        let Ok(svc) = OpenServiceW(scm, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS) else {
            let _ = CloseServiceHandle(scm);
            crate::log("WARN: SysMain service unavailable");
            return false;
        };
        let mut ok = false;
        if enable_disable {
            let mut needed = 0u32;
            let _ = QueryServiceConfigW(svc, None, 0, &mut needed);
            if needed > 0 {
                let size = (needed as usize + 7) & !7;
                let mut buf = vec![0u8; size];
                if QueryServiceConfigW(
                    svc,
                    Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
                    size as u32,
                    &mut needed,
                )
                .is_ok()
                {
                    let cfg = &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
                    let was_running = service_running(svc);
                    if store.sysmain_backup.is_none() {
                        store.sysmain_backup = Some((cfg.dwStartType.0, was_running));
                    }
                    if was_running {
                        let _ = ControlService(svc, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default());
                    }
                    let res = ChangeServiceConfigW(
                        svc,
                        ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                        SERVICE_DEMAND_START,
                        SERVICE_ERROR(SERVICE_NO_CHANGE),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        None,
                        PCWSTR::null(),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        PCWSTR::null(),
                    );
                    ok = res.is_ok();
                    crate::log(&format!("SysMain: disabled for session, ChangeServiceConfig ok={}", ok));
                }
            }
        } else if let Some((start, was_running)) = store.sysmain_backup.take() {
            let res = ChangeServiceConfigW(
                svc,
                ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                windows::Win32::System::Services::SERVICE_START_TYPE(start),
                SERVICE_ERROR(SERVICE_NO_CHANGE),
                PCWSTR::null(),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            );
            if was_running {
                let _ = StartServiceW(svc, None);
            }
            ok = res.is_ok();
            crate::log(&format!("SysMain: restored start={} running={} ok={}", start, was_running, ok));
        }
        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);
        ok
    }
}

fn set_module(clean: Option<bool>, timer: Option<bool>, autogame: Option<bool>, netboost: Option<bool>) {
    let mut m = crate::state::modules().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = clean {
        m.clean = v;
    }
    if let Some(v) = timer {
        m.timer = v;
    }
    if let Some(v) = autogame {
        m.autogame = v;
    }
    if let Some(v) = netboost {
        m.netboost = v;
    }
    m.save_all();
}

fn apply_tweak(id: &str, st: &mut TweakStore) -> bool {
    match id {
        "l1_visual" => {
            let p = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects";
            set_reg(st, id, 0, p, "VisualFXSetting", &dword(2));
        }
        "l1_mouse" => {
            let p = r"Control Panel\Mouse";
            set_reg(st, id, 0, p, "MouseSpeed", &sz("0"));
            set_reg(st, id, 0, p, "MouseThreshold1", &sz("0"));
            set_reg(st, id, 0, p, "MouseThreshold2", &sz("0"));
        }
        "l1_menu" => {
            let p = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";
            set_reg(st, id, 0, p, "", &sz(""));
        }
        "l1_compact" => {
            let p = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
            set_reg(st, id, 0, p, "link", &dword(0));
        }
        "l1_access" | "l3_nvtelemetry" | "l3_browserupd" | "l4_uac" | "l4_defender" => {
            crate::log(&format!("TWEAK {}: безопасная памятка активирована (система не изменяется)", id));
        }
        "l1_ecoqos" => set_module(Some(true), None, None, None),
        "l2_gamemode" => {
            let p = r"System\GameConfigStore";
            set_reg(st, id, 0, p, "GameDVR_Enabled", &dword(0));
            set_reg(st, id, 0, p, "GameDVR_FSEBehaviorMode", &dword(2));
            let p2 = r"Software\Microsoft\GameBar";
            set_reg(st, id, 0, p2, "AutoGameModeEnabled", &dword(1));
            set_reg(st, id, 0, p2, "AllowAutoGameMode", &dword(1));
        }
        "l2_timer" => set_module(None, Some(true), None, None),
        "l2_netboost" => {
            let p = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
            set_reg(st, id, 1, p, "NetworkThrottlingIndex", &dword(0xFFFF_FFFF));
            set_module(None, None, None, Some(true));
        }
        "l2_autogame" => set_module(None, None, Some(true), None),
        "l2_ads" => {
            let p = r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo";
            set_reg(st, id, 0, p, "Enabled", &dword(0));
            let p2 = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
            set_reg(st, id, 0, p2, "SubscribedContent-338389Enabled", &dword(0));
            set_reg(st, id, 0, p2, "SilentInstalledAppsEnabled", &dword(0));
            set_reg(st, id, 0, p2, "SubscribedContent-310093Enabled", &dword(0));
            let p3 = r"Software\Microsoft\Windows\CurrentVersion\Privacy";
            set_reg(st, id, 0, p3, "TailoredExperiencesWithDiagnosticDataEnabled", &dword(0));
        }
        "l3_sysmain" => {
            let _ = sysmain_change(true, st);
        }
        _ => {}
    }
    true
}

fn restore_tweak(id: &str, st: &mut TweakStore) {
    // Специальная очистка ключа классического меню, если он был создан нами.
    if id == "l1_menu" {
        let _ = crate::run_quiet(
            "C:\\Windows\\System32\\reg.exe",
            &[
                "delete",
                r"HKCU\Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}",
                "/f",
            ],
        );
    }
    if id == "l3_sysmain" {
        let _ = sysmain_change(false, st);
    }
    let entries: Vec<BackupEntry> = st.backups.iter().filter(|b| b.tweak == id).cloned().collect();
    for b in entries {
        let ok = reg_write_raw(b.hive, &b.path, &b.name, &b.prev);
        crate::log(&format!(
            "TWEAK {} restore: {} {}\\{} [{}] -> {}",
            id,
            hive_short(b.hive),
            b.path,
            b.name,
            match b.prev { PrevData::None => "удалено", _ => "возвращено" },
            if ok { "OK" } else { "FAIL" }
        ));
    }
    st.backups.retain(|b| b.tweak != id);
    match id {
        "l1_ecoqos" => set_module(Some(false), None, None, None),
        "l2_timer" => set_module(None, Some(false), None, None),
        "l2_netboost" => set_module(None, None, None, Some(false)),
        "l2_autogame" => set_module(None, None, Some(false), None),
        _ => {}
    }
}

pub fn is_enabled(id: &str) -> bool {
    store()
        .lock()
        .map(|s| s.enabled.iter().any(|e| e == id))
        .unwrap_or(false)
}

pub fn enabled_count() -> usize {
    store().lock().map(|s| s.enabled.len()).unwrap_or(0)
}

pub fn enabled_ids() -> Vec<String> {
    store().lock().map(|s| s.enabled.clone()).unwrap_or_default()
}

/// Включает/выключает твик. Возвращает новое состояние.
pub fn set_enabled(id: &str, on: bool) -> bool {
    let Some(def) = find(id) else {
        return false;
    };
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    let cur = st.enabled.iter().any(|e| e == id);
    if on && !cur {
        apply_tweak(id, &mut st);
        st.enabled.push(id.to_string());
        crate::audit::record(&format!("Оптимизация '{}' -> ВКЛ", def.title_ru));
    } else if !on && cur {
        restore_tweak(id, &mut st);
        st.enabled.retain(|e| e != id);
        crate::audit::record(&format!("Оптимизация '{}' -> ВЫКЛ (откат)", def.title_ru));
    }
    st.save();
    on
}

pub fn set_with_modules_sync(id: &str, on: bool) {
    let _ = set_enabled(id, on);
}

pub fn preset_light() -> Vec<&'static str> {
    TWEAKS
        .iter()
        .filter(|t| t.level == 1 || t.id == "l2_timer" || t.id == "l2_netboost" || t.id == "l2_autogame")
        .map(|t| t.id)
        .collect()
}

pub fn preset_powerful() -> Vec<&'static str> {
    TWEAKS
        .iter()
        .filter(|t| t.level <= 3)
        .map(|t| t.id)
        .collect()
}

/// Применяет пресет как точный набор: лишние твики выключаются, нужные включаются.
pub fn apply_ids(ids: &[String], log: &dyn Fn(&str)) -> (usize, usize) {
    let total = ids.len();
    let current = enabled_ids();
    for cur in current {
        if !ids.iter().any(|i| i == &cur) {
            set_enabled(&cur, false);
        }
    }
    let mut done = 0usize;
    for id in ids {
        if !is_enabled(id) {
            set_enabled(id, true);
        }
        done += 1;
        if let Some(def) = find(id) {
            log(&format!("Пресет: активировано {}/{} — {}", done, total, def.title_ru));
        }
    }
    (done, total)
}

fn sanitize_json(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ").replace('\r', " ")
}

fn json_unescape(s: &str) -> String {
    s.replace("\\\"", "\"").replace("\\\\", "\\")
}

fn presets_dir() -> PathBuf {
    PathBuf::from(PRESETS_DIR)
}

/// Сохраняет текущий набор включённых твиков в JSON-пресет. Возвращает имя пресета.
pub fn save_custom_preset() -> Option<String> {
    let _ = fs::create_dir_all(presets_dir());
    let count = fs::read_dir(presets_dir())
        .map(|r| r.flatten().count())
        .unwrap_or(0);
    let name = format!("Мой пресет {}", count + 1);
    let ids = enabled_ids();
    let list = ids
        .iter()
        .map(|i| format!("\"{}\"", sanitize_json(i)))
        .collect::<Vec<_>>()
        .join(", ");
    let json = format!(
        "{{\n  \"name\": \"{}\",\n  \"created\": \"{}\",\n  \"tweaks\": [{}]\n}}\n",
        sanitize_json(&name),
        crate::stamp(),
        list
    );
    let path = presets_dir().join(format!("custom_{}.json", crate::stamp()));
    if fs::write(&path, json).is_ok() {
        crate::log(&format!("Пользовательский пресет сохранён: {}", path.display()));
        Some(name)
    } else {
        None
    }
}

/// Читает пользовательские пресеты из State\presets\*.json.
pub fn custom_presets() -> Vec<(String, String, Vec<String>)> {
    let mut out = Vec::new();
    let Ok(dir) = fs::read_dir(presets_dir()) else {
        return out;
    };
    let mut files: Vec<PathBuf> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
        .collect();
    files.sort();
    for p in files {
        let Ok(txt) = fs::read_to_string(&p) else {
            continue;
        };
        let name = extract_json_string(&txt, "name").unwrap_or_else(|| "Пресет".to_string());
        let mut ids = Vec::new();
        if let Some(pos) = txt.find("\"tweaks\"") {
            let rest = &txt[pos..];
            if let (Some(a), Some(b)) = (rest.find('['), rest.find(']')) {
                for part in rest[a + 1..b].split(',') {
                    let t = part.trim().trim_matches('"');
                    if find(t).is_some() {
                        ids.push(t.to_string());
                    }
                }
            }
        }
        let file_name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        out.push((name, file_name, ids));
    }
    out
}

fn extract_json_string(txt: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let pos = txt.find(&needle)?;
    let rest = &txt[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let after = after.strip_prefix('"')?;
    let end = after.find('"')?;
    Some(json_unescape(&after[..end]))
}

pub fn delete_custom_preset(file_name: &str) -> bool {
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return false;
    }
    fs::remove_file(presets_dir().join(file_name)).is_ok()
}

/// Полный откат всех оптимизаций (например, при выходе или кнопке «Полный откат»).
pub fn rollback_all() -> usize {
    let ids = enabled_ids();
    let mut count = 0usize;
    for id in ids {
        set_enabled(&id, false);
        count += 1;
    }
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    // Подчищаем осиротевшие записи бэкапов.
    if !st.backups.is_empty() {
        let leftovers: Vec<BackupEntry> = st.backups.clone();
        for b in leftovers {
            let _ = reg_write_raw(b.hive, &b.path, &b.name, &b.prev);
        }
        st.backups.clear();
    }
    if st.sysmain_backup.is_some() {
        let _ = sysmain_change(false, &mut st);
    }
    st.save();
    crate::log(&format!("Tweaks rollback: {} шт.", count));
    count
}

/// Если предыдущий запуск завершился аварийно и остались незакрытые бэкапы — откатываем.
pub fn recover_if_crashed() {
    let st = store().lock().unwrap_or_else(|e| e.into_inner());
    let pending = !st.backups.is_empty() || !st.enabled.is_empty() || st.sysmain_backup.is_some();
    drop(st);
    if pending {
        crate::log("Обнаружены незавершённые оптимизации прошлого запуска — выполняю откат");
        let _ = rollback_all();
    }
}
