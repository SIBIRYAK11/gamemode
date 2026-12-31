// Временное отключение системных «Залипания / Фильтра / Переключения клавиш»
// через SystemParametersInfoW (без записи в реестр), с полным возвратом при OFF.

use std::ffi::c_void;

use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::state::{AccessibilityEntry, Snapshot};

const SPI_GETFILTERKEYS: u32 = 0x0032;
const SPI_SETFILTERKEYS: u32 = 0x0033;
const SPI_GETTOGGLEKEYS: u32 = 0x0034;
const SPI_SETTOGGLEKEYS: u32 = 0x0035;
const SPI_GETSTICKYKEYS: u32 = 0x003A;
const SPI_SETSTICKYKEYS: u32 = 0x003B;
const FLAGS_SESSION_ONLY: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS =
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);

#[repr(C)]
#[derive(Default)]
struct StickyKeys {
    cb_size: u32,
    dw_flags: u32,
}

#[repr(C)]
#[derive(Default)]
struct ToggleKeys {
    cb_size: u32,
    dw_flags: u32,
}

#[repr(C)]
#[derive(Default)]
struct FilterKeys {
    cb_size: u32,
    dw_flags: u32,
    i_wait_msec: u32,
    i_delay_msec: u32,
    i_repeat_msec: u32,
    i_bounce_msec: u32,
}

fn get_flags(action: u32, size: u32, out: *mut c_void) -> Option<u32> {
    unsafe {
        let ok = SystemParametersInfoW(
            SYSTEM_PARAMETERS_INFO_ACTION(action),
            size,
            Some(out),
            FLAGS_SESSION_ONLY,
        );
        if ok.is_ok() {
            Some(*(out as *const u32).add(1))
        } else {
            None
        }
    }
}

fn set_flags(action: u32, size: u32, buf: *mut c_void, flags: u32) -> bool {
    unsafe {
        *(buf as *mut u32).add(1) = flags;
        SystemParametersInfoW(
            SYSTEM_PARAMETERS_INFO_ACTION(action),
            size,
            Some(buf),
            FLAGS_SESSION_ONLY,
        )
        .is_ok()
    }
}

pub fn apply(snap: &mut Snapshot, log: &dyn Fn(&str)) {
    if snap.accessibility.is_some() {
        return;
    }
    {
        let mut sticky = StickyKeys {
            cb_size: std::mem::size_of::<StickyKeys>() as u32,
            dw_flags: 0,
        };
        let mut toggle = ToggleKeys {
            cb_size: std::mem::size_of::<ToggleKeys>() as u32,
            dw_flags: 0,
        };
        let mut filter = FilterKeys {
            cb_size: std::mem::size_of::<FilterKeys>() as u32,
            ..Default::default()
        };
        let orig_sticky = get_flags(
            SPI_GETSTICKYKEYS,
            sticky.cb_size,
            &mut sticky as *mut _ as *mut c_void,
        );
        let orig_toggle = get_flags(
            SPI_GETTOGGLEKEYS,
            toggle.cb_size,
            &mut toggle as *mut _ as *mut c_void,
        );
        let orig_filter = get_flags(
            SPI_GETFILTERKEYS,
            filter.cb_size,
            &mut filter as *mut _ as *mut c_void,
        );
        if let (Some(s), Some(t), Some(f)) = (orig_sticky, orig_toggle, orig_filter) {
            let ok_s = set_flags(
                SPI_SETSTICKYKEYS,
                sticky.cb_size,
                &mut sticky as *mut _ as *mut c_void,
                0,
            );
            let ok_t = set_flags(
                SPI_SETTOGGLEKEYS,
                toggle.cb_size,
                &mut toggle as *mut _ as *mut c_void,
                0,
            );
            let ok_f = set_flags(
                SPI_SETFILTERKEYS,
                filter.cb_size,
                &mut filter as *mut _ as *mut c_void,
                0,
            );
            snap.accessibility = Some(AccessibilityEntry {
                sticky: s,
                filter: f,
                toggle: t,
            });
            log(&format!(
                "Accessibility off: StickyKeys={}, ToggleKeys={}, FilterKeys={} (orig={}/{}/{})",
                ok_s, ok_t, ok_f, s, t, f
            ));
        } else {
            log("WARN: failed to read original accessibility flags — skipped");
        }
    }
}

pub fn restore(entry: Option<&AccessibilityEntry>, log: &dyn Fn(&str)) {
    let Some(e) = entry else {
        return;
    };
    {
        let mut sticky = StickyKeys {
            cb_size: std::mem::size_of::<StickyKeys>() as u32,
            dw_flags: e.sticky,
        };
        let mut toggle = ToggleKeys {
            cb_size: std::mem::size_of::<ToggleKeys>() as u32,
            dw_flags: e.toggle,
        };
        let mut filter = FilterKeys {
            cb_size: std::mem::size_of::<FilterKeys>() as u32,
            dw_flags: e.filter,
            ..Default::default()
        };
        let s = set_flags(
            SPI_SETSTICKYKEYS,
            sticky.cb_size,
            &mut sticky as *mut _ as *mut c_void,
            e.sticky,
        );
        let t = set_flags(
            SPI_SETTOGGLEKEYS,
            toggle.cb_size,
            &mut toggle as *mut _ as *mut c_void,
            e.toggle,
        );
        let f = set_flags(
            SPI_SETFILTERKEYS,
            filter.cb_size,
            &mut filter as *mut _ as *mut c_void,
            e.filter,
        );
        log(&format!(
            "Accessibility restored: StickyKeys={}, ToggleKeys={}, FilterKeys={}",
            s, t, f
        ));
    }
}
