// Иконка в трее, контекстное меню и небольшое окно управления.
// Все события превращаются в команды WM_GAMEMODE_IPC и обрабатываются
// последовательно в главном цикле (без гонок за состоянием).

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW,
    EndPaint, FillRect, FrameRect, InvalidateRect, SelectObject, SetBkMode,
    SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, HBRUSH, HDC, HGDIOBJ, HBITMAP, PAINTSTRUCT,
    SRCCOPY, TRANSPARENT,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NOTIFYICONDATAW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DispatchMessageW,
    GetCursorPos, GetMessageW, LoadImageW, MF_CHECKED,
    MF_STRING, MF_UNCHECKED, ModifyMenuW, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    AdjustWindowRectEx, GetClientRect, PostQuitMessage, SetTimer, ShowWindow, TrackPopupMenuEx,
    TranslateMessage, HICON, HMENU, IMAGE_BITMAP, WNDCLASSW, WM_CLOSE, WM_COMMAND,
    WM_ENDSESSION, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_PAINT, WM_QUERYENDSESSION, WM_RBUTTONUP,
    WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU, IMAGE_ICON, LR_LOADFROMFILE, MF_BYCOMMAND,
    TPM_NONOTIFY, TPM_RETURNCMD,
};

use crate::ipc::{Command, WM_GAMEMODE_IPC};
use crate::{audit, backup, state, sysinfo};

pub const WM_GAMEMODE_UI_STATE: u32 = WM_GAMEMODE_IPC + 2;
pub const WM_GAMEMODE_DONE: u32 = WM_GAMEMODE_IPC + 3;
pub const WM_GAMEMODE_CLEAN_STATUS: u32 = WM_GAMEMODE_IPC + 4;
const WM_TRAYICON: u32 = WM_GAMEMODE_IPC + 1;
const TRAY_UID: u32 = 1337;
const CLASS_NAME: PCWSTR = w!("GameModeTrayWindow");
const WINDOW_TITLE: PCWSTR = w!("GameMode — переключатель");
const ICON_OFF_PATH: &str = r"gamemode_off.ico";
const ICON_ON_PATH: &str = r"gamemode_on.ico";
const BATTERY_STATE: &str = r"State\headset_battery.state";
const BATTERY_CAPACITY_HOURS: f64 = 20.0; // примерный ресурс RS322 ROX

fn battery_used_hours() -> Option<f64> {
    let txt = std::fs::read_to_string(BATTERY_STATE).ok()?;
    let epoch: i64 = txt.trim().parse().ok()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    if now < epoch {
        return None;
    }
    Some((now - epoch) as f64 / 3600.0)
}

fn battery_short() -> String {
    match battery_used_hours() {
        Some(used) => {
            let left = (BATTERY_CAPACITY_HOURS - used).max(0.0);
            format!("RS322: ~{:.0} ч", left)
        }
        None => "RS322: счётчик не сброшен".to_string(),
    }
}

fn battery_menu_label() -> String {
    format!("Наушники заряжены ({})", battery_short())
}

pub fn refresh_battery() {
    let on = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.on).unwrap_or(false),
        Err(_) => false,
    };
    update_ui_state(on);
}

pub fn reset_battery() {
    let _ = std::fs::create_dir_all(r"State");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = std::fs::write(BATTERY_STATE, now.to_string());
    refresh_battery();
}

const CLIENT_W: i32 = 540;
const CLIENT_H: i32 = 620;
const BANNER_PATH: &str = r"assets\anime_banner.bmp";
const TABS: [&str; 6] = [
    "Главная",
    "Система",
    "Сеть",
    "Восстановление",
    "Продвинутые",
    "Прозрачность",
];
// 0 = предупреждение о бэкапе, 1 = список программ, 2 = бэкап создан, 3 = главное меню
const STARTUP_LOCKED_MAX: u8 = 2;

struct UiHandle {
    hwnd_raw: usize,
    icon_on: HICON,
    icon_off: HICON,
    menu: HMENU,
    on: bool,
    clean_status: Option<String>,
    tab: usize,
    net_report: Option<String>,
    audit_export: Option<String>,
    copied_sha: bool,
    startup_screen: u8,
}
// Все вызовы с этими дескрипторами выполняются строго в потоке UI.
unsafe impl Send for UiHandle {}

static UI: OnceLock<Mutex<Option<UiHandle>>> = OnceLock::new();

fn ui_slot() -> &'static Mutex<Option<UiHandle>> {
    UI.get_or_init(|| Mutex::new(None))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const CARD_TITLES: [&str; 5] = [
    "Очистка памяти и EcoQoS",
    "Таймер 0.5 мс",
    "Авто-детект игр",
    "Сетевой пинг-буст (MMCSS)",
    "Заряд RS322 ROX / таймер",
];
const CARD_SUBS: [&str; 5] = [
    "WorkingSet, standby, фоновый режим",
    "NtSetTimerResolution 0.5 мс",
    "Auto ON / OFF через 5 сек",
    "MMCSS Games, без правки TCP",
    "Счётчик времени от батареи",
];

fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

fn clean_button_rect() -> RECT {
    rect(380, 24, 520, 66)
}

