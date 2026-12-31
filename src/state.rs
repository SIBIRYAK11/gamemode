// Снимок изменяемых приоритетов и служб + файл состояния для отката после сбоя.
// Белый список проверяется при каждом изменении.

use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
    REG_DWORD, REG_SAM_FLAGS, REG_SZ,
};
use windows::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW,
    QueryServiceConfigW, QueryServiceStatusEx, StartServiceW, QUERY_SERVICE_CONFIGW,
    SC_HANDLE, SC_MANAGER_ALL_ACCESS, SC_STATUS_PROCESS_INFO, SERVICE_ALL_ACCESS,
    SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_NO_CHANGE, SERVICE_RUNNING,
    SERVICE_STATUS, SERVICE_STATUS_PROCESS,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessInformation, OpenProcess, SetPriorityClass, SetProcessInformation,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION_CLASS, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION,
};

use crate::whitelist;

pub const STATE_DIR: &str = r"State";
const STATE_FILE: &str = "gamemode_active.state";
const MODULES_FILE: &str = "modules.json";
const KEY_ACCESS: REG_SAM_FLAGS = REG_SAM_FLAGS(0x0002_001F);

/// Включаемые карточки модулей (Dark Anime style UI).
#[derive(Clone, Copy, Debug)]
pub struct Modules {
    pub clean: bool,     // Очистка памяти и EcoQoS
    pub timer: bool,     // Таймер 0.5 мс
    pub autogame: bool,  // Авто-детект игр
    pub netboost: bool,  // Сетевой пинг-буст (MMCSS, без правки TCP)
    pub battery: bool,   // Заряд наушников RS322 ROX / таймер батареи
}

impl Default for Modules {
    fn default() -> Self {
        Self {
            clean: true,
            timer: true,
            autogame: true,
            netboost: true,
            battery: true,
        }
    }
}

impl Modules {
    pub fn count_enabled(&self) -> usize {
        [
            self.clean,
            self.timer,
            self.autogame,
            self.netboost,
            self.battery,
        ]
        .iter()
        .filter(|v| **v)
        .count()
    }

    pub fn set(&mut self, index: usize, value: bool) {
        match index {
            0 => self.clean = value,
            1 => self.timer = value,
            2 => self.autogame = value,
            3 => self.netboost = value,
            4 => self.battery = value,
            _ => {}
        }
        let _ = fs::create_dir_all(STATE_DIR);
        let txt = format!(
            "{{\n  \"clean\": {},\n  \"timer\": {},\n  \"autogame\": {},\n  \"netboost\": {},\n  \"battery\": {}\n}}\n",
            self.clean, self.timer, self.autogame, self.netboost, self.battery
        );
        let _ = fs::write(PathBuf::from(STATE_DIR).join(MODULES_FILE), txt);
    }

    pub fn save_all(&self) {
        let _ = fs::create_dir_all(STATE_DIR);
        let txt = format!(
            "{{\n  \"clean\": {},\n  \"timer\": {},\n  \"autogame\": {},\n  \"netboost\": {},\n  \"battery\": {}\n}}\n",
            self.clean, self.timer, self.autogame, self.netboost, self.battery
        );
        let _ = fs::write(PathBuf::from(STATE_DIR).join(MODULES_FILE), txt);
    }

    pub fn load() -> Self {
        let mut m = Self::default();
        let Ok(txt) = fs::read_to_string(PathBuf::from(STATE_DIR).join(MODULES_FILE)) else {
            return m;
        };
        for name in ["clean", "timer", "autogame", "netboost", "battery"] {
            if let Some(pos) = txt.find(&format!("\"{}\"", name)) {
                let after = &txt[pos + name.len() + 2..];
                if let Some(v) = after.trim_start().strip_prefix(':') {
                    let val = v.trim_start().starts_with("true");
                    m.set_by_name(name, val);
                }
            }
        }
        m
    }

    fn set_by_name(&mut self, name: &str, val: bool) {
        match name {
            "clean" => self.clean = val,
            "timer" => self.timer = val,
            "autogame" => self.autogame = val,
            "netboost" => self.netboost = val,
            "battery" => self.battery = val,
            _ => {}
        }
    }
}

static MODULES: OnceLock<Mutex<Modules>> = OnceLock::new();

pub fn modules() -> &'static Mutex<Modules> {
    MODULES.get_or_init(|| Mutex::new(Modules::load()))
}

pub fn toggle_module(index: usize) -> Modules {
    let mut guard = modules().lock().unwrap_or_else(|e| e.into_inner());
    let current = [
        guard.clean,
        guard.timer,
        guard.autogame,
        guard.netboost,
        guard.battery,
    ]
    .get(index)
    .copied()
    .unwrap_or(false);
    guard.set(index, !current);
    *guard
}

