// Модуль очистки памяти по принципу Mem Reduct, без сторонних утилит.
// Windows API подключён через официальный крейт `windows`;
// NtSetSystemInformation вызывается динамически из ntdll.dll через GetProcAddress.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_DEBUG_NAME,
    SE_INCREASE_QUOTA_NAME, SE_PRIVILEGE_ENABLED, SE_PROF_SINGLE_PROCESS_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::whitelist;

const SYSTEM_FILE_CACHE_INFORMATION: u32 = 21;
const SYSTEM_FILE_CACHE_INFORMATION_EX: u32 = 81;
const SYSTEM_MEMORY_LIST_INFORMATION: u32 = 80;
const MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST: u32 = 5;
const ERROR_NOT_ALL_ASSIGNED: u32 = 1300;

type NtSetSystemInformationFn = unsafe extern "system" fn(u32, *mut c_void, u32) -> i32;

#[repr(C)]
struct SystemFileCacheInformationEx {
    current_size: usize,
    peak_size: usize,
    page_fault_count: u32,
    _pad: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
    current_size_including_transition_in_pages: usize,
    peak_size_including_transition_in_pages: usize,
    transition_re_purpose_count: u32,
    flags: u32,
}

#[repr(C)]
struct SystemFileCacheInformation {
    current_size: usize,
    peak_size: usize,
    page_fault_count: u32,
    _pad: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
}

#[derive(Debug)]
pub struct MemoryInfo {
    pub load_percent: u32,
    pub total_gb: f64,
    pub avail_gb: f64,
}

#[allow(dead_code)]
#[derive(Debug, Default)]
pub struct CleanupReport {
    pub freed_mb: i64,
    pub trimmed: usize,
    pub purged: usize,
    pub errors: usize,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn nt_set_system_info() -> Option<NtSetSystemInformationFn> {
    static FN_CACHE: OnceLock<Option<NtSetSystemInformationFn>> = OnceLock::new();
    *FN_CACHE.get_or_init(|| unsafe {
        let dll = wide("ntdll.dll");
        let module = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
        let addr = GetProcAddress(module, PCSTR(b"NtSetSystemInformation\0".as_ptr()))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            NtSetSystemInformationFn,
        >(addr))
    })
}

fn nt_success(status: i32) -> bool {
    status >= 0
}

fn enable_privilege(name: PCWSTR) -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return false;
        }
        let mut luid = LUID::default();
        let found = LookupPrivilegeValueW(PCWSTR::null(), name, &mut luid).is_ok();
        let mut enabled = false;
        if found {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let ok = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
            enabled = ok.is_ok() && GetLastError().0 != ERROR_NOT_ALL_ASSIGNED;
        }
        let _ = CloseHandle(token);
        enabled
    }
}

/// Привилегии запрашиваются мягко: без unwrap(), при запуске без прав админа
/// просто логируем и продолжаем с тем, что доступно.
/// Вызывается и на старте, и перед каждой очисткой памяти.
pub fn prepare_privileges(log: &dyn Fn(&str)) -> (bool, bool, bool) {
    let prof = enable_privilege(SE_PROF_SINGLE_PROCESS_NAME);
    let debug = enable_privilege(SE_DEBUG_NAME);
    let quota = enable_privilege(SE_INCREASE_QUOTA_NAME);
    log(&format!(
        "Privileges: SeProfileSingleProcessPrivilege={}, SeDebugPrivilege={}, SeIncreaseQuotaPrivilege={}",
        prof, debug, quota
    ));
    if !prof || !debug || !quota {
        log("WARN: not all privileges granted (run as admin for full memory cleanup)");
    }
    (prof, debug, quota)
}

pub fn memory_status() -> Option<MemoryInfo> {
    unsafe {
        let mut st = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut st).is_err() {
            return None;
        }
        let gb = 1024.0 * 1024.0 * 1024.0;
        Some(MemoryInfo {
            load_percent: st.dwMemoryLoad,
            total_gb: st.ullTotalPhys as f64 / gb,
            avail_gb: st.ullAvailPhys as f64 / gb,
        })
    }
}

/// Умный триггер: >85% занято (из 16 ГБ это <~2,4 ГБ свободно).
/// Вызывается только когда GameMode включён и прошло >=60 с с прошлой очистки.
pub fn should_auto_clean() -> bool {
    match memory_status() {
        Some(m) => m.load_percent >= 85 || (m.total_gb >= 15.0 && m.avail_gb < 2.4),
        None => false,
    }
}

/// Очистка рабочих наборов: только тяжёлые фоновые процессы вне WhiteList.
/// Игры и защищённые процессы сюда не попадают никогда.
pub fn clean_heavy_working_sets(
    procs: &[(u32, String)],
    log: &dyn Fn(&str),
) -> (usize, usize) {
    let mut count = 0usize;
    let mut errors = 0usize;
    for (pid, name) in procs {
        if !whitelist::is_heavy_background(name) || whitelist::is_protected_process(name) {
            continue;
        }
        unsafe {
            let h = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                *pid,
            );
            if let Ok(h) = h {
                if K32EmptyWorkingSet(h).as_bool() {
                    count += 1;
                } else {
                    errors += 1;
                    log(&format!(
                        "WARN K32EmptyWorkingSet {} ({}): Win32 err={}",
                        name,
                        pid,
                        GetLastError().0
                    ));
                }
                let _ = CloseHandle(h);
            } else {
                errors += 1;
                log(&format!(
                    "WARN OpenProcess {} ({}): Win32 err={}",
                    name,
                    pid,
                    GetLastError().0
                ));
            }
        }
    }
    log(&format!(
        "Working sets trimmed: {} processes (errors={})",
        count, errors
    ));
    (count, errors)
}