fn battery_button_rect() -> RECT {
    rect(330, 568, 520, 600)
}

fn tab_rect(index: usize) -> RECT {
    let x = (index * 90) as i32;
    rect(x, 100, x + 90, 136)
}

fn auto_opt_rect() -> RECT {
    rect(24, 312, 516, 352)
}
fn clean_caches_rect() -> RECT {
    rect(24, 362, 516, 402)
}
fn analyze_net_rect() -> RECT {
    rect(24, 148, 516, 188)
}
fn export_report_rect() -> RECT {
    rect(24, 466, 260, 500)
}
fn copy_sha_rect() -> RECT {
    rect(272, 466, 516, 500)
}
fn full_rollback_rect() -> RECT {
    rect(24, 510, 516, 544)
}

// Восстановление и Софт
fn btn_backup_now() -> RECT { rect(24, 148, 516, 184) }
fn btn_rstrui() -> RECT { rect(24, 194, 516, 230) }
fn btn_prog(i: usize) -> RECT {
    let col = (i % 2) as i32;
    let row = (i / 2) as i32;
    rect(24 + col * 248, 352 + row * 38, 260 + col * 248, 382 + row * 38)
}

// Стартовый экран защиты
fn btn_make_backup() -> RECT { rect(24, 368, 516, 412) }
fn btn_scary_programs() -> RECT { rect(24, 424, 516, 468) }
fn btn_cancel() -> RECT { rect(24, 480, 180, 516) }
fn btn_back() -> RECT { rect(24, 516, 180, 552) }
fn btn_quit_nobackup() -> RECT { rect(200, 516, 516, 552) }
fn btn_continue() -> RECT { rect(24, 480, 516, 524) }

fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | (g << 8) | (b << 16))
}

fn card_rect(index: usize) -> RECT {
    let col = (index % 2) as i32;
    let row = (index / 2) as i32;
    let x = 24 + col * 256;
    let y = 148 + row * 104;
    rect(x, y, x + 240, y + 88)
}

fn draw_text(hdc: HDC, r: &RECT, text: &str, color: COLORREF, align_center: bool) {
    let mut box_rect = *r;
    unsafe {
        let mut w = wide(text);
        SetTextColor(hdc, color);
        let flags = DT_SINGLELINE | DT_VCENTER;
        let flags = if align_center { flags | DT_CENTER } else { flags };
        let _ = DrawTextW(hdc, &mut w, &mut box_rect, flags);
    }
}