/// Снимок MMCSS Tasks\Games и NetworkThrottlingIndex.
#[derive(Clone, Debug)]
pub struct MmcssEntry {
    pub gpu_priority: u32,
    pub priority: u32,
    pub scheduling_category: String,
    pub network_throttling: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct MouseEntry {
    pub speed: i32,
    pub threshold1: i32,
    pub threshold2: i32,
}
// Некритичные службы, которые безопасно остановить и гарантированно вернуть.
const SAFE_SERVICES: &[&str] = &["SysMain", "WSearch"];
const PROCESS_MEMORY_PRIORITY: PROCESS_INFORMATION_CLASS = PROCESS_INFORMATION_CLASS(0);
const PROCESS_POWER_THROTTLING: PROCESS_INFORMATION_CLASS = PROCESS_INFORMATION_CLASS(4);
const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;
const IDLE_PRIORITY_CLASS: u32 = 0x0040;
const HIGH_PRIORITY_CLASS: u32 = 0x0080;
const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x8000;
const PROCESS_MODE_BACKGROUND_END: u32 = 0x0020_0000;
const PROCESS_IO_PRIORITY: u32 = 33; // NtQuery/NtSetInformationProcess: ProcessIoPriority
const IO_PRIORITY_VERY_LOW: u32 = 0;
const IO_PRIORITY_NORMAL: u32 = 2;
const MEMORY_PRIORITY_VERY_LOW: u32 = 1;
const MEMORY_PRIORITY_NORMAL: u32 = 5;

type NtQueryInformationProcessFn =
    unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32, *mut u32) -> i32;
type NtSetInformationProcessFn =
    unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> i32;

fn nt_query_process_info() -> Option<NtQueryInformationProcessFn> {
    static CACHE: OnceLock<Option<NtQueryInformationProcessFn>> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let dll = wide("ntdll.dll");
        let module = windows::Win32::System::LibraryLoader::LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
        let f = GetProcAddress(module, PCSTR(b"NtQueryInformationProcess\0".as_ptr()))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQueryInformationProcessFn>(f))
    })
}

