// Точный системный таймер (NtQueryTimerResolution / NtSetTimerResolution из ntdll.dll)
// для ровного фреймтайма и плавного ввода мышью. Всегда обратимо.

use std::sync::OnceLock;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::state::{Snapshot, TimerEntry};

type NtQueryFn = unsafe extern "system" fn(*mut u32, *mut u32, *mut u32) -> i32;
type NtSetFn = unsafe extern "system" fn(u32, u8, *mut u32) -> i32;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn ntdll() -> Option<windows::Win32::Foundation::HMODULE> {
    let dll = wide("ntdll.dll");
    unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())).ok() }
}

fn query_fn() -> Option<NtQueryFn> {
    static CACHE: OnceLock<Option<NtQueryFn>> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let m = ntdll()?;
        let f = GetProcAddress(m, PCSTR(b"NtQueryTimerResolution\0".as_ptr()))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQueryFn>(f))
    })
}

fn set_fn() -> Option<NtSetFn> {
    static CACHE: OnceLock<Option<NtSetFn>> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let m = ntdll()?;
        let f = GetProcAddress(m, PCSTR(b"NtSetTimerResolution\0".as_ptr()))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, NtSetFn>(f))
    })
}

pub fn apply(snap: &mut Snapshot, log: &dyn Fn(&str)) {
    let (Some(q), Some(s)) = (query_fn(), set_fn()) else {
        log("WARN: NtQuery/SetTimerResolution unavailable in ntdll.dll");
        return;
    };
    let (mut min, mut max, mut cur) = (0u32, 0u32, 0u32);
    unsafe {
        let st = q(&mut min, &mut max, &mut cur);
        log(&format!(
            "Timer resolution before: min={} max={} current={} (NTSTATUS=0x{:08X})",
            min, max, cur, st
        ));
        if st < 0 {
            return;
        }
        // NtQueryTimerResolution: max — наиболее тонкое разрешение (наименьшие единицы 100 нс).
        // 5000 = 0.5 мс, 10000 = 1.0 мс.
        let desired = if max <= 5000 {
            5000
        } else if max <= 10000 {
            10000
        } else {
            max
        };
        let mut after = 0u32;
        let set_st = s(desired, 1, &mut after);
        log(&format!(
            "NtSetTimerResolution(desired={}, set=TRUE): NTSTATUS=0x{:08X}, current={}",
            desired, set_st, after
        ));
        if set_st >= 0 {
            // Не перезаписываем уже сохранённую запись при повторном ON в той же сессии.
            if snap.timer.is_none() {
                snap.timer = Some(TimerEntry {
                    min,
                    max,
                    current: cur,
                    applied: true,
                });
            }
        }
    }
}

pub fn restore(entry: Option<&TimerEntry>, log: &dyn Fn(&str)) {
    let Some(e) = entry else {
        return;
    };
    if !e.applied {
        return;
    }
    let Some(s) = set_fn() else {
        log("WARN: NtSetTimerResolution unavailable for rollback");
        return;
    };
    unsafe {
        // set=FALSE снимает запрос повышенного разрешения и возвращает исходное.
        let mut cur = 0u32;
        let st = s(0, 0, &mut cur);
        log(&format!(
            "Timer resolution restored (original current={}, NTSTATUS=0x{:08X}, now={})",
            e.current, st, cur
        ));
    }
}