fn fill(hdc: HDC, r: &RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(hdc, r, HBRUSH(brush.0));
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

fn frame(hdc: HDC, r: &RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FrameRect(hdc, r, HBRUSH(brush.0));
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

fn draw_banner(hdc: HDC, r: &RECT) {
    unsafe {
        let w = wide(BANNER_PATH);
        let bmp = LoadImageW(
            None,
            PCWSTR(w.as_ptr()),
            IMAGE_BITMAP,
            r.right - r.left,
            r.bottom - r.top,
            LR_LOADFROMFILE,
        );
        if let Ok(h) = bmp {
            let hb = HBITMAP(h.0);
            let mem = CreateCompatibleDC(Some(hdc));
            let old = SelectObject(mem, HGDIOBJ(hb.0));
            let _ = BitBlt(hdc, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(mem), 0, 0, SRCCOPY);
            let _ = SelectObject(mem, old);
            let _ = DeleteDC(mem);
            let _ = DeleteObject(HGDIOBJ(hb.0));
        }
    }
}

fn draw_wrapped(hdc: HDC, r: &RECT, text: &str, color: COLORREF) {
    let mut box_rect = *r;
    unsafe {
        let mut w = wide(text);
        SetTextColor(hdc, color);
        let _ = DrawTextW(hdc, &mut w, &mut box_rect, DT_WORDBREAK);
    }
}

fn paint_startup(
    hdc: HDC,
    screen: u8,
    violet: COLORREF,
    cyan: COLORREF,
    rose: COLORREF,
    orange: COLORREF,
    white: COLORREF,
    muted: COLORREF,
    bg: COLORREF,
) {
    fill(hdc, &rect(0, 0, CLIENT_W, CLIENT_H), bg);
    fill(hdc, &rect(0, 0, CLIENT_W, 100), rgb(16, 14, 34));
    draw_banner(hdc, &rect(250, 0, CLIENT_W, 100));
    fill(hdc, &rect(0, 0, 6, 100), violet);
    fill(hdc, &rect(0, 96, CLIENT_W, 100), rose);
    draw_text(hdc, &rect(20, 14, 340, 46), "GAME MODE // ЗАЩИТА", white, false);
    draw_text(hdc, &rect(20, 52, 280, 80), "Разработчик: Suslik", rose, false);

    match screen {
        0 => {
            draw_text(hdc, &rect(24, 120, 516, 152), "⚠️ ВНИМАНИЕ!", orange, false);
            draw_wrapped(
                hdc,
                &rect(24, 156, 516, 264),
                "Перед началом работы обязательно сделайте бэкап системы и реестра, чтобы при необходимости вернуть стабильную работу Windows. Будьте осторожны!",
                white,
            );
            frame(hdc, &rect(24, 274, 516, 352), violet);
            draw_wrapped(hdc, &rect(36, 282, 504, 346), backup::DISCLAIMER, muted);
            let b1 = btn_make_backup();
            fill(hdc, &b1, violet);
            draw_text(hdc, &b1, "Сделать бэкап сейчас", white, true);
            let b2 = btn_scary_programs();
            fill(hdc, &b2, cyan);
            draw_text(hdc, &b2, "Страшно делать бэкап? Лучшие программы для полного образа Windows", rgb(9, 10, 22), true);
            let b3 = btn_cancel();
            fill(hdc, &b3, rgb(44, 38, 62));
            draw_text(hdc, &b3, "Отмена", white, true);
        }
        1 => {
            draw_text(hdc, &rect(24, 114, 516, 142), "Проверенные бесплатные программы для полного образа Windows", cyan, false);
            for (i, (name, _)) in backup::BACKUP_PROGRAMS.iter().enumerate() {
                let r = btn_prog(i);
                fill(hdc, &r, rgb(28, 24, 52));
                frame(hdc, &r, violet);
                draw_text(hdc, &r, name, white, true);
            }
            frame(hdc, &rect(24, 440, 516, 506), rose);
            draw_wrapped(hdc, &rect(36, 446, 504, 500), backup::DISCLAIMER, muted);
            let b1 = btn_back();
            fill(hdc, &b1, rgb(44, 38, 62));
            draw_text(hdc, &b1, "Назад", white, true);
            let b2 = btn_quit_nobackup();
            fill(hdc, &b2, rgb(70, 26, 40));
            draw_text(hdc, &b2, "Закрыть без бэкапа", white, true);
        }
        _ => {
            draw_text(hdc, &rect(24, 120, 516, 158), "Умница! Бэкап от Suslik создан!", cyan, false);
            draw_wrapped(
                hdc,
                &rect(24, 166, 516, 232),
                "Реестр экспортирован в Backups\\, создана Точка восстановления Windows. Теперь настройки открыты.",
                white,
            );
            frame(hdc, &rect(24, 244, 516, 360), violet);
            draw_wrapped(hdc, &rect(36, 252, 504, 352), backup::DISCLAIMER, muted);
            draw_wrapped(
                hdc,
                &rect(24, 372, 516, 436),
                "Также рекомендую бесплатные программы для полного образа диска: Hasleo Backup Suite Free, Veeam Agent Free, EaseUS Todo Backup Free, Rescuezilla.",
                white,
            );
            let b = btn_continue();
            fill(hdc, &b, violet);
            draw_text(hdc, &b, "Продолжить в GameMode", white, true);
        }
    }
}

/// Нативная отрисовка тёмного окна Dark Anime / Cyber-Neon.
fn paint_ui(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_invalid() {
            return;
        }
        let _ = SetBkMode(hdc, TRANSPARENT);
        // Тёмно-индиговый фон на ВСЮ клиентскую область (убирает белую полосу внизу).
        let mut client = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let _ = GetClientRect(hwnd, &mut client);
        let bg = rgb(9, 10, 22);          // глубокий тёмно-индиговый
        let top = rgb(16, 14, 34);
        let violet = rgb(176, 74, 255);   // неоново-фиолетовый
        let cyan = rgb(52, 224, 214);     // бирюзовый
        let rose = rgb(255, 122, 158);    // мягкий розовый
        let orange = rgb(255, 158, 92);   // мягкий оранжевый
        let white = rgb(255, 255, 255);
        let muted = rgb(170, 180, 208);
        let card_on = rgb(22, 20, 46);
        let card_off = rgb(15, 14, 32);

        fill(hdc, &rect(0, 0, client.right, client.bottom), bg);

        let (on, clean_status, tab, net_report, audit_export, copied_sha, startup_screen) = match ui_slot().lock() {
            Ok(g) => match g.as_ref() {
                Some(u) => (
                    u.on,
                    u.clean_status.clone(),
                    u.tab,
                    u.net_report.clone(),
                    u.audit_export.clone(),
                    u.copied_sha,
                    u.startup_screen,
                ),
                None => (false, None, 0, None, None, false, 0),
            },
            Err(_) => (false, None, 0, None, None, false, 0),
        };
        let mods = *state::modules().lock().unwrap_or_else(|e| e.into_inner());

        if startup_screen <= STARTUP_LOCKED_MAX {
            paint_startup(hdc, startup_screen, violet, cyan, rose, orange, white, muted, bg);
            let _ = EndPaint(hwnd, &ps);
            return;
        }

        fill(hdc, &rect(0, 0, CLIENT_W, 100), top);
        draw_banner(hdc, &rect(250, 0, CLIENT_W, 100));
        fill(hdc, &rect(0, 0, 5, 100), violet);
        fill(hdc, &rect(CLIENT_W - 5, 0, CLIENT_W, 100), cyan);
        fill(hdc, &rect(0, 96, CLIENT_W, 100), violet);

        draw_text(hdc, &rect(20, 8, 300, 40), "GAME MODE", white, false);
        let status_text = if on { "ВКЛ" } else { "ВЫКЛ" };
        draw_text(hdc, &rect(150, 8, 300, 40), status_text, if on { cyan } else { rose }, false);
        draw_text(
            hdc,
            &rect(20, 42, 300, 68),
            &format!("Активных модулей: {} / 5", mods.count_enabled()),
            muted,
            false,
        );
        draw_text(hdc, &rect(20, 70, 260, 94), "Разработчик: Suslik", rose, false);

        let cb = clean_button_rect();
        fill(hdc, &cb, cyan);
        draw_text(hdc, &cb, "Очистить ОЗУ", rgb(9, 10, 22), true);

        for i in 0..6 {
            let tr = tab_rect(i);
            fill(hdc, &tr, if i == tab { rgb(32, 24, 60) } else { rgb(14, 13, 30) });
            if i == tab {
                fill(hdc, &rect(tr.left, 132, tr.right, 136), if i == 3 { rose } else { cyan });
            }
            draw_text(hdc, &tr, TABS[i], if i == tab { cyan } else { muted }, true);
        }

        match tab {
            0 => {
                for i in 0..5 {
                    let cr = card_rect(i);
                    let enabled = [
                        mods.clean,
                        mods.timer,
                        mods.autogame,
                        mods.netboost,
                        mods.battery,
                    ][i];
                    fill(hdc, &cr, if enabled { card_on } else { card_off });
                    frame(hdc, &cr, if enabled { violet } else { rgb(52, 48, 78) });
                    fill(hdc, &rect(cr.left, cr.top, cr.left + 5, cr.bottom), if enabled { cyan } else { rgb(70, 66, 92) });
                    draw_text(hdc, &rect(cr.left + 14, cr.top + 6, cr.right - 8, cr.top + 30), CARD_TITLES[i], white, false);
                    draw_text(hdc, &rect(cr.left + 14, cr.top + 28, cr.right - 8, cr.top + 50), CARD_SUBS[i], muted, false);
                    draw_text(hdc, &rect(cr.left + 14, cr.top + 54, cr.right - 8, cr.bottom - 2), if enabled { "● ВКЛ" } else { "○ ВЫКЛ" }, if enabled { cyan } else { muted }, false);
                }
                let mut bottom_text = battery_short();
                if let Some(s) = clean_status {
                    bottom_text.push_str("  |  ");
                    bottom_text.push_str(&s);
                }
                draw_text(hdc, &rect(22, 568, 320, 604), &bottom_text, white, false);
                let bb = battery_button_rect();
                fill(hdc, &bb, rgb(34, 28, 58));
                frame(hdc, &bb, rose);
                draw_text(hdc, &bb, "Наушники заряжены", white, true);
            }
            1 => {
                let info = sysinfo::detect();
                let lines = [
                    format!("Устройство: {}", info.device),
                    format!("ОС: {}", info.os),
                    format!("CPU: {}", info.cpu),
                    format!("GPU: {}", info.gpu),
                    format!("ОЗУ: {:.1} ГБ ({})", info.ram_gb, if info.ram_gb <= 8.0 { "усиленная очистка" } else { "мягкий режим" }),
                    format!("Сеть: {}", info.net),
                ];
                for (i, line) in lines.iter().enumerate() {
                    draw_text(hdc, &rect(24, 148 + i as i32 * 26, 516, 172 + i as i32 * 26), line, white, false);
                }
                let r = auto_opt_rect();
                fill(hdc, &r, violet);
                draw_text(hdc, &r, "Подобрать оптимально для вашего ПК", white, true);
                let r2 = clean_caches_rect();
                fill(hdc, &r2, cyan);
                draw_text(hdc, &r2, "Очистить кэш шейдеров и Temp", rgb(9, 10, 22), true);
                draw_text(hdc, &rect(24, 414, 516, 440), "Честная мышь 1:1, MMCSS и таймер — только с откатом", muted, false);
                draw_text(hdc, &rect(24, 440, 516, 466), "Питание, DNS, Defender и MinAnimate не изменяются", muted, false);
            }
            2 => {
                let info = sysinfo::detect();
                draw_text(hdc, &rect(24, 196, 516, 222), &format!("Тип подключения: {}", info.net), white, false);
                let r = analyze_net_rect();
                fill(hdc, &r, cyan);
                draw_text(hdc, &r, "Проанализировать мою сеть и дать рекомендации", rgb(9, 10, 22), true);
                draw_text(hdc, &rect(24, 226, 516, 252), "Только диагностика: DNS и сеть не меняются (zapret не затрагивается)", muted, false);
                if let Some(report) = net_report {
                    for (i, line) in report.lines().take(8).enumerate() {
                        draw_text(hdc, &rect(24, 264 + i as i32 * 28, 516, 290 + i as i32 * 28), line, white, false);
                    }
                } else {
                    draw_text(hdc, &rect(24, 272, 516, 302), "Нажмите кнопку для проверки пинга", muted, false);
                }
            }
            3 => {
                draw_text(hdc, &rect(24, 144, 516, 172), "Восстановление и Софт (рекомендации Suslik)", rose, false);
                let r = btn_backup_now();
                fill(hdc, &r, violet);
                draw_text(hdc, &r, "Создать бэкап реестра и Точку восстановления сейчас", white, true);
                let r2 = btn_rstrui();
                fill(hdc, &r2, rgb(34, 28, 58));
                frame(hdc, &r2, cyan);
                draw_text(hdc, &r2, "Открыть восстановление системы Windows (rstrui.exe)", white, true);
                frame(hdc, &rect(24, 240, 516, 340), rose);
                draw_wrapped(hdc, &rect(36, 246, 504, 334), backup::DISCLAIMER, muted);
                draw_text(hdc, &rect(24, 348, 516, 372), "Бэкап диска (официальные сайты):", cyan, false);
                for (i, (name, _)) in backup::BACKUP_PROGRAMS.iter().enumerate() {
                    let rr = btn_prog(i);
                    fill(hdc, &rr, rgb(28, 24, 52));
                    frame(hdc, &rr, violet);
                    draw_text(hdc, &rr, name, white, true);
                }
                draw_text(hdc, &rect(24, 444, 516, 468), "Игры и диагностика (официальные сайты):", cyan, false);
                for (i, (name, _)) in backup::GAME_PROGRAMS.iter().enumerate() {
                    let col = (i % 2) as i32;
                    let row = (i / 2) as i32;
                    let rr = rect(24 + col * 248, 472 + row * 30, 260 + col * 248, 498 + row * 30);
                    fill(hdc, &rr, rgb(22, 20, 44));
                    frame(hdc, &rr, rgb(76, 62, 112));
                    draw_text(hdc, &rr, name, white, true);
                }
                draw_text(hdc, &rect(24, 572, 516, 598), "Разработчик: Suslik • без рекламы и партнёрок", rose, false);
            }
            4 => {
                let warnings = [
                    "⚠️ ОПАСНО! Отключение Защитника — запрещено правилами",
                    "Совет: добавьте папку игр в Исключения Defender",
                    "⚠️ ОПАСНО! Отключение телеметрии и служб — запрещено",
                    "Совет: отключите только рекламный ID, оставьте Xbox",
                    "⚠️ ОПАСНО! MinAnimate и UAC — запрещено правилами",
                    "Совет: режим уведомлений UAC без затемнения экрана",
                ];
                for (i, line) in warnings.iter().enumerate() {
                    draw_text(hdc, &rect(24, 152 + i as i32 * 34, 516, 182 + i as i32 * 34), line, if i % 2 == 0 { orange } else { muted }, false);
                }
                draw_text(hdc, &rect(24, 376, 516, 406), "Все опасные переключатели отключены для защиты Windows 11", white, false);
            }
            _ => {
                draw_text(hdc, &rect(24, 148, 516, 176), "Журнал действий (WinAPI / реестр / pwsh):", cyan, false);
                for (i, line) in audit::recent(8).iter().enumerate() {
                    let short: String = line.chars().take(68).collect();
                    draw_text(hdc, &rect(24, 178 + i as i32 * 26, 516, 202 + i as i32 * 26), &short, white, false);
                }
                let sha = audit::cached_sha256();
                draw_text(hdc, &rect(24, 402, 516, 428), &format!("SHA-256: {}", &sha[..24.min(sha.len())]), muted, false);
                if let Some(p) = audit_export {
                    draw_text(hdc, &rect(24, 428, 516, 452), &format!("Отчёт: {}", p), cyan, false);
                }
                if copied_sha {
                    draw_text(hdc, &rect(24, 450, 516, 468), "SHA-256 скопирован в буфер обмена", rose, false);
                }
                let r = export_report_rect();
                fill(hdc, &r, rgb(34, 28, 58));
                frame(hdc, &r, cyan);
                draw_text(hdc, &r, "Экспортировать отчёт", white, true);
                let r2 = copy_sha_rect();
                fill(hdc, &r2, rgb(34, 28, 58));
                frame(hdc, &r2, cyan);
                draw_text(hdc, &r2, "Скопировать SHA-256", white, true);
                let r3 = full_rollback_rect();
                fill(hdc, &r3, rgb(60, 26, 40));
                frame(hdc, &r3, rose);
                draw_text(hdc, &r3, "Полный откат изменений GameMode", white, true);
                draw_text(hdc, &rect(24, 560, 516, 588), "Разработчик: Suslik • без рекламы и партнёрок", rose, false);
            }
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

fn hit(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn handle_canvas_click(hwnd: HWND, x: i32, y: i32) {
    // Стартовый экран защиты: доступ к твикам заблокирован до бэкапа.
    let startup = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.startup_screen).unwrap_or(0),
        Err(_) => 0,
    };
    if startup <= STARTUP_LOCKED_MAX {
        match startup {
            0 => {
                if hit(&btn_make_backup(), x, y) {
                    if backup::create_backup(&crate::log) {
                        if let Ok(mut g) = ui_slot().lock() {
                            if let Some(u) = g.as_mut() {
                                u.startup_screen = 2;
                            }
                        }
                    }
                } else if hit(&btn_scary_programs(), x, y) || hit(&btn_cancel(), x, y) {
                    if let Ok(mut g) = ui_slot().lock() {
                        if let Some(u) = g.as_mut() {
                            u.startup_screen = 1;
                        }
                    }
                }
            }
            1 => {
                for (i, (_, url)) in backup::BACKUP_PROGRAMS.iter().enumerate() {
                    if hit(&btn_prog(i), x, y) {
                        backup::open_url(url);
                        return;
                    }
                }
                if hit(&btn_back(), x, y) {
                    if let Ok(mut g) = ui_slot().lock() {
                        if let Some(u) = g.as_mut() {
                            u.startup_screen = 0;
                        }
                    }
                } else if hit(&btn_quit_nobackup(), x, y) {
                    unsafe { PostQuitMessage(0) };
                    return;
                }
            }
            _ => {
                if hit(&btn_continue(), x, y) {
                    if let Ok(mut g) = ui_slot().lock() {
                        if let Some(u) = g.as_mut() {
                            u.startup_screen = 3;
                        }
                    }
                }
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
        return;
    }

    if hit(&clean_button_rect(), x, y) {
        post_command(hwnd.0 as usize, Command::Clean);
        return;
    }
    let tab = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.tab).unwrap_or(0),
        Err(_) => 0,
    };
    for i in 0..6 {
        if hit(&tab_rect(i), x, y) {
            if let Ok(mut g) = ui_slot().lock() {
                if let Some(u) = g.as_mut() {
                    u.tab = i;
                }
            }
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
            return;
        }
    }
    match tab {
        0 => {
            if hit(&battery_button_rect(), x, y) {
                reset_battery();
                return;
            }
            for i in 0..5 {
                if hit(&card_rect(i), x, y) {
                    let mods = state::toggle_module(i);
                    audit::record(&format!(
                        "Модуль '{}' -> {}",
                        CARD_TITLES[i],
                        if [mods.clean, mods.timer, mods.autogame, mods.netboost, mods.battery][i] { "ВКЛ" } else { "ВЫКЛ" }
                    ));
                    post_command(hwnd.0 as usize, Command::ReloadModules);
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, true);
                    }
                    return;
                }
            }
        }
        1 => {
            if hit(&auto_opt_rect(), x, y) {
                post_command(hwnd.0 as usize, Command::AutoOptimize);
            } else if hit(&clean_caches_rect(), x, y) {
                post_command(hwnd.0 as usize, Command::CleanCaches);
            }
        }
        2 => {
            if hit(&analyze_net_rect(), x, y) {
                let report = sysinfo::analyze_network(&crate::log);
                if let Ok(mut g) = ui_slot().lock() {
                    if let Some(u) = g.as_mut() {
                        u.net_report = Some(report);
                    }
                }
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
            }
        }
        3 => {
            if hit(&btn_backup_now(), x, y) {
                if backup::create_backup(&crate::log) {
                    audit::record("Создан бэкап реестра Suslik и Точка восстановления");
                }
            } else if hit(&btn_rstrui(), x, y) {
                backup::open_restore_ui();
            } else {
                for (i, (_, url)) in backup::BACKUP_PROGRAMS.iter().enumerate() {
                    if hit(&btn_prog(i), x, y) {
                        backup::open_url(url);
                        return;
                    }
                }
                for (i, (_, url)) in backup::GAME_PROGRAMS.iter().enumerate() {
                    let col = (i % 2) as i32;
                    let row = (i / 2) as i32;
                    let rr = rect(24 + col * 248, 472 + row * 30, 260 + col * 248, 498 + row * 30);
                    if hit(&rr, x, y) {
                        backup::open_url(url);
                        return;
                    }
                }
            }
        }
        5 => {
            if hit(&export_report_rect(), x, y) {
                let p = audit::export_report();
                if let Ok(mut g) = ui_slot().lock() {
                    if let Some(u) = g.as_mut() {
                        u.audit_export = Some(p);
                    }
                }
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
            } else if hit(&copy_sha_rect(), x, y) {
                let ok = audit::copy_to_clipboard(&audit::sha256_self());
                if let Ok(mut g) = ui_slot().lock() {
                    if let Some(u) = g.as_mut() {
                        u.copied_sha = ok;
                    }
                }
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
            } else if hit(&full_rollback_rect(), x, y) {
                post_command(hwnd.0 as usize, Command::FullRollback);
            }
        }
        _ => {}
    }
}

/// Принимает сырой указатель HWND (usize), чтобы можно было передавать его в фоновые нити.
pub fn post_command(hwnd_raw: usize, cmd: Command) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let _ = PostMessageW(
            Some(hwnd),
            WM_GAMEMODE_IPC,
            WPARAM(cmd as usize),
            LPARAM(0),
        );
    }
}