fn nt_set_process_info() -> Option<NtSetInformationProcessFn> {
    static CACHE: OnceLock<Option<NtSetInformationProcessFn>> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let dll = wide("ntdll.dll");
        let module = windows::Win32::System::LibraryLoader::LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
        let f = GetProcAddress(module, PCSTR(b"NtSetInformationProcess\0".as_ptr()))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, NtSetInformationProcessFn>(f))
    })
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct ProcessPowerThrottlingState {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct MemoryPriorityInformation {
    memory_priority: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct PowerStateEntry {
    pub control_mask: u32,
    pub state_mask: u32,
}

#[derive(Clone, Debug)]
pub struct PriorityEntry {
    pub pid: u32,
    pub name: String,
    pub original_class: u32,
    pub background_mode: bool,
    pub power_state: Option<PowerStateEntry>,
    pub memory_priority: Option<u32>,
    pub io_priority: Option<u32>,
    pub is_game: bool,
}

#[derive(Clone, Debug)]
pub struct ServiceEntry {
    pub name: String,
    pub original_start_type: u32,
    pub was_running: bool,
}

#[derive(Clone, Debug)]
pub struct TimerEntry {
    pub min: u32,
    pub max: u32,
    pub current: u32,
    pub applied: bool,
}

#[derive(Clone, Debug)]
pub struct GpuPrefEntry {
    pub exe_path: String,
    pub had_value: bool,
    pub old_value: String,
}

#[derive(Clone, Debug)]
pub struct AccessibilityEntry {
    pub sticky: u32,
    pub filter: u32,
    pub toggle: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub priorities: Vec<PriorityEntry>,
    pub services: Vec<ServiceEntry>,
    pub timer: Option<TimerEntry>,
    pub gpu_prefs: Vec<GpuPrefEntry>,
    pub accessibility: Option<AccessibilityEntry>,
    pub mmcss: Option<MmcssEntry>,
    pub mouse: Option<MouseEntry>,
    pub nvidia_backup: Option<String>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn state_file() -> PathBuf {
    PathBuf::from(STATE_DIR).join(STATE_FILE)
}

impl Snapshot {
    pub fn save(&self) {
        let _ = fs::create_dir_all(STATE_DIR);
        let mut lines = Vec::new();
        for p in &self.priorities {
            let (ctrl, state) = match p.power_state {
                Some(ps) => (ps.control_mask.to_string(), ps.state_mask.to_string()),
                None => ("-1".to_string(), "-1".to_string()),
            };
            let mem = p.memory_priority.map_or("-1".to_string(), |v| v.to_string());
            let io = p.io_priority.map_or("-1".to_string(), |v| v.to_string());
            lines.push(format!(
                "P|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                p.pid,
                p.name,
                p.original_class,
                if p.background_mode { 1 } else { 0 },
                ctrl,
                state,
                if p.is_game { 1 } else { 0 },
                mem,
                io
            ));
        }
        for s in &self.services {
            lines.push(format!(
                "S|{}|{}|{}",
                s.name,
                s.original_start_type,
                if s.was_running { 1 } else { 0 }
            ));
        }
        if let Some(t) = &self.timer {
            lines.push(format!(
                "T|{}|{}|{}|{}",
                t.min,
                t.max,
                t.current,
                if t.applied { 1 } else { 0 }
            ));
        }
        for g in &self.gpu_prefs {
            lines.push(format!(
                "G|{}|{}|{}",
                g.exe_path,
                if g.had_value { 1 } else { 0 },
                g.old_value
            ));
        }
        if let Some(a) = &self.accessibility {
            lines.push(format!("A|{}|{}|{}", a.sticky, a.filter, a.toggle));
        }
        if let Some(m) = &self.mmcss {
            lines.push(format!(
                "M|{}|{}|{}|{}",
                m.gpu_priority, m.priority, m.scheduling_category, m.network_throttling
            ));
        }
        if let Some(u) = &self.mouse {
            lines.push(format!("U|{}|{}|{}", u.speed, u.threshold1, u.threshold2));
        }
        if let Some(n) = &self.nvidia_backup {
            lines.push(format!("N|{}", n));
        }
        let _ = fs::write(state_file(), lines.join("\n"));
    }

    pub fn load() -> Option<Self> {
        let txt = fs::read_to_string(state_file()).ok()?;
        let mut snap = Snapshot::default();
        for line in txt.lines() {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() < 4 {
                continue;
            }
            match parts[0] {
                "P" => {
                    if let (Ok(pid), Ok(class)) = (parts[1].parse::<u32>(), parts[3].parse::<u32>()) {
                        let bg = parts.get(4).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) == 1;
                        let ctrl = parts.get(5).and_then(|v| v.parse::<u32>().ok());
                        let mask = parts.get(6).and_then(|v| v.parse::<u32>().ok());
                        let is_game = parts.get(7).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) == 1;
                        let mem = parts.get(8).and_then(|v| v.parse::<u32>().ok());
                        let io = parts.get(9).and_then(|v| v.parse::<u32>().ok());
                        snap.priorities.push(PriorityEntry {
                            pid,
                            name: parts[2].to_string(),
                            original_class: class,
                            background_mode: bg,
                            power_state: match (ctrl, mask) {
                                (Some(control_mask), Some(state_mask)) => {
                                    Some(PowerStateEntry { control_mask, state_mask })
                                }
                                _ => None,
                            },
                            memory_priority: mem,
                            io_priority: io,
                            is_game,
                        });
                    }
                }
                "S" => {
                    if let (Ok(st), Ok(run)) = (parts[2].parse::<u32>(), parts[3].parse::<u32>()) {
                        snap.services.push(ServiceEntry {
                            name: parts[1].to_string(),
                            original_start_type: st,
                            was_running: run == 1,
                        });
                    }
                }
                _ => {}
            }
            // Секции с произвольным текстом (пути, значения реестра)
            if line.starts_with("T|") {
                let p: Vec<&str> = line.splitn(5, '|').collect();
                if let (Some(min), Some(max), Some(cur)) = (
                    p.get(1).and_then(|v| v.parse::<u32>().ok()),
                    p.get(2).and_then(|v| v.parse::<u32>().ok()),
                    p.get(3).and_then(|v| v.parse::<u32>().ok()),
                ) {
                    snap.timer = Some(TimerEntry {
                        min,
                        max,
                        current: cur,
                        applied: p.get(4).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) == 1,
                    });
                }
            } else if line.starts_with("G|") {
                let p: Vec<&str> = line.splitn(4, '|').collect();
                if let Some(path) = p.get(1) {
                    snap.gpu_prefs.push(GpuPrefEntry {
                        exe_path: (*path).to_string(),
                        had_value: p.get(2).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) == 1,
                        old_value: p.get(3).copied().unwrap_or("").to_string(),
                    });
                }
            } else if line.starts_with("A|") {
                let p: Vec<&str> = line.splitn(4, '|').collect();
                if let (Some(sticky), Some(filter), Some(toggle)) = (
                    p.get(1).and_then(|v| v.parse::<u32>().ok()),
                    p.get(2).and_then(|v| v.parse::<u32>().ok()),
                    p.get(3).and_then(|v| v.parse::<u32>().ok()),
                ) {
                    snap.accessibility = Some(AccessibilityEntry { sticky, filter, toggle });
                }
            } else if line.starts_with("M|") {
                let p: Vec<&str> = line.splitn(5, '|').collect();
                if let (Some(gpu), Some(prio), Some(net)) = (
                    p.get(1).and_then(|v| v.parse::<u32>().ok()),
                    p.get(2).and_then(|v| v.parse::<u32>().ok()),
                    p.get(4).and_then(|v| v.parse::<u32>().ok()),
                ) {
                    snap.mmcss = Some(MmcssEntry {
                        gpu_priority: gpu,
                        priority: prio,
                        scheduling_category: p.get(3).copied().unwrap_or("Medium").to_string(),
                        network_throttling: net,
                    });
                }
            } else if line.starts_with("U|") {
                let p: Vec<&str> = line.splitn(4, '|').collect();
                if let (Some(speed), Some(t1), Some(t2)) = (
                    p.get(1).and_then(|v| v.parse::<i32>().ok()),
                    p.get(2).and_then(|v| v.parse::<i32>().ok()),
                    p.get(3).and_then(|v| v.parse::<i32>().ok()),
                ) {
                    snap.mouse = Some(MouseEntry { speed, threshold1: t1, threshold2: t2 });
                }
            } else if line.starts_with("N|") {
                if let Some(path) = line.splitn(2, '|').nth(1) {
                    snap.nvidia_backup = Some(path.to_string());
                }
            }
        }
        Some(snap)
    }

    pub fn clear() {
        let _ = fs::remove_file(state_file());
    }

    pub fn is_empty(&self) -> bool {
        self.priorities.is_empty()
            && self.services.is_empty()
            && self.timer.is_none()
            && self.gpu_prefs.is_empty()
            && self.accessibility.is_none()
            && self.mmcss.is_none()
            && self.mouse.is_none()
            && self.nvidia_backup.is_none()
    }

    /// Полный возврат приоритетов и служб в исходное состояние.
    pub fn rollback(&self, log: &dyn Fn(&str)) {
        if self.is_empty() {
            log("Rollback: nothing to restore");
            return;
        }
        crate::accessibility::restore(self.accessibility.as_ref(), &log);
        crate::gpupref::restore(&self.gpu_prefs, &log);
        if let Some(m) = &self.mmcss {
            restore_mmcss(m, &log);
        }
        if let Some(u) = &self.mouse {
            restore_mouse(u, &log);
        }
        crate::nvapi::restore(self.nvidia_backup.as_deref(), &log);
        crate::timer::restore(self.timer.as_ref(), &log);
        let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) };
        if let Ok(scm) = scm {
            for s in &self.services {
                if whitelist::is_protected_service(&s.name) {
                    log(&format!("Rollback: skip protected service {}", s.name));
                    continue;
                }
                unsafe {
                    let name = wide(&s.name);
                    if let Ok(svc) = OpenServiceW(scm, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS) {
                        let res = ChangeServiceConfigW(
                            svc,
                            windows::Win32::System::Services::ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                            windows::Win32::System::Services::SERVICE_START_TYPE(s.original_start_type),
                            windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
                            PCWSTR::null(),
                            PCWSTR::null(),
                            None,
                            PCWSTR::null(),
                            PCWSTR::null(),
                            PCWSTR::null(),
                            PCWSTR::null(),
                        );
                        if res.is_err() {
                            log(&format!("WARN restore start type for {}: {:?}", s.name, res.err()));
                        }
                        if s.was_running && !service_running(svc) {
                            if StartServiceW(svc, None).is_ok() {
                                log(&format!("Service started back: {}", s.name));
                            } else {
                                log(&format!("WARN start service {}: {:?}", s.name, get_last_error_safe()));
                            }
                        }
                        let _ = CloseServiceHandle(svc);
                    }
                }
            }
            let _ = unsafe { CloseServiceHandle(scm) };
        }

        for p in &self.priorities {
            if whitelist::is_protected_process(&p.name) {
                log(&format!("Rollback: skip protected process {} ({})", p.name, p.pid));
                continue;
            }
            unsafe {
                let h = OpenProcess(
                    PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    p.pid,
                );
                if let Ok(h) = h {
                    if p.background_mode {
                        let _ = SetPriorityClass(
                            h,
                            PROCESS_CREATION_FLAGS(PROCESS_MODE_BACKGROUND_END),
                        );
                    }
                    if let Some(ps) = p.power_state {
                        restore_power_state(h, ps.control_mask, ps.state_mask);
                    } else {
                        // GetProcessInformation может быть недоступен, но сброс StateMask=0
                        // гарантированно снимает EcoQoS с процесса при выключении.
                        restore_power_state(h, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, 0);
                    }
                    if let Some(mem) = p.memory_priority {
                        let info = MemoryPriorityInformation { memory_priority: mem };
                        let _ = SetProcessInformation(
                            h,
                            PROCESS_MEMORY_PRIORITY,
                            &info as *const _ as *const c_void,
                            std::mem::size_of::<MemoryPriorityInformation>() as u32,
                        );
                    }
                    if let Some(io) = p.io_priority {
                        set_io_priority(h, io);
                    }
                    let _ = SetPriorityClass(h, PROCESS_CREATION_FLAGS(p.original_class));
                    let _ = CloseHandle(h);
                }
            }
        }
        log(&format!(
            "Rollback done: {} priorities, {} services",
            self.priorities.len(),
            self.services.len()
        ));
        Self::clear();
    }
}