/// Сброс системного файлового кэша и низкоприоритетного standby-списка.
/// MemoryFlushModifiedList (3) НЕ вызывается намеренно — чтобы не было фризов диска.
pub fn purge_system_caches(log: &dyn Fn(&str)) -> (usize, usize) {
    let Some(nt) = nt_set_system_info() else {
        log("WARN: NtSetSystemInformation not found in ntdll.dll");
        return (0, 1);
    };
    let mut ok = 0usize;
    let mut errors = 0usize;

    unsafe {
        // SystemFileCacheInformationEx (81) — как в Mem Reduct: сброс системного файлового кэша.
        let mut sfci_ex = SystemFileCacheInformationEx {
            current_size: 0,
            peak_size: 0,
            page_fault_count: 0,
            _pad: 0,
            minimum_working_set: usize::MAX,
            maximum_working_set: usize::MAX,
            current_size_including_transition_in_pages: 0,
            peak_size_including_transition_in_pages: 0,
            transition_re_purpose_count: 0,
            flags: 0,
        };
        let st = nt(
            SYSTEM_FILE_CACHE_INFORMATION_EX,
            &mut sfci_ex as *mut _ as *mut c_void,
            std::mem::size_of::<SystemFileCacheInformationEx>() as u32,
        );
        if nt_success(st) {
            ok += 1;
            log(&format!(
                "System file cache purged: SystemFileCacheInformationEx(81), NTSTATUS=0x{:08X}",
                st
            ));
        } else {
            log(&format!(
                "SystemFileCacheInformationEx(81) NTSTATUS=0x{:08X}, trying fallback (21)",
                st
            ));
            // Fallback для старых Enum-вариантов ядра: SystemFileCacheInformation (21).
            let mut sfci = SystemFileCacheInformation {
                current_size: 0,
                peak_size: 0,
                page_fault_count: 0,
                _pad: 0,
                minimum_working_set: usize::MAX,
                maximum_working_set: usize::MAX,
            };
            let st2 = nt(
                SYSTEM_FILE_CACHE_INFORMATION,
                &mut sfci as *mut _ as *mut c_void,
                std::mem::size_of::<SystemFileCacheInformation>() as u32,
            );
            if nt_success(st2) {
                ok += 1;
                log(&format!(
                    "System file cache purged: SystemFileCacheInformation(21), NTSTATUS=0x{:08X}",
                    st2
                ));
            } else {
                errors += 1;
                log(&format!(
                    "WARN: SystemFileCacheInformation(21) NTSTATUS=0x{:08X}",
                    st2
                ));
            }
        }

        // MemoryPurgeLowPriorityStandbyList (5) — только низкоприоритетный standby.
        let mut cmd: u32 = MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST;
        let st = nt(
            SYSTEM_MEMORY_LIST_INFORMATION,
            &mut cmd as *mut _ as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if nt_success(st) {
            ok += 1;
            log(&format!(
                "Low-priority standby list purged: SystemMemoryListInformation(80) cmd=5, NTSTATUS=0x{:08X}",
                st
            ));
        } else {
            errors += 1;
            log(&format!(
                "WARN: MemoryPurgeLowPriorityStandbyList(5) NTSTATUS=0x{:08X}",
                st
            ));
        }
    }
    (ok, errors)
}

/// Жёсткое ужимание Working Set каждые 30 с: только тяжёлые фоновые процессы
/// вне WhiteList, у которых окно НЕ в фокусе (игры и фокусное окно не трогаем).
pub fn trim_unfocused_heavy(procs: &[(u32, String)], log: &dyn Fn(&str)) -> usize {
    let foreground_pid = unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid
    };
    let mut count = 0usize;
    for (pid, name) in procs {
        if *pid == foreground_pid
            || !whitelist::is_heavy_background(name)
            || whitelist::is_protected_process(name)
        {
            continue;
        }
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SET_QUOTA, false, *pid) {
                if K32EmptyWorkingSet(h).as_bool() {
                    count += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    log(&format!(
        "Periodic background trim: {} unfocused heavy processes (foreground pid={})",
        count, foreground_pid
    ));
    count
}

pub fn cleanup_all(procs: &[(u32, String)], log: &dyn Fn(&str)) -> CleanupReport {
    log("=== Memory cleanup ===");
    let (prof, debug, quota) = prepare_privileges(log);
    let before = memory_status();
    if let Some(m) = &before {
        log(&format!(
            "Memory before: used={:.0} MB, avail={:.0} MB, load={}% (total={:.1} GB)",
            (m.total_gb - m.avail_gb) * 1024.0,
            m.avail_gb * 1024.0,
            m.load_percent,
            m.total_gb
        ));
    }
    let (trimmed, trim_err) = clean_heavy_working_sets(procs, log);
    let (purged, purge_err) = purge_system_caches(log);
    let after = memory_status();
    let freed_mb = match (&before, &after) {
        (Some(b), Some(a)) => (((b.total_gb - b.avail_gb) - (a.total_gb - a.avail_gb)) * 1024.0) as i64,
        _ => 0,
    };
    if let Some(m) = &after {
        log(&format!(
            "Memory after: used={:.0} MB, avail={:.0} MB, load={}%, freed={:+} MB (trimmed={}, purged={}, errors={}, priv={}/{}/{})",
            (m.total_gb - m.avail_gb) * 1024.0,
            m.avail_gb * 1024.0,
            m.load_percent,
            freed_mb,
            trimmed,
            purged,
            trim_err + purge_err,
            prof,
            debug,
            quota
        ));
    }
    log("=== Memory cleanup done ===");
    CleanupReport {
        freed_mb,
        trimmed,
        purged,
        errors: trim_err + purge_err,
    }
}