/// Мгновенный визуальный отклик на клик: подсказка, иконка, меню и кнопка.
/// Само переключение уходит в фоновый поток через очередь команд.
pub fn toggle_click() {
    let locked = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.startup_screen <= STARTUP_LOCKED_MAX).unwrap_or(true),
        Err(_) => true,
    };
    if locked {
        return;
    }
    let (hwnd_raw, next) = {
        let slot = ui_slot();
        let Ok(mut guard) = slot.lock() else {
            return;
        };
        let Some(ui) = guard.as_mut() else {
            return;
        };
        ui.on = !ui.on;
        (ui.hwnd_raw, ui.on)
    };
    update_ui_state(next);
    post_command(hwnd_raw, Command::Toggle);
}

/// Обновляет подсказку, иконку (зелёная рамка при ВКЛ), пункт меню и кнопку окна.
pub fn update_ui_state(is_on: bool) {
    let slot = ui_slot();
    let Ok(mut guard) = slot.lock() else {
        return;
    };
    let Some(ui) = guard.as_mut() else {
        return;
    };
    ui.on = is_on;
    unsafe {
        let hwnd = HWND(ui.hwnd_raw as *mut c_void);
        let tip = format!(
            "{} | {}",
            if is_on { "GameMode: ВКЛ" } else { "GameMode: ВЫКЛ" },
            battery_short()
        );
        let mut nid = notify_data(
            hwnd,
            if is_on { ui.icon_on } else { ui.icon_off },
            &tip,
        );
        nid.uFlags = NIF_ICON | NIF_TIP;
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);

        let flags = MF_BYCOMMAND | MF_STRING | if is_on { MF_CHECKED } else { MF_UNCHECKED };
        let label = if is_on {
            w!("GameMode: ВКЛ (выключить)")
        } else {
            w!("GameMode: ВЫКЛ (включить)")
        };
        let _ = ModifyMenuW(ui.menu, 1, flags, 1, PCWSTR(label.as_ptr()));
        let b_label = wide(&battery_menu_label());
        let _ = ModifyMenuW(
            ui.menu,
            5,
            MF_BYCOMMAND | MF_STRING,
            5,
            PCWSTR(b_label.as_ptr()),
        );

        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

/// Сообщение от фонового потока с фактическим состоянием после отката/применения.
pub fn post_ui_state(is_on: bool) {
    let hwnd_raw = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.hwnd_raw).unwrap_or(0),
        Err(_) => 0,
    };
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd_raw as *mut c_void)),
            WM_GAMEMODE_UI_STATE,
            WPARAM(if is_on { 1 } else { 0 }),
            LPARAM(0),
        );
    }
}