fn get_last_error_safe() -> u32 {
    unsafe { windows::Win32::Foundation::GetLastError().0 }
}

fn service_running(svc: SC_HANDLE) -> bool {
    unsafe {
        let mut needed = 0u32;
        let _ = QueryServiceStatusEx(svc, SC_STATUS_PROCESS_INFO, None, &mut needed);
        if needed == 0 {
            return false;
        }
        let mut buf = vec![0u8; needed as usize];
        if QueryServiceStatusEx(svc, SC_STATUS_PROCESS_INFO, Some(&mut buf), &mut needed).is_err() {
            return false;
        }
        if buf.len() < std::mem::size_of::<SERVICE_STATUS_PROCESS>() {
            return false;
        }
        let st = &*(buf.as_ptr() as *const SERVICE_STATUS_PROCESS);
        st.dwCurrentState == SERVICE_RUNNING
    }
}

fn read_power_state(h: windows::Win32::Foundation::HANDLE) -> Option<PowerStateEntry> {
    unsafe {
        let mut st = ProcessPowerThrottlingState::default();
        if GetProcessInformation(
            h,
            PROCESS_POWER_THROTTLING,
            &mut st as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
        )
        .is_err()
            || st.version != PROCESS_POWER_THROTTLING_CURRENT_VERSION
        {
            return None;
        }
        Some(PowerStateEntry {
            control_mask: st.control_mask,
            state_mask: st.state_mask,
        })
    }
}