/// Фоновый воркер сообщает, сколько МБ освобождено.
pub fn post_clean_status(freed_mb: i64) {
    let hwnd_raw = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.hwnd_raw).unwrap_or(0),
        Err(_) => 0,
    };
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd_raw as *mut c_void)),
            WM_GAMEMODE_CLEAN_STATUS,
            WPARAM(freed_mb as usize),
            LPARAM(0),
        );
    }
}

/// Показывает результат очистки в подсказке трея и в окне на 6 секунд.
pub fn show_clean_status(freed_mb: i64) {
    let Ok(mut guard) = ui_slot().lock() else {
        return;
    };
    let Some(ui) = guard.as_mut() else {
        return;
    };
    let text = if freed_mb > 0 {
        format!("Очищено: +{} МБ", freed_mb)
    } else {
        format!("Очищено: {:+} МБ", freed_mb)
    };
    unsafe {
        let hwnd = HWND(ui.hwnd_raw as *mut c_void);
        let mut nid = notify_data(hwnd, if ui.on { ui.icon_on } else { ui.icon_off }, &text);
        nid.uFlags = NIF_ICON | NIF_TIP;
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        ui.clean_status = Some(text);
        let _ = InvalidateRect(Some(hwnd), None, true);
        let _ = SetTimer(Some(hwnd), 3, 6000, None);
    }
}

/// Возвращает обычную подсказку и статус после показа результата.
pub fn clear_clean_status() {
    let on = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.on).unwrap_or(false),
        Err(_) => false,
    };
    unsafe {
        let hwnd_raw = ui_slot().lock().ok().and_then(|g| g.as_ref().map(|u| u.hwnd_raw)).unwrap_or(0);
        if hwnd_raw != 0 {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                Some(HWND(hwnd_raw as *mut c_void)),
                3,
            );
        }
    }
    if let Ok(mut g) = ui_slot().lock() {
        if let Some(ui) = g.as_mut() {
            ui.clean_status = None;
        }
    }
    update_ui_state(on);
}

pub fn post_done() {
    let hwnd_raw = match ui_slot().lock() {
        Ok(g) => g.as_ref().map(|u| u.hwnd_raw).unwrap_or(0),
        Err(_) => 0,
    };
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd_raw as *mut c_void)),
            WM_GAMEMODE_DONE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let reg_msg = RegisterWindowMessageW(PCWSTR(wide("GameMode_SingleInstance_Command").as_ptr()));
    if reg_msg != 0 && msg == reg_msg {
        post_command(
            hwnd.0 as usize,
            Command::from_u32(wparam.0 as u32).unwrap_or(Command::Toggle),
        );
        return LRESULT(0);
    }
    match msg {
        WM_PAINT => {
            paint_ui(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            handle_canvas_click(hwnd, x, y);
            LRESULT(0)
        }
        WM_TRAYICON => {
            match lparam.0 as u32 {
                WM_LBUTTONUP => toggle_click(),
                WM_RBUTTONUP => show_tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as u32;
            let hwnd_raw = hwnd.0 as usize;
            match id {
                1 => toggle_click(),
                2 => post_command(hwnd_raw, Command::Clean),
                3 => post_command(hwnd_raw, Command::Show),
                4 => post_command(hwnd_raw, Command::Exit),
                5 => reset_battery(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let locked = match ui_slot().lock() {
                Ok(g) => g.as_ref().map(|u| u.startup_screen <= STARTUP_LOCKED_MAX).unwrap_or(false),
                Err(_) => false,
            };
            if locked {
                // Закрыли окно, так и не сделав бэкап — выходим сразу.
                PostQuitMessage(0);
            } else {
                post_command(hwnd.0 as usize, Command::Exit);
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => {
            post_command(hwnd.0 as usize, Command::Exit);
            LRESULT(1)
        }
        WM_ENDSESSION => {
            post_command(hwnd.0 as usize, Command::Exit);
            LRESULT(0)
        }
        WM_GAMEMODE_IPC | WM_GAMEMODE_UI_STATE | WM_GAMEMODE_DONE | WM_GAMEMODE_CLEAN_STATUS => {
            LRESULT(0)
        } // главный цикл
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn show_tray_menu(hwnd: HWND) {
    let menu = match ui_slot().lock() {
        Ok(g) => match g.as_ref() {
            Some(u) => u.menu,
            None => return,
        },
        Err(_) => return,
    };
    unsafe {
        let mut pt = windows::Win32::Foundation::POINT::default();
        let _ = GetCursorPos(&mut pt);
        // TPM_RETURNCMD возвращает выбранный ID; TPM_NONOTIFY не шлёт WM_COMMAND.
        let picked = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_NONOTIFY).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let hwnd_raw = hwnd.0 as usize;
        match picked.0 {
            1 => toggle_click(),
            2 => post_command(hwnd_raw, Command::Clean),
            3 => post_command(hwnd_raw, Command::Show),
            4 => post_command(hwnd_raw, Command::Exit),
            _ => {}
        }
    }
}

fn load_icon(path: &str) -> HICON {
    unsafe {
        let wpath = wide(path);
        LoadImageW(
            None,
            PCWSTR(wpath.as_ptr()),
            IMAGE_ICON,
            32,
            32,
            LR_LOADFROMFILE,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or_default()
    }
}

fn notify_data(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.hIcon = icon;
    let t = wide(tip);
    for (dst, src) in nid.szTip.iter_mut().zip(t.iter()) {
        *dst = *src;
    }
    nid
}

pub fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let mut nid = notify_data(hwnd, HICON::default(), "");
        nid.uFlags = NIF_TIP;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn create_ui() -> Option<HWND> {
    unsafe {
        let cls = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: HINSTANCE::default(),
            lpszClassName: CLASS_NAME,
            hbrBackground: HBRUSH(std::ptr::null_mut()), // рисуем сами в WM_PAINT
            ..Default::default()
        };
        if RegisterClassW(&cls) == 0 {
            return None;
        }
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        let mut wr = rect(0, 0, CLIENT_W, CLIENT_H);
        let _ = AdjustWindowRectEx(
            &mut wr,
            style,
            false,
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
        );
        let hwnd = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            CLASS_NAME,
            WINDOW_TITLE,
            style,
            100,
            100,
            wr.right - wr.left,
            wr.bottom - wr.top,
            None,
            None,
            None,
            None,
        )
        .ok()?;

        // Постоянное меню трея (чтобы можно было менять галочку и текст)
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(w!("GameMode: ВЫКЛ (включить)").as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(w!("Очистить память").as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(w!("Показать окно").as_ptr()));
        let b_label = wide(&battery_menu_label());
        let _ = AppendMenuW(menu, MF_STRING, 5, PCWSTR(b_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 4, PCWSTR(w!("Выход (откат)").as_ptr()));

        // Окно рисуется полностью нативным GDI (Dark Anime / Cyber-Neon), без дочерних контролов.
        let icon_off = load_icon(ICON_OFF_PATH);
        let icon_on = load_icon(ICON_ON_PATH);
        let startup_screen = if backup::has_backup() {
            crate::log("Вижу, у вас уже есть бэкап от программы разработчика Suslik! Доступ к настройкам открыт.");
            3
        } else {
            crate::log("Бэкап Suslik не найден — показан стартовый экран защиты");
            0
        };
        if let Ok(mut guard) = ui_slot().lock() {
            *guard = Some(UiHandle {
                hwnd_raw: hwnd.0 as usize,
                icon_on,
                icon_off,
                menu,
                on: false,
                clean_status: None,
                tab: 0,
                net_report: None,
                audit_export: None,
                copied_sha: false,
                startup_screen,
            });
        }
        if startup_screen <= STARTUP_LOCKED_MAX {
            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
            );
        }
        let nid = notify_data(hwnd, icon_off, &format!("GameMode: ВЫКЛ | {}", battery_short()));
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        let _ = SetTimer(Some(hwnd), 1, 250, None); // IPC-очередь
        let _ = SetTimer(Some(hwnd), 2, 30_000, None); // ужимание нефокусных фоновых процессов
        let _ = SetTimer(Some(hwnd), 4, 60_000, None); // обновление счётчика батареи RS322 ROX
        Some(hwnd)
    }
}

pub fn show_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
        );
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
    }
}

#[allow(dead_code)]
pub fn message_loop() {
    unsafe {
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