fn restore_power_state(h: windows::Win32::Foundation::HANDLE, control_mask: u32, state_mask: u32) {
    let st = ProcessPowerThrottlingState {
        version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        control_mask,
        state_mask,
    };
    unsafe {
        let _ = SetProcessInformation(
            h,
            PROCESS_POWER_THROTTLING,
            &st as *const _ as *const c_void,
            std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
        );
    }
}

fn set_eco_qos(h: windows::Win32::Foundation::HANDLE, enable: bool) -> bool {
    let state_mask = if enable {
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED
    } else {
        0
    };
    let st = ProcessPowerThrottlingState {
        version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        state_mask,
    };
    unsafe {
        SetProcessInformation(
            h,
            PROCESS_POWER_THROTTLING,
            &st as *const _ as *const c_void,
            std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
        )
        .is_ok()
    }
}

fn get_memory_priority(h: windows::Win32::Foundation::HANDLE) -> Option<u32> {
    unsafe {
        let mut info = MemoryPriorityInformation::default();
        if GetProcessInformation(
            h,
            PROCESS_MEMORY_PRIORITY,
            &mut info as *mut _ as *mut c_void,
            std::mem::size_of::<MemoryPriorityInformation>() as u32,
        )
        .is_err()
        {
            return None;
        }
        Some(info.memory_priority)
    }
}

fn set_memory_priority(h: windows::Win32::Foundation::HANDLE, value: u32) -> bool {
    let info = MemoryPriorityInformation {
        memory_priority: value,
    };
    unsafe {
        SetProcessInformation(
            h,
            PROCESS_MEMORY_PRIORITY,
            &info as *const _ as *const c_void,
            std::mem::size_of::<MemoryPriorityInformation>() as u32,
        )
        .is_ok()
    }
}

fn get_io_priority(h: windows::Win32::Foundation::HANDLE) -> Option<u32> {
    let f = nt_query_process_info()?;
    let mut val = 0u32;
    let mut ret = 0u32;
    let status = unsafe {
        f(
            h.0,
            PROCESS_IO_PRIORITY,
            &mut val as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
            &mut ret,
        )
    };
    if status >= 0 && ret == std::mem::size_of::<u32>() as u32 {
        Some(val)
    } else {
        None
    }
}

fn set_io_priority(h: windows::Win32::Foundation::HANDLE, value: u32) -> bool {
    let Some(f) = nt_set_process_info() else {
        return false;
    };
    let mut val = value;
    let status = unsafe {
        f(
            h.0,
            PROCESS_IO_PRIORITY,
            &mut val as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    status >= 0
}

fn record_entry(
    pid: u32,
    name: &str,
    original_class: u32,
    background_mode: bool,
    power_state: Option<PowerStateEntry>,
    memory_priority: Option<u32>,
    io_priority: Option<u32>,
    is_game: bool,
    snap: &mut Snapshot,
) {
    if snap.priorities.iter().any(|p| p.pid == pid) {
        return;
    }
    snap.priorities.push(PriorityEntry {
        pid,
        name: name.to_string(),
        original_class,
        background_mode,
        power_state,
        memory_priority,
        io_priority,
        is_game,
    });
}

/// Агрессивная изоляция фонового процесса: IDLE (CPU) + EcoQoS +
/// Very Low memory priority + Very Low I/O priority.
/// PROCESS_MODE_BACKGROUND_BEGIN в Windows 11 разрешён только для самого себя
/// (Err 87 для чужих процессов), поэтому применяем его полный эквивалент
/// через SetProcessInformation и NtSetInformationProcess(ProcessIoPriority).
/// WhiteList проверяется до любых вызовов WinAPI.
pub fn apply_background_isolation(
    pid: u32,
    name: &str,
    snap: &mut Snapshot,
    log: &dyn Fn(&str),
) {
    if whitelist::is_protected_process(name) {
        return;
    }
    unsafe {
        let Ok(h) = OpenProcess(
            PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        ) else {
            return;
        };
        let orig = GetPriorityClass(h);
        let orig_power = read_power_state(h);
        let orig_mem = get_memory_priority(h);
        let orig_io = get_io_priority(h);
        if orig != 0 {
            let idle = SetPriorityClass(h, PROCESS_CREATION_FLAGS(IDLE_PRIORITY_CLASS)).is_ok();
            let eco = set_eco_qos(h, true);
            let mem_low = set_memory_priority(h, MEMORY_PRIORITY_VERY_LOW);
            let io_low = set_io_priority(h, IO_PRIORITY_VERY_LOW);
            if idle || eco || mem_low || io_low {
                record_entry(
                    pid, name, orig, false, orig_power, orig_mem, orig_io, false, snap,
                );
                log(&format!(
                    "Isolate {} ({}): IDLE={}, EcoQoS={}, MemLow={}, IoLow={}",
                    name, pid, idle, eco, mem_low, io_low
                ));
            }
        }
        let _ = CloseHandle(h);
    }
}

/// Активная игра: HIGH_PRIORITY_CLASS (fallback ABOVE_NORMAL при ограничении Job),
/// EcoQoS выключен (StateMask=0), приоритеты памяти и I/O подняты до Normal.
pub fn set_game_boost(pid: u32, name: &str, snap: &mut Snapshot, log: &dyn Fn(&str)) {
    if whitelist::is_protected_process(name) {
        return;
    }
    unsafe {
        let Ok(h) = OpenProcess(
            PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        ) else {
            return;
        };
        let orig = GetPriorityClass(h);
        let orig_power = read_power_state(h);
        let orig_mem = get_memory_priority(h);
        let orig_io = get_io_priority(h);
        if orig != 0 {
            let mut high = SetPriorityClass(h, PROCESS_CREATION_FLAGS(HIGH_PRIORITY_CLASS)).is_ok();
            let fallback = if high {
                ""
            } else {
                high = SetPriorityClass(
                    h,
                    PROCESS_CREATION_FLAGS(ABOVE_NORMAL_PRIORITY_CLASS),
                )
                .is_ok();
                " (fallback ABOVE_NORMAL)"
            };
            let no_eco = set_eco_qos(h, false);
            let mem_norm = set_memory_priority(h, MEMORY_PRIORITY_NORMAL);
            let io_norm = set_io_priority(h, IO_PRIORITY_NORMAL);
            if high || no_eco || mem_norm || io_norm {
                record_entry(
                    pid, name, orig, false, orig_power, orig_mem, orig_io, true, snap,
                );
                log(&format!(
                    "Game boost {} ({}): HIGH={}{}, EcoQoS off={}, MemNormal={}, IoNormal={}",
                    name, pid, high, fallback, no_eco, mem_norm, io_norm
                ));
            }
        }
        let _ = CloseHandle(h);
    }
}

/// Скриншотные инструменты держат повышенный приоритет и НЕ получают EcoQoS/ужимание,
/// чтобы Win+Shift+S мгновенно открывался поверх игры. Исходный приоритет возвращается при OFF.
pub fn ensure_screenshot_priority(
    pid: u32,
    name: &str,
    snap: &mut Snapshot,
    log: &dyn Fn(&str),
) {
    if !matches!(
        name,
        "snippingtool.exe" | "screenclippinghost.exe" | "snapix.exe"
    ) {
        return;
    }
    unsafe {
        let Ok(h) = OpenProcess(
            PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        ) else {
            return;
        };
        let orig = GetPriorityClass(h);
        if orig != 0 && orig != ABOVE_NORMAL_PRIORITY_CLASS {
            if SetPriorityClass(h, PROCESS_CREATION_FLAGS(ABOVE_NORMAL_PRIORITY_CLASS)).is_ok() {
                record_entry(pid, name, orig, false, None, None, None, false, snap);
                log(&format!(
                    "Screenshot priority {} ({}): {} -> ABOVE_NORMAL (EcoQoS/trim forbidden)",
                    name, pid, orig
                ));
            }
        }
        let _ = CloseHandle(h);
    }
}

pub fn reg_open(path: &str) -> Option<HKEY> {
    let w = wide(path);
    let mut h = HKEY::default();
    unsafe {
        let err = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(w.as_ptr()),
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

fn reg_read_u32(h: HKEY, name: &str) -> Option<u32> {
    let w = wide(name);
    let mut val = 0u32;
    let mut size = 4u32;
    unsafe {
        let err = RegQueryValueExW(
            h,
            PCWSTR(w.as_ptr()),
            None,
            None,
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        );
        if err.0 == 0 && size == 4 {
            Some(val)
        } else {
            None
        }
    }
}

pub fn reg_read_sz_path(path: &str, name: &str) -> Option<String> {
    let h = reg_open(path)?;
    let val = reg_read_sz(h, name);
    let _ = unsafe { RegCloseKey(h) };
    val
}

fn reg_read_sz(h: HKEY, name: &str) -> Option<String> {
    let w = wide(name);
    let mut size = 0u32;
    unsafe {
        let err = RegQueryValueExW(h, PCWSTR(w.as_ptr()), None, None, None, Some(&mut size));
        if err.0 != 0 || size == 0 || size > 512 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let err = RegQueryValueExW(
            h,
            PCWSTR(w.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        if err.0 != 0 {
            return None;
        }
        let units: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

fn reg_write_u32(h: HKEY, name: &str, val: u32) -> u32 {
    let w = wide(name);
    let bytes = val.to_le_bytes();
    unsafe { RegSetValueExW(h, PCWSTR(w.as_ptr()), None, REG_DWORD, Some(&bytes)).0 }
}

fn reg_write_sz(h: HKEY, name: &str, val: &str) -> u32 {
    let w = wide(name);
    let mut data = Vec::new();
    for u in val.encode_utf16().chain(std::iter::once(0)) {
        data.extend_from_slice(&u.to_le_bytes());
    }
    unsafe { RegSetValueExW(h, PCWSTR(w.as_ptr()), None, REG_SZ, Some(&data)).0 }
}

const MMCSS_ROOT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const MMCSS_GAMES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";

/// MMCSS Tasks\Games: GPU Priority=8, Priority=6, Scheduling Category=High,
/// NetworkThrottlingIndex=0xFFFFFFFF. Только обратимые значения, TCP-ключи не трогаем.
pub fn apply_mmcss(snap: &mut Snapshot, log: &dyn Fn(&str)) {
    if snap.mmcss.is_some() {
        return;
    }
    let (Some(root), Some(games)) = (reg_open(MMCSS_ROOT), reg_open(MMCSS_GAMES)) else {
        log("WARN: MMCSS registry keys unavailable (skipped)");
        return;
    };
    let old_gpu = reg_read_u32(games, "GPU Priority").unwrap_or(8);
    let old_prio = reg_read_u32(games, "Priority").unwrap_or(6);
    let old_cat = reg_read_sz(games, "Scheduling Category").unwrap_or_else(|| "High".to_string());
    let old_net = reg_read_u32(root, "NetworkThrottlingIndex").unwrap_or(0xFFFF_FFFF);

    let e1 = reg_write_u32(games, "GPU Priority", 8);
    let e2 = reg_write_u32(games, "Priority", 6);
    let e3 = reg_write_sz(games, "Scheduling Category", "High");
    let e4 = reg_write_u32(root, "NetworkThrottlingIndex", 0xFFFF_FFFF);
    snap.mmcss = Some(MmcssEntry {
        gpu_priority: old_gpu,
        priority: old_prio,
        scheduling_category: old_cat.clone(),
        network_throttling: old_net,
    });
    log(&format!(
        "MMCSS Games: GPU=8 Priority=6 Category=High NetThrottle=0xFFFFFFFF (err={}/{}/{}/{}, orig={}/{}/{}/0x{:08X})",
        e1, e2, e3, e4, old_gpu, old_prio, old_cat, old_net
    ));
    crate::audit::record(&format!(
        "Реестр HKLM\\...\\Multimedia\\SystemProfile\\Tasks\\Games: GPU Priority=8, Priority=6, Scheduling Category=High; NetworkThrottlingIndex=0xFFFFFFFF (orig {}/{}/{}/0x{:08X})",
        old_gpu, old_prio, old_cat, old_net
    ));
    let _ = unsafe { RegCloseKey(games) };
    let _ = unsafe { RegCloseKey(root) };
}

/// Проверка MMCSS при автостарте: только чтение реестра, без каких-либо записей.
pub fn verify_mmcss_readonly(log: &dyn Fn(&str)) {
    let (Some(root), Some(games)) = (reg_open(MMCSS_ROOT), reg_open(MMCSS_GAMES)) else {
        log("WARN: MMCSS registry keys unavailable for read-only check");
        return;
    };
    let gpu = reg_read_u32(games, "GPU Priority");
    let prio = reg_read_u32(games, "Priority");
    let cat = reg_read_sz(games, "Scheduling Category");
    let net = reg_read_u32(root, "NetworkThrottlingIndex");
    let configured = gpu == Some(8)
        && prio == Some(6)
        && cat.as_deref() == Some("High")
        && net == Some(0xFFFF_FFFF);
    log(&format!(
        "MMCSS check (read-only, registry untouched): GPU={:?} Priority={:?} Category={:?} NetThrottle={:?} configured={}",
        gpu, prio, cat, net, configured
    ));
    let _ = unsafe { RegCloseKey(games) };
    let _ = unsafe { RegCloseKey(root) };
}

fn restore_mmcss(entry: &MmcssEntry, log: &dyn Fn(&str)) {
    let (Some(root), Some(games)) = (reg_open(MMCSS_ROOT), reg_open(MMCSS_GAMES)) else {
        log("WARN: MMCSS keys unavailable for rollback");
        return;
    };
    let e1 = reg_write_u32(games, "GPU Priority", entry.gpu_priority);
    let e2 = reg_write_u32(games, "Priority", entry.priority);
    let e3 = reg_write_sz(games, "Scheduling Category", &entry.scheduling_category);
    let e4 = reg_write_u32(root, "NetworkThrottlingIndex", entry.network_throttling);
    log(&format!(
        "MMCSS restored: {}/{}/{} NetThrottle=0x{:08X} (err={}/{}/{}/{})",
        entry.gpu_priority,
        entry.priority,
        entry.scheduling_category,
        entry.network_throttling,
        e1,
        e2,
        e3,
        e4
    ));
    let _ = unsafe { RegCloseKey(games) };
    let _ = unsafe { RegCloseKey(root) };
}

const SPI_GETMOUSE: u32 = 0x0003;
const SPI_SETMOUSE: u32 = 0x0004;

fn sp_mouse(values: &mut [i32; 3], set: bool) -> bool {
    unsafe {
        let action = if set { SPI_SETMOUSE } else { SPI_GETMOUSE };
        windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_ACTION(action),
            0,
            Some(values.as_mut_ptr() as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    }
}

/// «Честная мышь 1:1»: MouseSpeed=0, Threshold1=0, Threshold2=0 (сессия, без записи в реестр).
pub fn apply_raw_mouse(snap: &mut Snapshot, log: &dyn Fn(&str)) {
    if snap.mouse.is_some() {
        return;
    }
    let mut orig = [0i32; 3];
    if !sp_mouse(&mut orig, false) {
        log("WARN: SPI_GETMOUSE failed — raw mouse skipped");
        return;
    }
    let mut zero = [0i32; 3];
    let ok = sp_mouse(&mut zero, true);
    snap.mouse = Some(MouseEntry {
        speed: orig[0],
        threshold1: orig[1],
        threshold2: orig[2],
    });
    log(&format!(
        "Raw mouse 1:1: ok={}, orig={}/{}/{}",
        ok, orig[0], orig[1], orig[2]
    ));
    crate::audit::record(&format!(
        "WinAPI SystemParametersInfoW(SPI_SETMOUSE): 0/0/0, orig {}/{}/{} (сессия)",
        orig[0], orig[1], orig[2]
    ));
}

fn restore_mouse(e: &MouseEntry, log: &dyn Fn(&str)) {
    let mut v = [e.speed, e.threshold1, e.threshold2];
    let ok = sp_mouse(&mut v, true);
    log(&format!(
        "Mouse restored: {}/{}/{} ok={}",
        e.speed, e.threshold1, e.threshold2, ok
    ));
}

pub fn apply_service_profile(snap: &mut Snapshot, log: &dyn Fn(&str)) {
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) };
    let scm = match scm {
        Ok(s) => s,
        Err(_) => {
            log("WARN: SCM access denied (services untouched; run as admin for service profile)");
            return;
        }
    };
    for name in SAFE_SERVICES {
        if whitelist::is_protected_service(name) {
            continue;
        }
        let wide_name = wide(name);
        unsafe {
            let Ok(svc) = OpenServiceW(scm, PCWSTR(wide_name.as_ptr()), SERVICE_ALL_ACCESS) else {
                log(&format!("Service not available: {}", name));
                continue;
            };
            let mut needed = 0u32;
            let _ = QueryServiceConfigW(svc, None, 0, &mut needed);
            if needed == 0 {
                let _ = CloseServiceHandle(svc);
                continue;
            }
            let size = (needed as usize + 7) & !7;
            let mut buf = vec![0u8; size];
            if QueryServiceConfigW(
                svc,
                Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
                size as u32,
                &mut needed,
            )
            .is_err()
            {
                let _ = CloseServiceHandle(svc);
                continue;
            }
            let cfg = &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
            let orig_start = cfg.dwStartType.0;
            let was_running = service_running(svc);
            if was_running {
                let _ = ControlService(svc, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default());
                log(&format!("Service stopped: {}", name));
            }
            // Отключаем автозапуск на время игры; исходный тип старта вернётся при OFF.
            let _ = ChangeServiceConfigW(
                svc,
                windows::Win32::System::Services::ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                SERVICE_DEMAND_START,
                windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
                PCWSTR::null(),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            );
            if !snap.services.iter().any(|s| s.name == *name) {
                snap.services.push(ServiceEntry {
                    name: (*name).to_string(),
                    original_start_type: orig_start,
                    was_running,
                });
            }
            let _ = CloseServiceHandle(svc);
        }
    }
    let _ = unsafe { CloseServiceHandle(scm) };
}
