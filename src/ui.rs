// GameMode — интерфейс: окно 1160x740, 8 разделов, нативный GDI/GDI+,
// три встроенных аниме-арта, единый список интерактивных зон, hover, модальные окна.
// Тема: Dark Anime / Cyber-Neon. Все функции бесплатны, без рекламы и подписок.

use std::ffi::c_void;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect,
    GetStockObject, InvalidateRect, IntersectClipRect, RestoreDC, RoundRect, SaveDC, SelectObject,
    SetBkMode, SetTextColor, UpdateWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, FF_DONTCARE, HBRUSH, HDC, HFONT, HGDIOBJ, NULL_BRUSH,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, GetClientRect,
    GetCursorPos, GetSystemMetrics, IsWindowVisible, KillTimer, LoadCursorW, LoadImageW, MF_BYCOMMAND,
    MF_CHECKED, MF_STRING, MF_UNCHECKED, ModifyMenuW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetCursor, SetForegroundWindow, SetTimer, ShowWindow, TrackPopupMenuEx,
    HICON, HMENU, IDC_HAND, IMAGE_ICON, LR_LOADFROMFILE, MINMAXINFO, SW_HIDE, SW_RESTORE, SW_SHOW,
    TPM_NONOTIFY, TPM_RETURNCMD, WINDOW_EX_STYLE, WM_APP, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_ENDSESSION,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

use crate::headset;
use crate::ipc::{Command as IpcCommand, WM_GAMEMODE_IPC};
use crate::{
    audit, backup, cleaner, games, gdiplus, metrics, settings, state, sysinfo, sysops, tweaks,
};

pub const WM_GAMEMODE_UI_STATE: u32 = WM_GAMEMODE_IPC + 2;
pub const WM_GAMEMODE_DONE: u32 = WM_GAMEMODE_IPC + 3;
pub const WM_GAMEMODE_CLEAN_STATUS: u32 = WM_GAMEMODE_IPC + 4;
const WM_TRAYICON: u32 = WM_GAMEMODE_IPC + 1;
const WM_ASYNC: u32 = WM_APP + 31;
const TRAY_UID: u32 = 1337;
const CLASS_NAME: PCWSTR = w!("GameModeWindow");
const WINDOW_TITLE: PCWSTR = w!("GameMode — Suslik");
const ICON_OFF_PATH: &str = r"gamemode_off.ico";
const ICON_ON_PATH: &str = r"gamemode_on.ico";
const BATTERY_STATE: &str = r"State\headset_battery.state";
const ART_PATHS: [&str; 3] = [
    r"assets\art_red_eye.png",
    r"assets\art_kimono.png",
    r"assets\art_dark_kimono.png",
];
const ART_NAMES: [(&str, &str); 3] = [
    ("Алый глаз", "Red Eye"),
    ("Кимоно", "Kimono"),
    ("Тёмное кимоно", "Dark Kimono"),
];
const STARTUP_LOCKED_MAX: u8 = 2;
const CLIENT_W: i32 = 1160;
const CLIENT_H: i32 = 740;
const SIDE_W: i32 = 272;
const CX: i32 = 300;
const CW: i32 = 832; // 300..1132
const P_TOP: i32 = 80;
const NAV_COUNT: usize = 8;
const BOOSTER_COUNT: usize = 4;
const PROFILE_COUNT: usize = 3;
const CLEAN_COUNT: usize = 6;

// ---------- Палитра Dark Anime / Cyber-Neon ----------
const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | (g << 8) | (b << 16))
}
const BG: COLORREF = rgb(9, 10, 22);
const SIDE: COLORREF = rgb(12, 11, 26);
const TOP: COLORREF = rgb(14, 13, 31);
const CARD: COLORREF = rgb(17, 16, 37);
const CARD2: COLORREF = rgb(22, 20, 46);
const CARD3: COLORREF = rgb(28, 24, 56);
const BORDER: COLORREF = rgb(48, 42, 82);
const BORDER2: COLORREF = rgb(72, 58, 116);
const VIOLET: COLORREF = rgb(176, 74, 255);
const CYAN: COLORREF = rgb(52, 224, 214);
const ROSE: COLORREF = rgb(255, 122, 158);
const ORANGE: COLORREF = rgb(255, 158, 92);
const GREEN: COLORREF = rgb(110, 235, 150);
const YELLOW: COLORREF = rgb(255, 205, 100);
const RED: COLORREF = rgb(255, 92, 92);
const WHITE: COLORREF = rgb(245, 246, 255);
const MUTED: COLORREF = rgb(170, 180, 208);
const DIM: COLORREF = rgb(112, 118, 148);
const DARK_TEXT: COLORREF = rgb(9, 10, 22);

fn mix(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    let ch = |sh: u32| -> u32 {
        let x = ((a.0 >> sh) & 0xFF) as f32;
        let y = ((b.0 >> sh) & 0xFF) as f32;
        (x + (y - x) * t).round().clamp(0.0, 255.0) as u32
    };
    rgb(ch(0), ch(8), ch(16))
}

fn lighten(c: COLORREF, t: f32) -> COLORREF {
    mix(c, WHITE, t)
}

fn darken(c: COLORREF, t: f32) -> COLORREF {
    mix(c, DARK_TEXT, t)
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

fn hit(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn intersect(a: RECT, b: RECT) -> Option<RECT> {
    let r = rect(a.left.max(b.left), a.top.max(b.top), a.right.min(b.right), a.bottom.min(b.bottom));
    if r.right > r.left && r.bottom > r.top {
        Some(r)
    } else {
        None
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn tr<'a>(en: bool, ru: &'a str, eng: &'a str) -> &'a str {
    if en {
        eng
    } else {
        ru
    }
}

fn page_title(page: usize, en: bool) -> &'static str {
    match page {
        0 => tr(en, "Главная панель", "Dashboard"),
        1 => tr(en, "Игровой режим", "Game Mode"),
        2 => tr(en, "Оптимизации", "Optimizations"),
        3 => tr(en, "Ускорения и Очистка", "Boosts & Cleanup"),
        4 => tr(en, "Библиотека игр", "Game Library"),
        5 => tr(en, "Резервные копии и Восстановление", "Backups & Recovery"),
        6 => tr(en, "Настройки", "Settings"),
        _ => tr(en, "Прозрачность и Помощь", "Transparency & Help"),
    }
}

const NAV_RU: [&str; NAV_COUNT] = [
    "Главная",
    "Игровой режим",
    "Оптимизации",
    "Ускорения и Очистка",
    "Библиотека игр",
    "Резервные копии и Восстановление",
    "Настройки",
    "Прозрачность и Помощь",
];
const NAV_EN: [&str; NAV_COUNT] = [
    "Home",
    "Game Mode",
    "Optimizations",
    "Boosts & Cleanup",
    "Game Library",
    "Backups & Recovery",
    "Settings",
    "Transparency & Help",
];
const NAV_ICONS: [&str; NAV_COUNT] = [">", ">>", "==", "*", "#", "+", "@", "?"];

// ---------- Состояние UI ----------
#[derive(Clone, Debug, PartialEq)]
enum Modal {
    None,
    ConfirmTweak(usize),
    GameSetup(usize),
    ConfirmDeleteGame(usize),
    ConfirmResetSettings,
    ConfirmRollback,
    ConfirmRecommended,
    ConfirmDefender,
    ConfirmDns(String),
    ConfirmDnsRestore,
    ConfirmRestoreSource,
    Notice { title: String, text: String, kind: u8 },
}

#[derive(Clone, Debug)]
struct Zone {
    rect: RECT,
    id: String,
}

#[derive(Clone)]
struct State {
    on: bool,
    clean_status: Option<String>,
    startup_screen: u8,
    page: usize,
    hover: String,
    zones: Vec<Zone>,
    max_scroll: i32,
    filter_cat: usize,
    search: String,
    search_focus: bool,
    opt_tab: usize,
    opt_scroll: i32,
    games_scroll: i32,
    modal: Modal,
    clean_sizes: Option<[u64; 6]>,
    clean_scanning: bool,
    clean_busy: Option<usize>,
    clean_total: Option<i64>,
    clean_extended: bool,
    net_report: Option<String>,
    net_testing: bool,
    preset_status: Option<String>,
    preset_busy: bool,
    custom: Vec<(String, String, Vec<String>)>,
    audit_export: Option<String>,
    copied_sha: bool,
    games: Vec<games::GameEntry>,
    games_loading: bool,
    games_status: Option<String>,
    running_game: Option<String>,
    live: metrics::Live,
    gpu_warn: u8,
    gpu_temp: f32,
    boost_note: Option<String>,
    backup_note: Option<String>,
    game_edit_excl: bool,
    game_edit_preset: u8,
    defender_excl: bool,
    dns_note: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            on: false,
            clean_status: None,
            startup_screen: 0,
            page: 0,
            hover: String::new(),
            zones: Vec::new(),
            max_scroll: 0,
            filter_cat: 0,
            search: String::new(),
            search_focus: false,
            opt_tab: 0,
            opt_scroll: 0,
            games_scroll: 0,
            modal: Modal::None,
            clean_sizes: None,
            clean_scanning: false,
            clean_busy: None,
            clean_total: None,
            clean_extended: false,
            net_report: None,
            net_testing: false,
            preset_status: None,
            preset_busy: false,
            custom: Vec::new(),
            audit_export: None,
            copied_sha: false,
            games: Vec::new(),
            games_loading: false,
            games_status: None,
            running_game: None,
            live: metrics::Live::default(),
            gpu_warn: 0,
            gpu_temp: 0.0,
            boost_note: None,
            backup_note: None,
            game_edit_excl: false,
            game_edit_preset: 0,
            defender_excl: false,
            dns_note: None,
        }
    }
}

struct Resources {
    hwnd_raw: usize,
    icon_on: HICON,
    icon_off: HICON,
    menu: HMENU,
}
unsafe impl Send for Resources {}

static RES: OnceLock<Mutex<Option<Resources>>> = OnceLock::new();
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static UI_ON: AtomicBool = AtomicBool::new(false);

fn res_slot() -> &'static Mutex<Option<Resources>> {
    RES.get_or_init(|| Mutex::new(None))
}

fn st_slot() -> &'static Mutex<State> {
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn hwnd_raw() -> usize {
    res_slot()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|r| r.hwnd_raw))
        .unwrap_or(0)
}

// ---------- Наушники / активное аудиоустройство ----------
fn battery_used_hours() -> Option<f64> {
    let txt = fs::read_to_string(BATTERY_STATE).ok()?;
    let epoch: i64 = txt.trim().parse().ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    if now < epoch {
        return None;
    }
    Some((now - epoch) as f64 / 3600.0)
}

fn battery_left_hours() -> Option<f64> {
    let cap = settings::get().headset_hours.clamp(5, 100) as f64;
    battery_used_hours().map(|u| (cap - u).max(0.0))
}

fn headset_kind_text(kind: headset::HeadsetKind, en: bool) -> &'static str {
    match kind {
        headset::HeadsetKind::Bluetooth => "Bluetooth",
        headset::HeadsetKind::Wireless24 => {
            if en {
                "2.4 GHz wireless"
            } else {
                "2.4 ГГц радиоканал"
            }
        }
        headset::HeadsetKind::Wired => {
            if en {
                "Wired headphones"
            } else {
                "Проводные наушники"
            }
        }
        headset::HeadsetKind::Speakers => {
            if en {
                "Speakers"
            } else {
                "Динамики"
            }
        }
        headset::HeadsetKind::Unknown => {
            if en {
                "Playback device"
            } else {
                "Устройство воспроизведения"
            }
        }
    }
}

fn battery_short(en: bool) -> String {
    let cfg = settings::get();
    if cfg.hide_headset_widget {
        return String::new();
    }
    let info = headset::snapshot();
    if !info.active || info.device_name.is_empty() {
        return String::new();
    }
    match info.kind {
        headset::HeadsetKind::Bluetooth => match info.battery_percent {
            Some(p) => format!("{}: {}%", info.device_name, p),
            None => format!("{}: Bluetooth", info.device_name),
        },
        headset::HeadsetKind::Wireless24 => match battery_left_hours() {
            Some(left) => {
                if en {
                    format!("{}: ~{:.0} h", info.device_name, left)
                } else {
                    format!("{}: ~{:.0} ч", info.device_name, left)
                }
            }
            None => format!(
                "{}: {}",
                info.device_name,
                tr(en, "таймер не сброшен", "timer not reset")
            ),
        },
        _ => info.device_name,
    }
}

fn battery_menu_label() -> String {
    let tr_en = settings::get().lang_en;
    let short = battery_short(tr_en);
    if short.is_empty() {
        tr(tr_en, "Наушники заряжены", "Headset charged").to_string()
    } else {
        format!("{} ({})", tr(tr_en, "Наушники заряжены", "Headset charged"), short)
    }
}

fn battery_timer_text(en: bool, cap: u32) -> String {
    match battery_left_hours() {
        Some(left) => {
            if left <= 0.0 {
                tr(en, "Заряд на исходе — пора зарядить", "Low battery — time to charge").to_string()
            } else if en {
                format!("~{:.0} h left of {} h", left, cap)
            } else {
                format!("~{:.0} ч из {} ч осталось", left, cap)
            }
        }
        None => tr(en, "Нажмите кнопку после зарядки", "Press the button after charging").to_string(),
    }
}

fn backup_count() -> usize {
    fs::read_dir(backup::BACKUPS_DIR)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.path()
                        .extension()
                        .map(|x| x.eq_ignore_ascii_case("reg"))
                        .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0)
}

// ---------- Фоновые события из потоков в UI ----------
enum AsyncMsg {
    NetDone(String),
    CleanScan { sizes: [u64; 6], extended: bool },
    ItemCleaned { idx: usize, freed: u64 },
    PresetProgress { done: usize, total: usize },
    PresetDone { done: usize, total: usize },
    AutoDetectDone(usize),
    Notice { title: String, text: String, kind: u8 },
    GameStarted(String),
    GameEnded(String),
    LaunchFailed(String),
    MinimizeForGame,
    RecommendedDone { tweaks: usize, sysops: usize, issues: Vec<String> },
    DefenderDone { on: bool, added: usize, removed: usize },
    DnsDone { ok: bool, text: String },
}

fn post_async(hwnd_raw: usize, msg: AsyncMsg) {
    if hwnd_raw == 0 {
        return;
    }
    let ptr = Box::into_raw(Box::new(msg));
    let ok = unsafe {
        PostMessageW(
            Some(HWND(hwnd_raw as *mut c_void)),
            WM_ASYNC,
            WPARAM(0),
            LPARAM(ptr as isize),
        )
    };
    if ok.is_err() {
        unsafe {
            let _ = Box::from_raw(ptr);
        }
    }
}

fn refresh_custom_presets(st: &mut State) {
    st.custom = tweaks::custom_presets();
}

fn notify_clean_scan() {
    let hwnd = hwnd_raw();
    if hwnd == 0 {
        return;
    }
    let extended = settings::get().clean_extended;
    let already = {
        let mut st = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        if st.clean_scanning {
            true
        } else {
            st.clean_scanning = true;
            st.clean_extended = extended;
            false
        }
    };
    if already {
        return;
    }
    thread::spawn(move || {
        let sizes = cleaner::scan(extended);
        post_async(hwnd, AsyncMsg::CleanScan { sizes, extended });
    });
}

fn notify_net_test() {
    let hwnd = hwnd_raw();
    if hwnd == 0 {
        return;
    }
    {
        let mut st = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        if st.net_testing {
            return;
        }
        st.net_testing = true;
        st.net_report = None;
    }
    unsafe {
        let _ = InvalidateRect(Some(HWND(hwnd as *mut c_void)), None, true);
    }
    thread::spawn(move || {
        let report = sysinfo::analyze_network(&crate::log);
        post_async(hwnd, AsyncMsg::NetDone(report));
    });
}

fn start_preset_apply(hwnd: usize, ids: Vec<String>, label: String) {
    if hwnd == 0 {
        return;
    }
    {
        let mut st = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        if st.preset_busy {
            return;
        }
        st.preset_busy = true;
        st.preset_status = Some(format!("{}: {}", label, tr(settings::get().lang_en, "Ожидание", "Pending")));
    }
    crate::log(&format!("Пресет '{}': запуск применения ({} пунктов)", label, ids.len()));
    thread::spawn(move || {
        let total = ids.len();
        let current = tweaks::enabled_ids();
        for cur in current {
            if !ids.iter().any(|i| i == &cur) {
                let _ = tweaks::set_enabled(&cur, false);
            }
        }
        let mut done = 0usize;
        for id in &ids {
            if !tweaks::is_enabled(id) {
                let _ = tweaks::set_enabled(id, true);
            }
            done += 1;
            post_async(hwnd, AsyncMsg::PresetProgress { done, total });
            thread::sleep(Duration::from_millis(60));
        }
        post_async(hwnd, AsyncMsg::PresetDone { done, total });
    });
}

fn start_item_clean(hwnd: usize, idx: usize) {
    if hwnd == 0 || idx >= CLEAN_COUNT {
        return;
    }
    let extended = settings::get().clean_extended;
    {
        let mut st = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        if st.clean_busy.is_some() {
            return;
        }
        st.clean_busy = Some(idx);
    }
    crate::log(&format!("Очистка категории #{} ({})", idx + 1, if extended { "расширенная" } else { "простая" }));
    thread::spawn(move || {
        let freed = cleaner::clean_item(idx, extended, &crate::log);
        post_async(hwnd, AsyncMsg::ItemCleaned { idx, freed });
    });
}

fn start_game_launch(hwnd: usize, idx: usize) {
    if hwnd == 0 {
        return;
    }
    let entries = games::list();
    let Some(entry) = entries.get(idx).cloned() else {
        return;
    };
    let minimize = settings::get().minimize_on_game;
    {
        let mut st = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        if st.running_game.is_some() {
            return;
        }
        st.running_game = Some(entry.name());
        st.games_status = Some(format!(
            "{}: {}",
            tr(settings::get().lang_en, "Запуск", "Launching"),
            entry.name()
        ));
    }
    crate::log(&format!("UI: запуск игры {}", entry.path));
    thread::spawn(move || {
        let Some(launched) = games::launch(idx) else {
            post_async(hwnd, AsyncMsg::LaunchFailed(entry.name()));
            return;
        };
        post_command(hwnd, IpcCommand::On);
        let mut waited = 0u32;
        while !UI_ON.load(Ordering::Relaxed) && waited < 80 {
            thread::sleep(Duration::from_millis(100));
            waited += 1;
        }
        if entry.exclude_cpu0 {
            crate::apply_game_affinity(launched.pid, true);
        }
        let preset_ids: Vec<String> = match entry.preset {
            1 => tweaks::preset_light().into_iter().map(|s| s.to_string()).collect(),
            2 => tweaks::preset_powerful().into_iter().map(|s| s.to_string()).collect(),
            _ => Vec::new(),
        };
        let mut added: Vec<String> = Vec::new();
        for id in &preset_ids {
            if !tweaks::is_enabled(id) {
                let _ = tweaks::set_enabled(id, true);
                added.push(id.clone());
            }
        }
        post_async(hwnd, AsyncMsg::GameStarted(entry.name()));
        if minimize {
            post_async(hwnd, AsyncMsg::MinimizeForGame);
        }
        unsafe {
            let h = HANDLE(launched.handle as *mut c_void);
            let _ = WaitForSingleObject(h, u32::MAX);
            let _ = CloseHandle(h);
        }
        for id in added.iter().rev() {
            let _ = tweaks::set_enabled(id, false);
        }
        post_command(hwnd, IpcCommand::AutoOff);
        post_async(hwnd, AsyncMsg::GameEnded(entry.name()));
    });
}

// ---------- Шрифты и рисование ----------
use windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT;

fn make_font(px: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Segoe UI"),
        )
    }
}

struct Fonts {
    tiny: HFONT,
    small: HFONT,
    base: HFONT,
    med: HFONT,
    semi: HFONT,
    bold: HFONT,
    h2: HFONT,
    h1: HFONT,
    big: HFONT,
}

impl Fonts {
    fn new() -> Self {
        Self {
            tiny: make_font(11, 400),
            small: make_font(12, 400),
            base: make_font(13, 400),
            med: make_font(13, 600),
            semi: make_font(15, 600),
            bold: make_font(17, 700),
            h2: make_font(21, 700),
            h1: make_font(29, 700),
            big: make_font(34, 700),
        }
    }

    fn destroy(&self) {
        for f in [
            &self.tiny,
            &self.small,
            &self.base,
            &self.med,
            &self.semi,
            &self.bold,
            &self.h2,
            &self.h1,
            &self.big,
        ] {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(f.0));
            }
        }
    }
}

struct PaintCtx<'a> {
    hdc: HDC,
    fonts: &'a Fonts,
    hover: String,
    zones: Vec<Zone>,
    clip: Option<RECT>,
    max_scroll: i32,
}

impl<'a> PaintCtx<'a> {
    fn new(hdc: HDC, fonts: &'a Fonts, hover: String) -> Self {
        Self {
            hdc,
            fonts,
            hover,
            zones: Vec::new(),
            clip: None,
            max_scroll: 0,
        }
    }

    fn fill(&self, r: &RECT, color: COLORREF) {
        unsafe {
            let brush = CreateSolidBrush(color);
            let _ = FillRect(self.hdc, r, HBRUSH(brush.0));
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    }

    fn frame(&self, r: &RECT, color: COLORREF) {
        self.fill(&rect(r.left, r.top, r.right, r.top + 1), color);
        self.fill(&rect(r.left, r.bottom - 1, r.right, r.bottom), color);
        self.fill(&rect(r.left, r.top, r.left + 1, r.bottom), color);
        self.fill(&rect(r.right - 1, r.top, r.right, r.bottom), color);
    }

    /// Скруглённая панель: заливка + тонкая рамка.
    fn round(&self, r: RECT, radius: i32, bg: COLORREF, border: COLORREF) {
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        unsafe {
            let brush = CreateSolidBrush(bg);
            let pen = CreatePen(PS_SOLID, 1, border);
            let old_b = SelectObject(self.hdc, HGDIOBJ(brush.0));
            let old_p = SelectObject(self.hdc, HGDIOBJ(pen.0));
            let _ = RoundRect(self.hdc, r.left, r.top, r.right, r.bottom, radius, radius);
            let _ = SelectObject(self.hdc, old_b);
            let _ = SelectObject(self.hdc, old_p);
            let _ = DeleteObject(HGDIOBJ(brush.0));
            let _ = DeleteObject(HGDIOBJ(pen.0));
        }
    }

    fn circle(&self, cx: i32, cy: i32, rad: i32, color: COLORREF) {
        unsafe {
            let brush = CreateSolidBrush(color);
            let null = GetStockObject(NULL_BRUSH);
            let old_b = SelectObject(self.hdc, HGDIOBJ(brush.0));
            let old_p = SelectObject(self.hdc, null);
            let _ = Ellipse(self.hdc, cx - rad, cy - rad, cx + rad, cy + rad);
            let _ = SelectObject(self.hdc, old_b);
            let _ = SelectObject(self.hdc, old_p);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    }

    fn raw_text(&self, r: RECT, s: &str, font: HFONT, color: COLORREF, flags: u32) {
        if s.is_empty() {
            return;
        }
        let mut buf = wide(s);
        let mut rc = r;
        unsafe {
            let old = SelectObject(self.hdc, HGDIOBJ(font.0));
            let _ = SetBkMode(self.hdc, TRANSPARENT);
            let _ = SetTextColor(self.hdc, color);
            let _ = DrawTextW(self.hdc, &mut buf, &mut rc, DRAW_TEXT_FORMAT(flags));
            let _ = SelectObject(self.hdc, old);
        }
    }

    fn single_flags(&self, align: u32) -> u32 {
        align | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0
    }

    fn text_l(&self, r: RECT, s: &str, font: HFONT, color: COLORREF) {
        self.raw_text(r, s, font, color, self.single_flags(DT_LEFT.0));
    }

    fn text_c(&self, r: RECT, s: &str, font: HFONT, color: COLORREF) {
        self.raw_text(r, s, font, color, self.single_flags(DT_CENTER.0));
    }

    fn text_r(&self, r: RECT, s: &str, font: HFONT, color: COLORREF) {
        self.raw_text(r, s, font, color, self.single_flags(DT_RIGHT.0));
    }

    /// Многострочный текст с переносами (верхняя привязка).
    fn wrap(&self, r: RECT, s: &str, font: HFONT, color: COLORREF) {
        let flags = DT_LEFT.0 | DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_EDITCONTROL.0;
        self.raw_text(r, s, font, color, flags);
    }

    fn wrap_center(&self, r: RECT, s: &str, font: HFONT, color: COLORREF) {
        let flags = DT_CENTER.0 | DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_EDITCONTROL.0;
        self.raw_text(r, s, font, color, flags);
    }

    fn is_hover(&self, id: &str) -> bool {
        !self.hover.is_empty() && self.hover == id
    }

    fn zone(&mut self, r: RECT, id: &str) {
        let zr = match self.clip {
            Some(c) => match intersect(r, c) {
                Some(v) => v,
                None => return,
            },
            None => r,
        };
        if zr.right > zr.left && zr.bottom > zr.top {
            self.zones.push(Zone { rect: zr, id: id.to_string() });
        }
    }

    fn push_clip(&mut self, r: RECT) -> i32 {
        let saved = unsafe { SaveDC(self.hdc) };
        unsafe {
            let _ = IntersectClipRect(self.hdc, r.left, r.top, r.right, r.bottom);
        }
        self.clip = Some(r);
        saved
    }

    fn pop_clip(&mut self, saved: i32) {
        unsafe {
            let _ = RestoreDC(self.hdc, saved);
        }
        self.clip = None;
    }

    /// Кнопка с hover-подсветкой и регистрацией зоны.
    fn button(&mut self, r: RECT, label: &str, font: HFONT, kind: &str, id: &str) {
        let (fill, text, border) = match kind {
            "primary" => (VIOLET, WHITE, lighten(VIOLET, 0.22)),
            "accent" => (CYAN, DARK_TEXT, CYAN),
            "ghost" => (CARD2, WHITE, BORDER2),
            "danger" => (rgb(64, 24, 42), WHITE, ROSE),
            "soft" => (CARD3, WHITE, VIOLET),
            "rose" => (rgb(58, 28, 58), WHITE, ROSE),
            "green" => (rgb(24, 64, 48), WHITE, GREEN),
            _ => (CARD2, WHITE, BORDER),
        };
        let hov = self.is_hover(id);
        let bg = if hov { lighten(fill, 0.16) } else { fill };
        let bd = if hov { lighten(border, 0.25) } else { border };
        let rad = (r.bottom - r.top).min(22).max(6);
        self.round(r, rad, bg, bd);
        let tc = if hov && kind == "accent" { DARK_TEXT } else { text };
        self.text_c(r, label, font, tc);
        self.zone(r, id);
    }

    /// Тумблер 44x24 в точке (x, y).
    fn toggle(&mut self, x: i32, y: i32, on: bool, id: &str) {
        let r = rect(x, y, x + 44, y + 24);
        let hov = self.is_hover(id);
        let track = if on {
            if hov { lighten(CYAN, 0.18) } else { CYAN }
        } else if hov {
            rgb(84, 78, 122)
        } else {
            rgb(58, 54, 88)
        };
        self.round(r, 22, track, track);
        let cx = if on { x + 32 } else { x + 12 };
        self.circle(cx, y + 12, 8, if on { DARK_TEXT } else { WHITE });
        self.zone(r, id);
    }

    /// Маленькая цветная плашка-чип (без регистрации зоны).
    fn chip(&self, r: RECT, label: &str, font: HFONT, fill: COLORREF, text: COLORREF) {
        self.round(r, (r.bottom - r.top).min(18), fill, fill);
        self.text_c(r, label, font, text);
    }

    fn progress(&self, x: i32, y: i32, w: i32, h: i32, pct: f32, color: COLORREF) {
        let p = pct.clamp(0.0, 100.0) / 100.0;
        let track = rect(x, y, x + w, y + h);
        let track_bg = if self.is_hover("__never__") { CARD2 } else { rgb(35, 32, 68) };
        self.round(track, h, track_bg, track_bg);
        let fw = ((w - 2) as f32 * p).round() as i32;
        if fw >= 4 {
            let fr = rect(x + 1, y + 1, x + 1 + fw, y + h - 1);
            let fc = match color {
                CYAN => CYAN,
                VIOLET => VIOLET,
                ROSE => ROSE,
                ORANGE => ORANGE,
                GREEN => GREEN,
                _ => CYAN,
            };
            self.round(fr, h, fc, fc);
        }
    }

    fn art(&self, r: RECT, idx: usize) {
        let _ = gdiplus::draw_cover(self.hdc, r, ART_PATHS[idx % ART_PATHS.len()]);
        self.frame(&r, BORDER2);
    }

    fn card(&self, r: RECT, active: bool) {
        let (bg, bd) = if active { (CARD2, VIOLET) } else { (CARD, BORDER) };
        self.round(r, 12, bg, bd);
    }
}

// ---------- Каркас отрисовки ----------
fn paint_ui(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(hwnd, &mut ps);
        if screen.is_invalid() {
            return;
        }
        let mut client = rect(0, 0, CLIENT_W, CLIENT_H);
        let _ = GetClientRect(hwnd, &mut client);
        let cw = client.right.max(CLIENT_W);
        let ch = client.bottom.max(CLIENT_H);

        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, cw, ch);
        let use_mem = !mem.is_invalid() && !bmp.0.is_null();
        let (hdc, old_bmp) = if use_mem {
            (mem, Some(SelectObject(mem, HGDIOBJ(bmp.0))))
        } else {
            (screen, None)
        };

        let fonts = Fonts::new();
        let cfg = settings::get();
        let st = st_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
        let info = sysinfo::detect();
        let mut ctx = PaintCtx::new(hdc, &fonts, st.hover.clone());
        ctx.fill(&rect(0, 0, cw, ch), BG);

        if st.startup_screen <= STARTUP_LOCKED_MAX {
            paint_startup(&mut ctx, &st, &cfg);
        } else {
            paint_sidebar(&mut ctx, &st, &cfg);
            paint_header(&mut ctx, &st, &cfg);
            match st.page {
                0 => paint_home(&mut ctx, &st, &cfg, &info),
                1 => paint_game_mode(&mut ctx, &st, &cfg),
                2 => paint_optimizations(&mut ctx, &st, &cfg),
                3 => paint_cleanup(&mut ctx, &st, &cfg),
                4 => paint_library(&mut ctx, &st, &cfg),
                5 => paint_backup(&mut ctx, &st, &cfg),
                6 => paint_settings(&mut ctx, &st, &cfg, &info),
                _ => paint_help(&mut ctx, &st, &cfg),
            }
            if st.modal != Modal::None {
                ctx.zones.clear();
                ctx.clip = None;
                paint_modal(&mut ctx, &st, &cfg);
            }
        }

        if use_mem {
            let _ = BitBlt(screen, 0, 0, cw, ch, Some(mem), 0, 0, SRCCOPY);
            if let Some(old) = old_bmp {
                let _ = SelectObject(mem, old);
            }
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
        }
        let new_zones = std::mem::take(&mut ctx.zones);
        let new_max = ctx.max_scroll;
        drop(ctx);
        fonts.destroy();
        let _ = EndPaint(hwnd, &ps);

        let mut guard = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        guard.zones = new_zones;
        guard.max_scroll = new_max;
        if !guard.hover.is_empty() && !guard.zones.iter().any(|z| z.id == guard.hover) {
            guard.hover.clear();
        }
    }
}

fn paint_sidebar(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    ctx.fill(&rect(0, 0, SIDE_W, CLIENT_H), SIDE);
    ctx.fill(&rect(SIDE_W - 1, 0, SIDE_W, CLIENT_H), BORDER);

    // Встроенный аниме-арт в верхнем баннере (один из трёх PNG через GDI+).
    let art = rect(14, 14, 258, 164);
    ctx.art(art, cfg.art_index);
    let _ = gdiplus::overlay(ctx.hdc, rect(14, 116, 258, 164), 0xA0090A16);
    let art_name = if en {
        ART_NAMES[cfg.art_index % 3].1
    } else {
        ART_NAMES[cfg.art_index % 3].0
    };
    ctx.text_l(rect(24, 124, 160, 156), &format!("ART: {}", art_name), ctx.fonts.tiny, WHITE);
    let ab = rect(154, 128, 250, 154);
    ctx.button(ab, tr(en, "Сменить арт", "Change art"), ctx.fonts.tiny, "ghost", "art_next");

    ctx.text_l(rect(16, 170, 258, 200), "GAME MODE", ctx.fonts.h2, WHITE);
    ctx.text_r(rect(160, 177, 258, 200), "GAMEMODE", ctx.fonts.med, CYAN);
    ctx.text_l(rect(16, 198, 258, 220), tr(en, "Dark Anime • by Suslik", "Dark Anime • by Suslik"), ctx.fonts.tiny, ROSE);

    for i in 0..NAV_COUNT {
        let r = rect(12, 224 + i as i32 * 52, 260, 271 + i as i32 * 52);
        let id = format!("nav:{}", i);
        let active = st.page == i;
        let hov = ctx.is_hover(&id);
        let bg = if active {
            rgb(34, 26, 66)
        } else if hov {
            CARD2
        } else {
            SIDE
        };
        let bd = if active {
            VIOLET
        } else if hov {
            BORDER2
        } else {
            rgb(30, 27, 56)
        };
        ctx.round(r, 10, bg, bd);
        if active {
            ctx.fill(&rect(r.left, r.top + 10, r.left + 4, r.bottom - 10), CYAN);
        }
        let icon_r = rect(r.left + 10, r.top + 12, r.left + 32, r.top + 35);
        ctx.round(icon_r, 7, if active { VIOLET } else { CARD3 }, if active { VIOLET } else { BORDER });
        ctx.text_c(icon_r, NAV_ICONS[i], ctx.fonts.tiny, if active { WHITE } else { MUTED });
        let col = if active { CYAN } else if hov { WHITE } else { MUTED };
        let lr = rect(r.left + 42, r.top + 4, r.right - 8, r.bottom - 4);
        let long_ru = i == 5 && !en;
        if long_ru {
            ctx.text_l(rect(lr.left, r.top + 5, lr.right, r.top + 23), "Резервные копии", ctx.fonts.small, col);
            ctx.text_l(rect(lr.left, r.top + 22, lr.right, r.top + 41), "и Восстановление", ctx.fonts.small, col);
        } else {
            let label = if en { NAV_EN[i] } else { NAV_RU[i] };
            ctx.text_l(lr, label, ctx.fonts.med, col);
        }
        ctx.zone(r, &id);
    }

    // Статус внизу сайдбара.
    let dot_c = if st.on { CYAN } else { ROSE };
    ctx.circle(26, 660, 5, dot_c);
    let status = if st.on {
        tr(en, "GameMode: ВКЛ", "GameMode: ON")
    } else {
        tr(en, "GameMode: ВЫКЛ", "GameMode: OFF")
    };
    ctx.text_l(rect(40, 646, 262, 674), status, ctx.fonts.med, dot_c);
    ctx.text_l(rect(16, 686, 262, 706), tr(en, "Разработчик: Suslik", "Developer: Suslik"), ctx.fonts.small, ROSE);
    ctx.text_l(
        rect(16, 708, 262, 728),
        tr(en, "Бесплатно • без рекламы и подписок", "Free • no ads or subscriptions"),
        ctx.fonts.tiny,
        DIM,
    );
}

fn paint_header(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    ctx.fill(&rect(SIDE_W, 0, CLIENT_W, 64), TOP);
    ctx.fill(&rect(SIDE_W, 64, CLIENT_W, 65), BORDER);
    ctx.fill(&rect(SIDE_W, 0, SIDE_W + 3, 64), VIOLET);
    ctx.text_l(rect(CX, 10, CX + 520, 56), page_title(st.page, en), ctx.fonts.h2, WHITE);

    // Статус очистки или предупреждение о перегреве GPU.
    if st.gpu_warn > 0 {
        let text = if st.gpu_warn >= 2 {
            format!("GPU {:.0}°C: GameMode выключен!", st.gpu_temp)
        } else if en {
            format!("GPU {:.0}°C: overheat warning (>85°C)", st.gpu_temp)
        } else {
            format!("GPU {:.0}°C: перегрев (>85°C)!", st.gpu_temp)
        };
        ctx.text_r(rect(640, 18, 946, 48), &text, ctx.fonts.med, RED);
    } else if let Some(s) = &st.clean_status {
        ctx.text_r(rect(640, 18, 946, 48), s, ctx.fonts.small, CYAN);
    }

    let r = rect(960, 15, 1132, 49);
    let hov = ctx.is_hover("hdr_toggle");
    let (bg, bd, fg) = if st.on {
        (
            if hov { lighten(CYAN, 0.18) } else { CYAN },
            lighten(CYAN, 0.25),
            DARK_TEXT,
        )
    } else if hov {
        (rgb(76, 36, 72), ROSE, WHITE)
    } else {
        (rgb(54, 28, 58), ROSE, WHITE)
    };
    ctx.round(r, 17, bg, bd);
    let label = if st.on {
        tr(en, "GAME MODE: ВКЛ", "GAME MODE: ON")
    } else {
        tr(en, "GAME MODE: ВЫКЛ", "GAME MODE: OFF")
    };
    ctx.text_c(r, label, ctx.fonts.med, fg);
    ctx.zone(r, "hdr_toggle");
}

// ---------- Стартовые экраны защиты ----------
fn paint_startup(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let screen = st.startup_screen;
    ctx.fill(&rect(0, 0, CLIENT_W, CLIENT_H), BG);

    // Правый арт-баннер с мягким затемнением.
    let art_r = rect(740, 0, CLIENT_W, CLIENT_H);
    let _ = gdiplus::draw_cover(ctx.hdc, art_r, ART_PATHS[cfg.art_index % 3]);
    let _ = gdiplus::overlay(ctx.hdc, art_r, 0x99110E22);
    ctx.fill(&rect(738, 0, 742, CLIENT_H), VIOLET);
    ctx.fill(&rect(0, 0, 8, CLIENT_H), VIOLET);
    ctx.fill(&rect(0, 0, CLIENT_W, 4), ROSE);
    ctx.text_l(rect(40, 34, 640, 72), tr(en, "GAME MODE // ЗАЩИТА", "GAME MODE // PROTECTION"), ctx.fonts.bold, WHITE);
    ctx.text_r(rect(760, 34, 1128, 72), tr(en, "Разработчик: Suslik", "Developer: Suslik"), ctx.fonts.med, ROSE);

    let disc = backup::DISCLAIMER.trim_start_matches('💬').trim_start();
    let disc_card = rect(64, 252, 700, 426);
    let draw_disc = |ctx: &mut PaintCtx, r: RECT| {
        ctx.round(r, 14, CARD, VIOLET);
        ctx.wrap(
            rect(r.left + 16, r.top + 12, r.right - 16, r.bottom - 10),
            disc,
            ctx.fonts.small,
            MUTED,
        );
    };

    match screen {
        0 => {
            ctx.text_l(rect(64, 104, 700, 152), tr(en, "ВНИМАНИЕ!", "ATTENTION!"), ctx.fonts.h1, ORANGE);
            ctx.wrap(
                rect(64, 162, 700, 238),
                tr(
                    en,
                    "Перед началом работы обязательно сделайте бэкап системы и реестра, чтобы при необходимости вернуть стабильную работу Windows. Будьте осторожны!",
                    "Before you start, be sure to back up the system and registry so you can restore a stable Windows if needed. Stay careful!",
                ),
                ctx.fonts.semi,
                WHITE,
            );
            draw_disc(ctx, disc_card);
            let b1 = rect(64, 450, 700, 506);
            ctx.button(b1, tr(en, "Сделать бэкап сейчас", "Create backup now"), ctx.fonts.bold, "primary", "st_backup");
            let b2 = rect(64, 520, 700, 568);
            ctx.button(
                b2,
                tr(
                    en,
                    "Страшно делать бэкап? Лучшие программы для полного образа Windows",
                    "Afraid of backups? Best free full-disk image tools",
                ),
                ctx.fonts.med,
                "accent",
                "st_progs",
            );
            let b3 = rect(64, 582, 260, 628);
            ctx.button(b3, tr(en, "Отмена", "Cancel"), ctx.fonts.med, "ghost", "st_cancel");
            ctx.text_l(
                rect(280, 582, 700, 628),
                tr(en, "Без бэкапа настройки заблокированы.", "Settings stay locked without a backup."),
                ctx.fonts.small,
                MUTED,
            );
        }
        1 => {
            ctx.text_l(
                rect(64, 100, 700, 140),
                tr(en, "Программы для полного образа Windows", "Full Windows image tools"),
                ctx.fonts.h2,
                CYAN,
            );
            ctx.text_l(
                rect(64, 142, 700, 166),
                tr(en, "Проверенные бесплатные решения (официальные сайты):", "Trusted free tools (official websites):"),
                ctx.fonts.small,
                MUTED,
            );
            for (i, (name, _)) in backup::BACKUP_PROGRAMS.iter().enumerate() {
                let r = rect(64, 178 + i as i32 * 66, 700, 236 + i as i32 * 66);
                let id = format!("st_prog:{}", i);
                let hov = ctx.is_hover(&id);
                ctx.round(r, 12, if hov { CARD3 } else { CARD2 }, if hov { CYAN } else { VIOLET });
                ctx.text_l(rect(r.left + 18, r.top, r.right - 130, r.bottom), name, ctx.fonts.semi, WHITE);
                ctx.text_r(rect(r.right - 130, r.top, r.right - 16, r.bottom), tr(en, "ОТКРЫТЬ >", "OPEN >"), ctx.fonts.small, CYAN);
                ctx.zone(r, &id);
            }
            draw_disc(ctx, rect(64, 452, 700, 610));
            let b1 = rect(64, 628, 260, 674);
            ctx.button(b1, tr(en, "Назад", "Back"), ctx.fonts.med, "ghost", "st_back");
            let b2 = rect(276, 628, 700, 674);
            ctx.button(b2, tr(en, "Закрыть без бэкапа", "Close without backup"), ctx.fonts.med, "danger", "st_quit");
        }
        _ => {
            ctx.text_l(rect(64, 98, 700, 150), tr(en, "Умница!", "Well done!"), ctx.fonts.h1, CYAN);
            ctx.text_l(
                rect(64, 156, 700, 194),
                tr(en, "Бэкап от Suslik создан!", "Suslik's backup has been created!"),
                ctx.fonts.bold,
                WHITE,
            );
            ctx.wrap(
                rect(64, 200, 700, 254),
                tr(
                    en,
                    "Реестр экспортирован в папку Backups, создана Точка восстановления Windows. Теперь настройки открыты.",
                    "The registry was exported to Backups and a Windows System Restore point was created. Settings are now unlocked.",
                ),
                ctx.fonts.base,
                WHITE,
            );
            draw_disc(ctx, rect(64, 266, 700, 462));
            ctx.wrap(
                rect(64, 476, 700, 560),
                tr(
                    en,
                    "Также рекомендую бесплатные программы для полного образа диска: Hasleo Backup Suite Free, Veeam Agent Free, EaseUS Todo Backup Free, Rescuezilla.",
                    "Also recommended free full-disk image tools: Hasleo Backup Suite Free, Veeam Agent Free, EaseUS Todo Backup Free, Rescuezilla.",
                ),
                ctx.fonts.base,
                WHITE,
            );
            let b = rect(64, 586, 700, 646);
            ctx.button(b, tr(en, "Продолжить в GameMode", "Continue to GameMode"), ctx.fonts.bold, "primary", "st_continue");
        }
    }

    ctx.text_r(
        rect(780, 690, 1130, 720),
        tr(en, "GAMEMODE • Dark Anime UI • 100% free", "GAMEMODE • Dark Anime UI • 100% free"),
        ctx.fonts.small,
        WHITE,
    );
}

// ---------- Модальные окна ----------
fn centered(w: i32, h: i32) -> RECT {
    let x = (CLIENT_W - w) / 2;
    let y = (CLIENT_H - h) / 2;
    rect(x, y, x + w, y + h)
}

fn modal_buttons(ctx: &mut PaintCtx, panel: RECT, ok_label: &str, ok_kind: &str, cancel: bool, en: bool) {
    let y2 = panel.bottom - 62;
    let y1 = y2 - 32;
    let ok = if cancel {
        rect(panel.right - 246, y1, panel.right - 28, y2)
    } else {
        rect(panel.right - 246, y1, panel.right - 28, y2)
    };
    if cancel {
        let c = rect(panel.right - 446, y1, panel.right - 258, y2);
        ctx.button(c, tr(en, "Отмена", "Cancel"), ctx.fonts.med, "ghost", "modal_cancel");
    }
    ctx.button(ok, ok_label, ctx.fonts.med, ok_kind, "modal_ok");
}

fn paint_modal(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let _ = gdiplus::overlay(ctx.hdc, rect(0, 0, CLIENT_W, CLIENT_H), 0xC80A0916);

    match &st.modal {
        Modal::None => {}
        Modal::Notice { title, text, kind } => {
            let (border, tcolor) = if *kind >= 1 { (ORANGE, ORANGE) } else { (CYAN, CYAN) };
            let panel = centered(640, 330);
            ctx.round(panel, 18, CARD2, border);
            ctx.fill(&rect(panel.left + 24, panel.top + 18, panel.left + 30, panel.top + 54), border);
            ctx.text_l(rect(panel.left + 44, panel.top + 16, panel.right - 28, panel.top + 56), title, ctx.fonts.h2, tcolor);
            ctx.wrap(
                rect(panel.left + 30, panel.top + 76, panel.right - 30, panel.bottom - 82),
                text,
                ctx.fonts.base,
                WHITE,
            );
            let ok = rect(panel.right - 220, panel.bottom - 60, panel.right - 28, panel.bottom - 24);
            ctx.button(ok, tr(en, "Понятно", "Got it"), ctx.fonts.med, "primary", "modal_ok");
        }
        Modal::ConfirmTweak(idx) => {
            let Some(def) = tweaks::TWEAKS.get(*idx) else {
                return;
            };
            let title_ru = def.title_ru;
            let title_en = def.title_en;
            let level = def.level;
            if level >= 4 {
                let panel = centered(680, 470);
                ctx.round(panel, 18, rgb(42, 22, 30), ORANGE);
                let _ = gdiplus::overlay(ctx.hdc, rect(panel.left + 2, panel.top + 2, panel.right - 2, panel.top + 86), 0x552A1018);
                ctx.fill(&rect(panel.left + 2, panel.top + 2, panel.right - 2, panel.top + 86), rgb(78, 32, 24));
                ctx.fill(&rect(panel.left + 2, panel.top + 86, panel.right - 2, panel.top + 89), ORANGE);
                ctx.text_l(
                    rect(panel.left + 26, panel.top + 12, panel.right - 26, panel.top + 46),
                    tr(en, "УРОВЕНЬ 4 — РАСШИРЕННЫЕ / ЭКСПЕРИМЕНТАЛЬНЫЕ", "LEVEL 4 — EXTENDED / EXPERIMENTAL"),
                    ctx.fonts.bold,
                    ORANGE,
                );
                ctx.text_l(
                    rect(panel.left + 26, panel.top + 46, panel.right - 26, panel.top + 78),
                    tr(en, "ВНИМАНИЕ! Только для опытных пользователей", "WARNING! For experienced users only"),
                    ctx.fonts.med,
                    YELLOW,
                );
                ctx.text_l(
                    rect(panel.left + 28, panel.top + 104, panel.right - 28, panel.top + 136),
                    tr(en, "Готовы продолжить?", "Ready to continue?"),
                    ctx.fonts.h2,
                    WHITE,
                );
                let body = if def.id == "l4_uac" {
                    tr(
                        en,
                        "Памятка по UAC: отключать контроль учётных записей или менять его политику автоматически запрещено правилами Suslik. Пункт только сохраняет вашу настройку и открывает безопасную инструкцию: Параметры → Конфиденциальность и защита → Безопасность Windows → Контроль учётных записей. Рекомендуется режим уведомлений без затемнения экрана.",
                        "UAC memo: disabling User Account Control or changing its policy is forbidden by Suslik's safety rules. This item only stores your preference and shows safe guidance: Settings → Privacy & security → Windows Security → User Account Control. The recommended choice is notifications without screen dimming.",
                    )
                } else {
                    tr(
                        en,
                        "Памятка по Защитнику Windows: отключать антивирус, службы безопасности или вмешиваться в Defender автоматически запрещено. Пункт только сохраняет настройку и открывает безопасную инструкцию: Безопасность Windows → Защита от вирусов и угроз → Исключения. Добавляйте только папки своих игр и вручную.",
                        "Windows Defender memo: disabling antivirus/security services or modifying Defender is forbidden. This item only stores a preference and shows safe guidance: Windows Security → Virus & threat protection → Exclusions. Add only your game folders manually.",
                    )
                };
                ctx.wrap(
                    rect(panel.left + 28, panel.top + 148, panel.right - 28, panel.bottom - 154),
                    body,
                    ctx.fonts.base,
                    WHITE,
                );
                ctx.round(rect(panel.left + 28, panel.bottom - 142, panel.right - 28, panel.bottom - 100), 10, rgb(64, 34, 22), ORANGE);
                ctx.text_l(
                    rect(panel.left + 42, panel.bottom - 142, panel.right - 42, panel.bottom - 100),
                    tr(en, "Пункт не меняет систему автоматически — только памятка.", "This item makes no automatic system changes — memo only."),
                    ctx.fonts.small,
                    YELLOW,
                );
                modal_buttons(ctx, panel, tr(en, "Готовы продолжить?", "Ready to continue?"), "danger", true, en);
            } else {
                let panel = centered(640, 370);
                ctx.round(panel, 18, CARD2, ORANGE);
                ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), ORANGE);
                ctx.text_l(
                    rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                    tr(en, "Готовы продолжить?", "Ready to continue?"),
                    ctx.fonts.h2,
                    ORANGE,
                );
                ctx.text_l(
                    rect(panel.left + 30, panel.top + 74, panel.right - 30, panel.top + 102),
                    tr(en, "УРОВЕНЬ 3 — ПРОДВИНУТЫЙ", "LEVEL 3 — ADVANCED"),
                    ctx.fonts.small,
                    YELLOW,
                );
                ctx.text_l(
                    rect(panel.left + 30, panel.top + 106, panel.right - 30, panel.top + 138),
                    tr(en, title_ru, title_en),
                    ctx.fonts.semi,
                    WHITE,
                );
                let body = tr(
                    en,
                    "Вы включаете продвинутую оптимизацию. Прежние значения сохраняются в State\\tweaks_state.txt и автоматически откатываются при выключении пункта или полном откате. Продолжайте только если понимаете, что делаете.",
                    "You are enabling an advanced optimization. Previous values are saved to State\\tweaks_state.txt and are rolled back when you disable it or run a full rollback. Continue only if you understand what you are doing.",
                );
                ctx.wrap(
                    rect(panel.left + 30, panel.top + 150, panel.right - 30, panel.bottom - 114),
                    body,
                    ctx.fonts.base,
                    MUTED,
                );
                modal_buttons(ctx, panel, tr(en, "Готовы продолжить?", "Ready to continue?"), "primary", true, en);
            }
        }
        Modal::GameSetup(idx) => {
            let entry = st.games.get(*idx);
            let name = entry.map(|g| g.name()).unwrap_or_else(|| "—".to_string());
            let panel = centered(640, 440);
            ctx.round(panel, 18, CARD2, VIOLET);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), VIOLET);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Настройка игры", "Game setup"),
                ctx.fonts.h2,
                WHITE,
            );
            ctx.text_l(
                rect(panel.left + 30, panel.top + 66, panel.right - 30, panel.top + 90),
                &name,
                ctx.fonts.med,
                CYAN,
            );
            let row = rect(panel.left + 28, panel.top + 102, panel.right - 28, panel.top + 160);
            ctx.round(row, 12, CARD, BORDER);
            ctx.text_l(
                rect(row.left + 16, row.top + 8, row.right - 70, row.top + 36),
                tr(en, "Отключить CPU 0", "Exclude CPU 0"),
                ctx.fonts.semi,
                WHITE,
            );
            ctx.text_l(
                rect(row.left + 16, row.top + 32, row.right - 70, row.bottom - 4),
                tr(en, "Игра не будет использовать первое ядро процессора", "The game will not use the first CPU core"),
                ctx.fonts.small,
                MUTED,
            );
            ctx.toggle(row.right - 62, row.top + 17, st.game_edit_excl, "game_excl");
            ctx.zone(row, "game_excl");

            ctx.text_l(
                rect(panel.left + 30, panel.top + 178, panel.right - 30, panel.top + 204),
                tr(en, "Пресет оптимизаций для игры", "Optimization preset for this game"),
                ctx.fonts.med,
                WHITE,
            );
            let labels = if en {
                ["Auto", "Light", "Powerful"]
            } else {
                ["Авто", "Лёгкий", "Мощный"]
            };
            for i in 0..3usize {
                let r = rect(panel.left + 28 + i as i32 * 196, panel.top + 212, panel.left + 28 + i as i32 * 196 + 184, panel.top + 254);
                let id = format!("game_preset:{}", i);
                let kind = if st.game_edit_preset as usize == i { "primary" } else { "ghost" };
                ctx.button(r, labels[i], ctx.fonts.med, kind, &id);
            }
            ctx.wrap(
                rect(panel.left + 30, panel.top + 268, panel.right - 30, panel.top + 326),
                tr(
                    en,
                    "При запуске игры GameMode включится автоматически, применит выбранный пресет и отключит CPU 0 для игры. После выхода все временные изменения откатятся.",
                    "When the game starts, GameMode turns on automatically, applies the chosen preset and excludes CPU 0 for the game. All temporary changes roll back on exit.",
                ),
                ctx.fonts.small,
                MUTED,
            );
            let save = rect(panel.right - 238, panel.bottom - 60, panel.right - 28, panel.bottom - 24);
            let cancel = rect(panel.right - 404, panel.bottom - 60, panel.right - 250, panel.bottom - 24);
            ctx.button(cancel, tr(en, "Отмена", "Cancel"), ctx.fonts.med, "ghost", "modal_cancel");
            ctx.button(save, tr(en, "Сохранить", "Save"), ctx.fonts.med, "primary", "game_save");
        }
        Modal::ConfirmDeleteGame(idx) => {
            let name = st.games.get(*idx).map(|g| g.name()).unwrap_or_else(|| "—".to_string());
            let panel = centered(600, 300);
            ctx.round(panel, 18, CARD2, ROSE);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), ROSE);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Убрать игру из библиотеки?", "Remove game from library?"),
                ctx.fonts.h2,
                WHITE,
            );
            ctx.text_l(
                rect(panel.left + 30, panel.top + 76, panel.right - 30, panel.top + 104),
                &name,
                ctx.fonts.semi,
                ROSE,
            );
            ctx.wrap(
                rect(panel.left + 30, panel.top + 116, panel.right - 30, panel.bottom - 96),
                tr(
                    en,
                    "Игра исчезнет только из списка библиотеки. Файлы на диске не удаляются.",
                    "The game is removed from the library list only. Files on disk are not deleted.",
                ),
                ctx.fonts.base,
                MUTED,
            );
            modal_buttons(ctx, panel, tr(en, "Убрать", "Remove"), "danger", true, en);
        }
        Modal::ConfirmResetSettings => {
            let panel = centered(600, 310);
            ctx.round(panel, 18, CARD2, ORANGE);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), ORANGE);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Сбросить настройки?", "Reset settings?"),
                ctx.fonts.h2,
                WHITE,
            );
            ctx.wrap(
                rect(panel.left + 30, panel.top + 80, panel.right - 30, panel.bottom - 104),
                tr(
                    en,
                    "Язык, автозагрузка, старт в трее, сворачивание при игре, арт и усилители вернутся к значениям по умолчанию. Активные оптимизации при этом не откатываются.",
                    "Language, autostart, tray start, minimize-on-game, art and boosters return to defaults. Active optimizations are not rolled back.",
                ),
                ctx.fonts.base,
                MUTED,
            );
            modal_buttons(ctx, panel, tr(en, "Сбросить", "Reset"), "danger", true, en);
        }
        Modal::ConfirmRollback => {
            let panel = centered(640, 350);
            ctx.round(panel, 18, rgb(42, 22, 38), ROSE);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), ROSE);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Полный откат изменений?", "Full rollback of changes?"),
                ctx.fonts.h2,
                WHITE,
            );
            ctx.wrap(
                rect(panel.left + 30, panel.top + 82, panel.right - 30, panel.bottom - 106),
                tr(
                    en,
                    "Будут возвращены все изменения GameMode и оптимизаций, а также исходные значения из файла бэкапа: параметры питания AC, ключи реестра, Memory Compression, настройки адаптера, добавленные исключения Defender и DNS (если они менялись). Схема питания не переключается, zapret не затрагивается.",
                    "All GameMode and optimization changes will be restored, plus source values from the backup file: AC power settings, registry keys, Memory Compression, adapter settings, Defender exclusions added by the app and DNS (if changed). The power plan is not switched, zapret is untouched.",
                ),
                ctx.fonts.base,
                WHITE,
            );
            modal_buttons(ctx, panel, tr(en, "Откатить", "Roll back"), "danger", true, en);
        }
        Modal::ConfirmRecommended => {
            let panel = centered(660, 380);
            ctx.round(panel, 18, CARD2, CYAN);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), CYAN);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Применить рекомендованные настройки?", "Apply recommended settings?"),
                ctx.fonts.h2,
                CYAN,
            );
            let info = sysinfo::detect();
            let body = if en {
                format!(
                    "System: {} • {}\nRecommended tweaks: {} items for your device and OS. Plus system items: power AC settings (current plan only), GameDVR/GameBar, AppPrivacy, Win32PrioritySeparation, Memory Compression (if RAM >= 24 GB) and network adapter power saving.\n\nSource values will be saved to Backups first. DNS, zapret, power plan selection and Defender are not touched. A manual reboot may be suggested.",
                    info.device_label(true), info.os, sysinfo::recommended_tweaks(&info).len()
                )
            } else {
                format!(
                    "Система: {} • {}\nРекомендованных твиков: {} шт. под ваше устройство и ОС. Плюс системные пункты: питание AC (только текущая схема), GameDVR/Game Bar, AppPrivacy, Win32PrioritySeparation, Memory Compression (при ОЗУ >= 24 ГБ) и энергосбережение сетевого адаптера.\n\nПеред изменением исходные значения сохранятся в Backups. DNS, zapret, выбор схемы питания и Defender не затрагиваются. После применения будет предложено перезагрузить ПК вручную.",
                    info.device_label(false), info.os, sysinfo::recommended_tweaks(&info).len()
                )
            };
            ctx.wrap(
                rect(panel.left + 30, panel.top + 78, panel.right - 30, panel.bottom - 100),
                &body,
                ctx.fonts.base,
                WHITE,
            );
            modal_buttons(ctx, panel, tr(en, "Применить", "Apply"), "primary", true, en);
        }
        Modal::ConfirmDefender => {
            let on = st.defender_excl;
            let panel = centered(640, 360);
            ctx.round(panel, 18, CARD2, ORANGE);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), ORANGE);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                if on {
                    tr(en, "Убрать папки шейдеров из исключений Defender?", "Remove shader folders from Defender exclusions?")
                } else {
                    tr(en, "Добавить папки шейдеров GPU в исключения Defender?", "Add GPU shader folders to Defender exclusions?")
                },
                ctx.fonts.h2,
                ORANGE,
            );
            let body = if on {
                tr(
                    en,
                    "Будут удалены только те пути, которые ранее добавила эта программа: %LOCALAPPDATA%\\NVIDIA, %LOCALAPPDATA%\\NVIDIA Corporation\\NV_Cache, %LOCALAPPDATA%\\AMD и LocalLow\\NVIDIA\\PerDriverVersion\\DXCache. Ваши собственные исключения останутся нетронутыми.",
                    "Only paths previously added by this app will be removed: %LOCALAPPDATA%\\NVIDIA, %LOCALAPPDATA%\\NVIDIA Corporation\\NV_Cache, %LOCALAPPDATA%\\AMD and LocalLow\\NVIDIA\\PerDriverVersion\\DXCache. Your own exclusions stay untouched.",
                )
            } else {
                tr(
                    en,
                    "Будут добавлены только существующие папки шейдеров GPU (%LOCALAPPDATA%\\NVIDIA, LocalLow\\NVIDIA\\PerDriverVersion\\DXCache, %LOCALAPPDATA%\\NVIDIA Corporation\\NV_Cache, %LOCALAPPDATA%\\AMD). Другие настройки Defender не меняются, антивирус не отключается. При откате удаляются только добавленные программой пути.",
                    "Only existing GPU shader folders will be added (%LOCALAPPDATA%\\NVIDIA, LocalLow\\NVIDIA\\PerDriverVersion\\DXCache, %LOCALAPPDATA%\\NVIDIA Corporation\\NV_Cache, %LOCALAPPDATA%\\AMD). No other Defender settings are changed and antivirus stays on. Rollback removes only paths added by the app.",
                )
            };
            ctx.wrap(
                rect(panel.left + 30, panel.top + 80, panel.right - 30, panel.bottom - 100),
                body,
                ctx.fonts.base,
                WHITE,
            );
            modal_buttons(
                ctx,
                panel,
                if on { tr(en, "Убрать", "Remove") } else { tr(en, "Добавить", "Add") },
                if on { "danger" } else { "primary" },
                true,
                en,
            );
        }
        Modal::ConfirmDns(ip) => {
            let panel = centered(640, 340);
            ctx.round(panel, 18, CARD2, CYAN);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), CYAN);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Применить выбранный DNS?", "Apply the selected DNS?"),
                ctx.fonts.h2,
                CYAN,
            );
            let body = if en {
                format!(
                    "DNS server {} will be set on the active network adapter. Current DNS settings will be saved to Backups first and can be restored with one button. zapret and routes are not touched.",
                    ip
                )
            } else {
                format!(
                    "На активном сетевом адаптере будет прописан DNS-сервер {}. Текущие DNS сначала сохранятся в Backups, их можно вернуть одной кнопкой. zapret и маршруты не затрагиваются.",
                    ip
                )
            };
            ctx.wrap(
                rect(panel.left + 30, panel.top + 80, panel.right - 30, panel.bottom - 100),
                &body,
                ctx.fonts.base,
                WHITE,
            );
            modal_buttons(ctx, panel, tr(en, "Применить", "Apply"), "primary", true, en);
        }
        Modal::ConfirmDnsRestore => {
            let panel = centered(640, 330);
            ctx.round(panel, 18, CARD2, ORANGE);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), ORANGE);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Вернуть DNS из бэкапа?", "Restore DNS from backup?"),
                ctx.fonts.h2,
                ORANGE,
            );
            ctx.wrap(
                rect(panel.left + 30, panel.top + 80, panel.right - 30, panel.bottom - 100),
                tr(
                    en,
                    "DNS-серверы на адаптере будут возвращены к исходным значениям, сохранённым в Backups перед первым изменением (статический адрес или автоматически от DHCP). zapret не затрагивается.",
                    "DNS servers on the adapter will be returned to the original values saved in Backups before the first change (static address or automatic via DHCP). zapret is untouched.",
                ),
                ctx.fonts.base,
                WHITE,
            );
            modal_buttons(ctx, panel, tr(en, "Вернуть", "Restore"), "primary", true, en);
        }
        Modal::ConfirmRestoreSource => {
            let panel = centered(640, 350);
            ctx.round(panel, 18, rgb(42, 22, 38), ROSE);
            ctx.fill(&rect(panel.left + 24, panel.top + 20, panel.left + 30, panel.top + 56), ROSE);
            ctx.text_l(
                rect(panel.left + 44, panel.top + 18, panel.right - 28, panel.top + 58),
                tr(en, "Восстановить исходные значения?", "Restore source values?"),
                ctx.fonts.h2,
                WHITE,
            );
            ctx.wrap(
                rect(panel.left + 30, panel.top + 82, panel.right - 30, panel.bottom - 106),
                tr(
                    en,
                    "Из файла Backups\\suslik_source_values.txt будут возвращены исходные значения: параметры питания AC, ключи реестра, Memory Compression, настройки сетевого адаптера, добавленные программой исключения Defender и DNS. Также откатятся активные оптимизации GameMode.",
                    "Source values from Backups\\suslik_source_values.txt will be restored: AC power settings, registry keys, Memory Compression, network adapter settings, Defender exclusions added by the app and DNS. Active GameMode optimizations will also be rolled back.",
                ),
                ctx.fonts.base,
                WHITE,
            );
            modal_buttons(ctx, panel, tr(en, "Восстановить", "Restore"), "danger", true, en);
        }
    }
}

// ---------- Общие элементы страниц ----------
fn load_color(pct: f32) -> COLORREF {
    if pct < 60.0 {
        GREEN
    } else if pct < 85.0 {
        YELLOW
    } else {
        RED
    }
}

fn action_card(ctx: &mut PaintCtx, r: RECT, id: &str, num: &str, title: &str, sub: &str, accent: COLORREF) {
    let f_tiny = ctx.fonts.tiny;
    let f_semi = ctx.fonts.semi;
    let f_small = ctx.fonts.small;
    let hov = ctx.is_hover(id);
    ctx.round(r, 12, if hov { CARD3 } else { CARD2 }, if hov { accent } else { BORDER });
    if hov {
        ctx.fill(&rect(r.left, r.top + 10, r.left + 4, r.bottom - 10), accent);
    }
    let badge = rect(r.left + 16, r.top + 17, r.left + 52, r.top + 53);
    ctx.round(badge, 10, darken(accent, 0.55), accent);
    ctx.text_c(badge, num, f_tiny, lighten(accent, 0.35));
    ctx.text_l(rect(r.left + 66, r.top + 9, r.right - 18, r.top + 36), title, f_semi, WHITE);
    ctx.text_l(rect(r.left + 66, r.top + 34, r.right - 18, r.bottom - 7), sub, f_small, MUTED);
    ctx.text_r(rect(r.right - 42, r.top + 16, r.right - 16, r.bottom - 12), ">", f_semi, accent);
    ctx.zone(r, id);
}

fn metric_block(ctx: &PaintCtx, x: i32, y: i32, w: i32, label: &str, pct: f32, sub: &str) {
    let f_med = ctx.fonts.med;
    let f_bold = ctx.fonts.bold;
    let f_tiny = ctx.fonts.tiny;
    let col = load_color(pct);
    ctx.text_l(rect(x, y, x + 120, y + 22), label, f_med, MUTED);
    ctx.text_r(rect(x + w - 110, y - 2, x + w, y + 24), &format!("{:.0}%", pct.max(0.0)), f_bold, col);
    ctx.progress(x, y + 28, w, 10, pct, col);
    ctx.text_l(rect(x, y + 42, x + w, y + 60), sub, f_tiny, DIM);
}

fn paint_home(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings, info: &sysinfo::SystemInfo) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_base = ctx.fonts.base;
    let f_med = ctx.fonts.med;
    let f_semi = ctx.fonts.semi;
    let f_big = ctx.fonts.big;
    let lx = CX;
    let lw = 512;
    let rx = 830;
    let rw = 302;

    // Статус-плита.
    let hero = rect(lx, 80, lx + lw, 248);
    ctx.round(hero, 16, CARD2, if st.on { CYAN } else { BORDER2 });
    ctx.fill(&rect(lx + 22, 96, lx + 28, 114), if st.on { CYAN } else { ROSE });
    ctx.text_l(
        rect(lx + 38, 94, lx + 320, 116),
        tr(en, "СТАТУС СИСТЕМЫ", "SYSTEM STATUS"),
        f_tiny,
        MUTED,
    );
    let big = if st.on {
        tr(en, "GAME MODE ВКЛ", "GAME MODE ON")
    } else {
        tr(en, "GAME MODE ВЫКЛ", "GAME MODE OFF")
    };
    ctx.text_l(rect(lx + 20, 114, lx + 392, 158), big, f_big, if st.on { CYAN } else { ROSE });
    ctx.text_l(
        rect(lx + 22, 158, lx + 386, 184),
        tr(en, "Оптимально для вашего ПК", "Optimal for your PC"),
        f_semi,
        WHITE,
    );
    let sub = if en {
        format!("{} • {} active modules", info.device_label(en), state::modules().lock().map(|m| m.count_enabled()).unwrap_or(0))
    } else {
        format!("{} • активных модулей: {}", info.device_label(en), state::modules().lock().map(|m| m.count_enabled()).unwrap_or(0))
    };
    ctx.text_l(rect(lx + 22, 180, lx + 386, 198), &sub, f_small, MUTED);
    let b = rect(lx + 22, 200, lx + 250, 236);
    if st.on {
        ctx.button(b, tr(en, "Выключить игровой режим", "Turn Game Mode off"), f_med, "danger", "home_toggle");
    } else {
        ctx.button(b, tr(en, "Включить игровой режим", "Turn Game Mode on"), f_med, "accent", "home_toggle");
    }
    let thumb = rect(lx + lw - 118, 100, lx + lw - 18, 196);
    ctx.art(thumb, cfg.art_index);
    let _ = gdiplus::overlay(ctx.hdc, rect(thumb.left, thumb.bottom - 26, thumb.right, thumb.bottom), 0xA0090A16);
    let an = if en { ART_NAMES[cfg.art_index % 3].1 } else { ART_NAMES[cfg.art_index % 3].0 };
    ctx.text_c(rect(thumb.left + 2, thumb.bottom - 26, thumb.right - 2, thumb.bottom - 2), an, f_tiny, WHITE);

    // Рекомендуемые действия.
    ctx.text_l(rect(lx, 260, lx + lw, 284), tr(en, "РЕКОМЕНДУЕМЫЕ ДЕЙСТВИЯ", "RECOMMENDED ACTIONS"), f_small, MUTED);
    action_card(
        ctx,
        rect(lx, 290, lx + lw, 360),
        "home_backup",
        "1",
        tr(en, "Создать бэкап", "Create a backup"),
        tr(en, "Реестр + точка восстановления Windows", "Registry + Windows restore point"),
        VIOLET,
    );
    if st.on {
        action_card(
            ctx,
            rect(lx, 370, lx + lw, 440),
            "home_toggle",
            "2",
            tr(en, "Выключить игровой режим", "Turn Game Mode off"),
            tr(en, "Полный откат и возврат приоритетов", "Full rollback and priority restore"),
            ROSE,
        );
    } else {
        action_card(
            ctx,
            rect(lx, 370, lx + lw, 440),
            "home_toggle",
            "2",
            tr(en, "Включить игровой режим", "Turn Game Mode on"),
            tr(en, "Приоритеты, таймер и очистка памяти", "Priorities, timer and RAM cleanup"),
            CYAN,
        );
    }
    action_card(
        ctx,
        rect(lx, 450, lx + lw, 520),
        "home_boost",
        "3",
        tr(en, "Запустить ускорение", "Run quick boost"),
        tr(en, "Очистка Temp, кэша шейдеров и ОЗУ", "Clean Temp, shader cache and RAM"),
        ORANGE,
    );

    // Сводка под рекомендациями.
    let sum = rect(lx, 532, lx + lw, 728);
    ctx.round(sum, 14, CARD, BORDER);
    let tw_on = tweaks::enabled_count();
    let mods_on = state::modules().lock().map(|m| m.count_enabled()).unwrap_or(0);
    ctx.text_l(
        rect(sum.left + 20, sum.top + 8, sum.right - 20, sum.top + 28),
        tr(en, "АКТИВНЫЕ НАСТРОЙКИ", "ACTIVE SETTINGS"),
        f_tiny,
        MUTED,
    );
    ctx.text_l(
        rect(sum.left + 20, sum.top + 28, sum.right - 20, sum.top + 48),
        &if en { format!("Active optimizations: {} / 16", tw_on) } else { format!("Активных оптимизаций: {} / 16", tw_on) },
        f_med,
        WHITE,
    );
    ctx.progress(sum.left + 20, sum.top + 52, lw - 40, 7, tw_on as f32 / 16.0 * 100.0, VIOLET);
    ctx.text_l(
        rect(sum.left + 20, sum.top + 63, sum.right - 20, sum.top + 82),
        &if en { format!("Active GameMode modules: {} / 5", mods_on) } else { format!("Активных модулей GameMode: {} / 5", mods_on) },
        f_small,
        WHITE,
    );
    let rec = sysinfo::recommendation_summary(info, en);
    ctx.text_l(rect(sum.left + 20, sum.top + 86, sum.right - 20, sum.top + 104), &rec, f_tiny, CYAN);
    let rb = rect(sum.left + 18, sum.top + 106, sum.right - 18, sum.top + 144);
    ctx.button(
        rb,
        tr(en, "Применить рекомендованные настройки", "Apply recommended settings"),
        f_semi,
        "primary",
        "home_recommend",
    );
    let note = if let Some(n) = &st.backup_note {
        (n.clone(), GREEN)
    } else if backup_count() > 0 {
        (
            if en { format!("Backups in Backups folder: {}", backup_count()) } else { format!("Бэкапов в папке Backups: {}", backup_count()) },
            GREEN,
        )
    } else {
        (
            tr(en, "Бэкап ещё не создан — кнопка сама сохранит исходные значения.", "No backup yet — the button saves source values first.").to_string(),
            ORANGE,
        )
    };
    ctx.text_l(rect(sum.left + 20, sum.top + 150, sum.right - 20, sum.top + 170), &note.0, f_tiny, note.1);
    ctx.text_l(
        rect(sum.left + 20, sum.top + 170, sum.right - 20, sum.bottom - 4),
        tr(
            en,
            "1 клик: безопасные твики под вашу систему + перезагрузка по желанию.",
            "1 click: safe tweaks for your system + optional reboot.",
        ),
        f_tiny,
        DIM,
    );

    // Правая live-панель.
    let panel = rect(rx, 80, rx + rw, 728);
    ctx.round(panel, 16, CARD, BORDER);
    let ix = rx + 18;
    let iw = rw - 36;
    ctx.text_l(rect(ix, 94, ix + iw - 20, 116), tr(en, "НАГРУЗКА ОНЛАЙН", "LIVE LOAD"), f_med, WHITE);
    ctx.circle(ix + iw - 8, 105, 4, GREEN);
    ctx.text_l(rect(ix, 116, ix + iw, 132), tr(en, "обновляется каждую секунду", "updates every second"), f_tiny, DIM);

    let live = st.live;
    metric_block(ctx, ix, 138, iw, "CPU", live.cpu_percent, &info.cpu);
    let ram_sub = if en {
        format!("{:.1} / {:.1} GB used", live.ram_used_gb, live.ram_total_gb)
    } else {
        format!("{:.1} / {:.1} ГБ занято", live.ram_used_gb, live.ram_total_gb)
    };
    metric_block(ctx, ix, 208, iw, tr(en, "ОЗУ (RAM)", "RAM"), live.ram_percent, &ram_sub);
    let gpu_sub = if live.gpu_temp_c > 0.0 {
        format!("{:.0}°C • {}", live.gpu_temp_c, info.gpu)
    } else {
        info.gpu.clone()
    };
    metric_block(ctx, ix, 278, iw, "GPU", live.gpu_percent, &gpu_sub);

    ctx.fill(&rect(ix, 350, ix + iw, 351), BORDER);
    ctx.text_l(rect(ix, 360, ix + iw, 382), tr(en, "УСТРОЙСТВО", "DEVICE"), f_small, MUTED);
    ctx.text_l(rect(ix, 380, ix + iw, 397), &if en { format!("Type: {}", info.device_label(en)) } else { format!("Тип: {}", info.device_label(en)) }, f_small, WHITE);
    ctx.text_l(rect(ix, 398, ix + iw, 415), &format!("OS: {}", info.os), f_small, WHITE);
    let net_line = if info.adapter.is_empty() { info.net.clone() } else { format!("{} ({})", info.adapter, info.net) };
    ctx.text_l(rect(ix, 416, ix + iw, 433), &if en { format!("Network: {}", net_line) } else { format!("Сеть: {}", net_line) }, f_small, MUTED);
    ctx.text_l(rect(ix, 434, ix + iw, 451), &if en { format!("Power plan: {}", info.power_plan) } else { format!("Питание: {}", info.power_plan) }, f_small, MUTED);
    if !crate::is_admin() {
        ctx.text_l(
            rect(ix, 452, ix + iw, 466),
            tr(en, "! Нет прав администратора", "! Administrator rights missing"),
            f_tiny,
            ORANGE,
        );
    }

    // Виджет активного аудиоустройства / наушников.
    if !cfg.hide_headset_widget {
        let hs = headset::snapshot();
        let bat = rect(rx + 16, 468, rx + rw - 16, 608);
        ctx.round(bat, 14, CARD2, BORDER2);
        let dev_name = if hs.active && !hs.device_name.is_empty() {
            hs.device_name.clone()
        } else {
            tr(en, "Поиск устройства...", "Detecting device...").to_string()
        };
        let title = format!("{} • {}", dev_name, headset_kind_text(hs.kind, en));
        ctx.text_l(rect(bat.left + 14, bat.top + 8, bat.right - 14, bat.top + 26), &title, f_tiny, MUTED);
        let cap = cfg.headset_hours.clamp(5, 100);
        match hs.kind {
            headset::HeadsetKind::Bluetooth => {
                let big_b = match hs.battery_percent {
                    Some(p) => format!("{}%", p),
                    None => "—".to_string(),
                };
                let col = if hs.battery_percent.map(|p| p > 20).unwrap_or(false) { CYAN } else { ROSE };
                ctx.text_l(rect(bat.left + 14, bat.top + 28, bat.right - 14, bat.top + 62), &big_b, f_big, col);
                let sub = if hs.battery_percent.is_some() {
                    tr(en, "Real battery level from Windows (Bluetooth)", "Реальный заряд от Windows (Bluetooth)")
                } else {
                    tr(en, "Windows does not report battery for this device", "Windows не передаёт заряд этого устройства")
                };
                ctx.text_l(rect(bat.left + 14, bat.top + 64, bat.right - 14, bat.top + 82), sub, f_tiny, MUTED);
                ctx.text_l(
                    rect(bat.left + 14, bat.bottom - 34, bat.right - 14, bat.bottom - 8),
                    tr(en, "Bluetooth battery • live", "Заряд Bluetooth • в реальном времени"),
                    f_small,
                    VIOLET,
                );
            }
            headset::HeadsetKind::Wireless24 => {
                let left = battery_left_hours();
                let big_b = match left {
                    Some(l) => {
                        if en {
                            format!("~{:.0} h", l)
                        } else {
                            format!("~{:.0} ч", l)
                        }
                    }
                    None => "—".to_string(),
                };
                let col = if left.map(|l| l > 4.0).unwrap_or(true) { CYAN } else { ROSE };
                ctx.text_l(rect(bat.left + 14, bat.top + 28, bat.right - 14, bat.top + 62), &big_b, f_big, col);
                ctx.text_l(rect(bat.left + 14, bat.top + 64, bat.right - 14, bat.top + 82), &battery_timer_text(en, cap), f_tiny, MUTED);
                let bb = rect(bat.left + 14, bat.bottom - 38, bat.right - 14, bat.bottom - 8);
                ctx.button(bb, tr(en, "Наушники заряжены", "Headset charged"), f_med, "rose", "battery_reset");
            }
            _ => {
                let big_b = if hs.active {
                    tr(en, "Connected", "Подключено").to_string()
                } else {
                    tr(en, "Not found", "Не найдено").to_string()
                };
                ctx.text_l(rect(bat.left + 14, bat.top + 34, bat.right - 14, bat.top + 66), &big_b, f_med, if hs.active { CYAN } else { ROSE });
                let sub = if hs.kind == headset::HeadsetKind::Wired {
                    tr(en, "Wired headset — timer not required (hide in Settings)", "Проводные наушники — таймер не нужен (можно скрыть в Настройках)")
                } else {
                    tr(en, "Current Windows playback device", "Текущее устройство воспроизведения Windows")
                };
                ctx.wrap(rect(bat.left + 14, bat.top + 72, bat.right - 14, bat.bottom - 8), sub, f_tiny, MUTED);
            }
        }
    }

    let prof = cfg.profile.min(PROFILE_COUNT - 1);
    let prof_name = match prof {
        0 => tr(en, "Сбалансированный", "Balanced"),
        1 => tr(en, "Производительность", "Performance"),
        _ => tr(en, "Пользовательский", "Custom"),
    };
    ctx.text_l(rect(ix, 616, ix + iw, 638), &if en { format!("PROFILE: {}", prof_name) } else { format!("ПРОФИЛЬ: {}", prof_name) }, f_small, YELLOW);
    ctx.text_l(
        rect(ix, 640, ix + iw, 660),
        &if en { format!("Active optimizations: {} / 16", tw_on) } else { format!("Активно оптимизаций: {} / 16", tw_on) },
        f_small,
        MUTED,
    );
    if st.gpu_warn > 0 {
        ctx.wrap(
            rect(ix, 666, ix + iw, 722),
            tr(
                en,
                "Перегрев GPU! При >85°C снизьте нагрузку, при 90°C GameMode выключается автоматически.",
                "GPU overheat! Above 85°C reduce the load; at 90°C GameMode turns off automatically.",
            ),
            f_tiny,
            RED,
        );
    } else {
        ctx.wrap(
            rect(ix, 666, ix + iw, 722),
            tr(
                en,
                "Suslik care: power and DNS change only via buttons; zapret and routes are never touched.",
                "Забота Suslik: питание и DNS меняются только по кнопке; zapret и маршруты не затрагиваются.",
            ),
            f_tiny,
            DIM,
        );
    }
}

fn status_progress(s: &str) -> Option<(usize, usize)> {
    let token = s.split_whitespace().rev().find(|p| p.contains('/'))?;
    let (a, b) = token.split_once('/')?;
    let done = a.trim().parse::<usize>().ok()?;
    let total = b.trim().parse::<usize>().ok()?;
    Some((done, total))
}

fn paint_game_mode(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_base = ctx.fonts.base;
    let f_med = ctx.fonts.med;
    let f_semi = ctx.fonts.semi;
    let f_bold = ctx.fonts.bold;
    let lx = CX;
    let lw = 410;
    let rx = 726;
    let rw = 406;

    ctx.text_l(rect(lx, 78, lx + lw, 102), tr(en, "УСИЛИТЕЛИ • ОТКАТЫВАЕМЫЕ", "BOOSTERS • ROLLBACK-SAFE"), f_small, MUTED);
    let titles = if en {
        [
            "Power plan: desktop / laptop",
            "CPU Affinity without CPU 0",
            "GPU Priority (MMCSS Games)",
            "Core Parking OFF",
        ]
    } else {
        [
            "План питания ПК / ноутбука",
            "CPU Affinity без CPU 0",
            "GPU Priority (MMCSS Games)",
            "Core Parking OFF",
        ]
    };
    let subs = if en {
        [
            "Desktop: high-performance • laptop: safe balanced (Windows power untouched)",
            "Games never use the first CPU core (0)",
            "GPU Priority = 8 for game tasks, rolled back on exit",
            "Disable CPU core parking (safe app setting)",
        ]
    } else {
        [
            "ПК: high-performance • ноутбук: безопасный баланс (схема Windows не меняется)",
            "Игры не используют первое ядро процессора (0)",
            "GPU Priority = 8 для игровых задач, откат при выключении",
            "Запрет парковки ядер процессора (безопасная настройка)",
        ]
    };
    for i in 0..BOOSTER_COUNT {
        let on = cfg.boosters.get(i).copied().unwrap_or(false);
        let r = rect(lx, 110 + i as i32 * 102, lx + lw, 202 + i as i32 * 102);
        let id = format!("boost:{}", i);
        let hov = ctx.is_hover(&id);
        let bg = if on { CARD2 } else if hov { CARD } else { CARD };
        let bd = if on {
            if hov { lighten(CYAN, 0.2) } else { CYAN }
        } else if hov {
            BORDER2
        } else {
            BORDER
        };
        ctx.round(r, 13, bg, bd);
        ctx.fill(&rect(r.left, r.top + 12, r.left + 4, r.bottom - 12), if on { CYAN } else { BORDER2 });
        ctx.text_l(rect(r.left + 18, r.top + 10, r.right - 68, r.top + 36), titles[i], f_semi, WHITE);
        ctx.wrap(rect(r.left + 18, r.top + 38, r.right - 68, r.bottom - 8), subs[i], f_small, MUTED);
        ctx.toggle(r.right - 62, r.top + 14, on, &id);
        ctx.zone(r, &id);
    }

    let note = rect(lx, 522, lx + lw, 632);
    ctx.round(note, 13, CARD, BORDER);
    ctx.wrap(
        rect(note.left + 16, note.top + 10, note.right - 16, note.top + 72),
        tr(
            en,
            "Все усилители откатываются при выключении GameMode. Питание, Core Parking и приоритеты сохраняются в настройках приложения; схема питания Windows, TCP/IP, DNS, zapret, Defender, UAC и MinAnimate не изменяются.",
            "All boosters roll back when GameMode turns off. Power, Core Parking and priorities are stored in app settings; Windows power plans, TCP/IP, DNS, zapret, Defender, UAC and MinAnimate are never modified.",
        ),
        f_small,
        MUTED,
    );
    if let Some(n) = &st.boost_note {
        ctx.text_l(rect(note.left + 16, note.bottom - 34, note.right - 16, note.bottom - 8), n, f_tiny, CYAN);
    } else {
        ctx.text_l(
            rect(note.left + 16, note.bottom - 34, note.right - 16, note.bottom - 8),
            tr(en, "Изменения применяются при следующем включении GameMode.", "Changes apply the next time GameMode turns on."),
            f_tiny,
            DIM,
        );
    }

    let active_boost = cfg.boosters.iter().filter(|b| **b).count();
    let sum = rect(lx, 644, lx + lw, 728);
    ctx.round(sum, 13, CARD, BORDER);
    ctx.text_l(
        rect(sum.left + 16, sum.top + 10, sum.right - 16, sum.top + 32),
        &if en { format!("Active boosters: {} / 4", active_boost) } else { format!("Активных усилителей: {} / 4", active_boost) },
        f_med,
        WHITE,
    );
    ctx.progress(sum.left + 16, sum.top + 40, lw - 32, 8, active_boost as f32 / 4.0 * 100.0, CYAN);
    ctx.text_l(
        rect(sum.left + 16, sum.top + 54, sum.right - 16, sum.bottom - 8),
        tr(en, "Включаются и откатываются вместе с GameMode.", "Applied and rolled back together with GameMode."),
        f_tiny,
        MUTED,
    );

    // Правая колонка — профили.
    ctx.text_l(
        rect(rx, 78, rx + rw, 102),
        tr(en, "ПРОФИЛИ ПРОИЗВОДИТЕЛЬНОСТИ • БЕСПЛАТНО", "PERFORMANCE PROFILES • FREE"),
        f_small,
        MUTED,
    );
    let p_titles = [
        tr(en, "Сбалансированный", "Balanced"),
        tr(en, "Производительность", "Performance"),
        tr(en, "Пользовательский", "Custom"),
    ];
    let p_desc = [
        tr(
            en,
            "Базовые усилители и лёгкий пресет оптимизаций: ровный FPS, тише система, минимум вмешательства.",
            "Base boosters and the light optimization preset: steady FPS, quieter system, minimal changes.",
        ),
        tr(
            en,
            "Максимальный FPS: усилители и мощный пресет (уровни 1–3, 14 оптимизаций). Уровень 4 не включается.",
            "Maximum FPS: boosters and the powerful preset (levels 1–3, 14 optimizations). Level 4 stays off.",
        ),
        tr(
            en,
            "Ваш собственный набор усилителей и оптимизаций. Ничего не меняется автоматически.",
            "Your own set of boosters and optimizations. Nothing is changed automatically.",
        ),
    ];
    let p_col = [CYAN, VIOLET, ORANGE];
    for i in 0..PROFILE_COUNT {
        let r = rect(rx, 110 + i as i32 * 154, rx + rw, 252 + i as i32 * 154);
        let active = cfg.profile == i;
        let id = format!("profile:{}", i);
        let hov = ctx.is_hover(&id);
        let bd = if active { p_col[i] } else if hov { BORDER2 } else { BORDER };
        ctx.round(r, 14, if active { CARD2 } else { CARD }, bd);
        ctx.fill(&rect(r.left, r.top + 14, r.left + 4, r.bottom - 14), p_col[i]);
        ctx.text_l(rect(r.left + 18, r.top + 10, r.right - 116, r.top + 38), p_titles[i], f_bold, WHITE);
        let badge = rect(r.right - 112, r.top + 12, r.right - 16, r.top + 36);
        if active {
            ctx.chip(badge, tr(en, "АКТИВЕН", "ACTIVE"), f_tiny, darken(p_col[i], 0.6), lighten(p_col[i], 0.3));
        } else {
            ctx.chip(badge, tr(en, "БЕСПЛАТНО", "FREE"), f_tiny, rgb(24, 58, 46), GREEN);
        }
        ctx.wrap(rect(r.left + 18, r.top + 42, r.right - 18, r.top + 92), p_desc[i], f_small, MUTED);
        let b = rect(r.left + 18, r.top + 98, r.left + 210, r.top + 132);
        ctx.button(b, tr(en, "Активировать", "Activate"), f_med, if active { "ghost" } else { "primary" }, &id);
        ctx.text_r(
            rect(r.left + 222, r.top + 98, r.right - 18, r.top + 132),
            if active { tr(en, "Выбран сейчас", "Currently selected") } else { tr(en, "Бесплатно навсегда", "Free forever") },
            f_tiny,
            if active { p_col[i] } else { DIM },
        );
        ctx.zone(r, &id);
    }

    let status = rect(rx, 584, rx + rw, 728);
    ctx.round(status, 14, CARD, BORDER);
    ctx.text_l(rect(status.left + 16, status.top + 10, status.right - 16, status.top + 34), tr(en, "СТАТУС ПРОФИЛЯ", "PROFILE STATUS"), f_small, MUTED);
    let (txt, col, pct) = if let Some(s) = &st.preset_status {
        let prog = status_progress(s);
        let pct = prog.map(|(d, t)| if t > 0 { d as f32 / t as f32 * 100.0 } else { 0.0 }).unwrap_or(0.0);
        (s.clone(), if st.preset_busy && prog.is_none() { YELLOW } else { CYAN }, pct)
    } else {
        (
            tr(en, "Ожидание", "Pending").to_string(),
            MUTED,
            if cfg.profile == 1 { 100.0 } else if cfg.profile == 0 { 65.0 } else { 0.0 },
        )
    };
    ctx.text_l(rect(status.left + 16, status.top + 38, status.right - 16, status.top + 64), &txt, f_med, col);
    ctx.progress(status.left + 16, status.top + 72, rw - 32, 10, pct, col);
    let now = match cfg.profile {
        0 => tr(en, "Сейчас выбран: Сбалансированный", "Selected: Balanced"),
        1 => tr(en, "Сейчас выбран: Производительность", "Selected: Performance"),
        _ => tr(en, "Сейчас выбран: Пользовательский", "Selected: Custom"),
    };
    ctx.text_l(rect(status.left + 16, status.top + 90, status.right - 16, status.top + 112), now, f_base, WHITE);
    ctx.wrap(
        rect(status.left + 16, status.top + 114, status.right - 16, status.bottom - 10),
        tr(
            en,
            "Пресеты также доступны в разделе «Оптимизации → Пресеты». Там можно сохранить свой набор в JSON.",
            "Presets are also available in Optimizations → Presets, where you can save your own set to JSON.",
        ),
        f_tiny,
        DIM,
    );
}

fn reboot_banner(ctx: &mut PaintCtx, en: bool) {
    let f_bold = ctx.fonts.bold;
    let f_small = ctx.fonts.small;
    let f_med = ctx.fonts.med;
    let r = rect(CX, 646, CX + CW, 728);
    ctx.round(r, 13, rgb(64, 45, 16), ORANGE);
    ctx.fill(&rect(r.left, r.top + 12, r.left + 4, r.bottom - 12), YELLOW);
    ctx.text_l(rect(r.left + 18, r.top + 8, r.right - 210, r.top + 34), tr(en, "Требуется перезагрузка ПК", "PC restart required"), f_bold, YELLOW);
    ctx.wrap(
        rect(r.left + 18, r.top + 36, r.right - 210, r.bottom - 10),
        tr(
            en,
            "Некоторые оптимизации вступают в силу только после перезагрузки Windows.",
            "Some optimizations take effect only after Windows restarts.",
        ),
        f_small,
        rgb(245, 220, 170),
    );
    let b = rect(r.right - 194, r.top + 22, r.right - 18, r.top + 60);
    let hov = ctx.is_hover("reboot");
    ctx.round(b, 10, if hov { lighten(ORANGE, 0.18) } else { ORANGE }, if hov { YELLOW } else { ORANGE });
    ctx.text_c(b, tr(en, "Перезагрузить ПК", "Restart PC"), f_med, DARK_TEXT);
    ctx.zone(b, "reboot");
}

fn paint_optimizations(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_base = ctx.fonts.base;
    let f_med = ctx.fonts.med;
    let f_semi = ctx.fonts.semi;
    let f_bold = ctx.fonts.bold;
    let total_on = tweaks::enabled_count();

    // Подвкладки.
    let t0 = rect(CX, 74, CX + 150, 106);
    let t1 = rect(CX + 158, 74, CX + 316, 106);
    ctx.button(t0, tr(en, "Оптимизации", "Optimizations"), f_med, if st.opt_tab == 0 { "primary" } else { "ghost" }, "opttab:0");
    ctx.button(t1, tr(en, "Пресеты", "Presets"), f_med, if st.opt_tab == 1 { "primary" } else { "ghost" }, "opttab:1");
    let cnt = rect(CX + CW - 132, 76, CX + CW, 104);
    ctx.chip(
        cnt,
        &if en { format!("{} active", total_on) } else { format!("{} активно", total_on) },
        f_med,
        darken(VIOLET, 0.62),
        lighten(VIOLET, 0.35),
    );

    if st.opt_tab == 0 {
        // Фильтры категорий.
        let cats = tweaks::CATEGORIES;
        let widths_ru = [58, 136, 122, 152, 300];
        let widths_en = [58, 132, 142, 130, 200];
        let widths = if en { widths_en } else { widths_ru };
        let mut fx = CX;
        for i in 0..5 {
            let r = rect(fx, 114, fx + widths[i], 146);
            let id = format!("cat:{}", i);
            let label = if en { cats[i].1 } else { cats[i].0 };
            ctx.button(r, label, f_tiny, if st.filter_cat == i { "accent" } else { "ghost" }, &id);
            fx += widths[i] + 8;
        }

        // Поиск.
        let sr = rect(CX, 154, CX + CW, 192);
        let sfocus = st.search_focus || ctx.is_hover("search");
        ctx.round(sr, 11, CARD, if sfocus { CYAN } else { BORDER2 });
        ctx.circle(sr.left + 20, sr.top + 18, 5, if sfocus { CYAN } else { MUTED });
        let text_r = rect(sr.left + 38, sr.top + 2, sr.right - 16, sr.bottom - 2);
        if st.search.is_empty() && !st.search_focus {
            ctx.text_l(text_r, tr(en, "Поиск оптимизаций...", "Search optimizations..."), f_base, DIM);
        } else {
            let shown = if st.search_focus {
                format!("{}|", st.search)
            } else {
                st.search.clone()
            };
            ctx.text_l(text_r, &shown, f_base, WHITE);
        }
        ctx.zone(sr, "search");

        // Прокручиваемый список.
        let view = rect(CX, 202, CX + CW, 634);
        let query = st.search.trim().to_lowercase();
        let scroll = st.opt_scroll;
        let saved = ctx.push_clip(view);
        let x = CX;
        let right = CX + CW;
        let mut y = view.top + 14 - scroll;
        let mut any = false;
        for level in 1u8..=4 {
            let items: Vec<usize> = tweaks::TWEAKS
                .iter()
                .enumerate()
                .filter(|(_, d)| {
                    d.level == level
                        && (st.filter_cat == 0 || d.cat as usize == st.filter_cat)
                        && (query.is_empty()
                            || d.title_ru.to_lowercase().contains(&query)
                            || d.title_en.to_lowercase().contains(&query)
                            || d.desc_ru.to_lowercase().contains(&query)
                            || d.desc_en.to_lowercase().contains(&query)
                            || d.id.contains(&query))
                })
                .map(|(i, _)| i)
                .collect();
            if items.is_empty() {
                continue;
            }
            any = true;
            let (hh, lcol, ltitle) = match level {
                1 => (32, CYAN, if en { tweaks::LEVEL_TITLES[0].1 } else { tweaks::LEVEL_TITLES[0].0 }),
                2 => (32, VIOLET, if en { tweaks::LEVEL_TITLES[1].1 } else { tweaks::LEVEL_TITLES[1].0 }),
                3 => (50, ORANGE, if en { tweaks::LEVEL_TITLES[2].1 } else { tweaks::LEVEL_TITLES[2].0 }),
                _ => (72, ORANGE, if en { tweaks::LEVEL_TITLES[3].1 } else { tweaks::LEVEL_TITLES[3].0 }),
            };
            let hr = rect(x, y, right, y + hh);
            if hr.bottom > view.top && hr.top < view.bottom {
                if level >= 4 {
                    ctx.round(hr, 11, rgb(68, 32, 24), ORANGE);
                    ctx.fill(&rect(hr.left, hr.top + 8, hr.left + 4, hr.bottom - 8), YELLOW);
                    ctx.text_l(rect(hr.left + 16, hr.top + 5, hr.right - 14, hr.top + 30), ltitle, f_med, ORANGE);
                    ctx.wrap(
                        rect(hr.left + 16, hr.top + 31, hr.right - 14, hr.bottom - 4),
                        tr(
                            en,
                            "ЭКСПЕРИМЕНТАЛЬНО! Только для опытных пользователей. UAC и Defender не отключаются автоматически — только безопасные памятки.",
                            "EXPERIMENTAL! Experienced users only. UAC and Defender are never changed automatically — safe memos only.",
                        ),
                        f_tiny,
                        YELLOW,
                    );
                } else {
                    ctx.fill(&rect(hr.left, hr.top + 5, hr.left + 4, hr.top + 27), lcol);
                    ctx.text_l(rect(hr.left + 14, hr.top, hr.right - 10, hr.top + 32), ltitle, f_med, lcol);
                    if level == 3 {
                        ctx.text_l(
                            rect(hr.left + 14, hr.top + 25, hr.right - 10, hr.top + 47),
                            tr(en, "Понадобится подтверждение «Готовы продолжить?».", "Requires confirmation “Ready to continue?”."),
                            f_tiny,
                            MUTED,
                        );
                    }
                }
            }
            y += hh + 6;
            for idx in items {
                let def = &tweaks::TWEAKS[idx];
                let r = rect(x, y, right, y + 62);
                if r.bottom > view.top && r.top < view.bottom {
                    let id = format!("tw:{}", idx);
                    let on = tweaks::is_enabled(def.id);
                    let hov = ctx.is_hover(&id);
                    let bg = if on { CARD2 } else { CARD };
                    let bd = if on {
                        if hov { lighten(VIOLET, 0.25) } else { VIOLET }
                    } else if hov {
                        BORDER2
                    } else {
                        BORDER
                    };
                    ctx.round(r, 11, bg, bd);
                    if on {
                        ctx.fill(&rect(r.left, r.top + 11, r.left + 4, r.bottom - 11), CYAN);
                    }
                    let title = if en { def.title_en } else { def.title_ru };
                    let desc = if en { def.desc_en } else { def.desc_ru };
                    ctx.text_l(rect(r.left + 16, r.top + 6, r.right - 208, r.top + 30), title, f_semi, WHITE);
                    ctx.text_l(rect(r.left + 16, r.top + 32, r.right - 208, r.bottom - 6), desc, f_small, MUTED);
                    let cat_name = if en { tweaks::CATEGORIES[def.cat as usize].1 } else { tweaks::CATEGORIES[def.cat as usize].0 };
                    ctx.chip(rect(r.right - 196, r.top + 8, r.right - 74, r.top + 28), cat_name, f_tiny, CARD3, MUTED);
                    if def.real {
                        ctx.chip(rect(r.right - 196, r.top + 34, r.right - 74, r.top + 54), tr(en, "ОТКАТ", "ROLLBACK"), f_tiny, rgb(24, 58, 46), GREEN);
                    } else {
                        ctx.chip(rect(r.right - 196, r.top + 34, r.right - 74, r.top + 54), tr(en, "ПАМЯТКА", "MEMO"), f_tiny, rgb(68, 42, 22), YELLOW);
                    }
                    ctx.toggle(r.right - 62, r.top + 19, on, &id);
                    ctx.zone(r, &id);
                }
                y += 68;
            }
            y += 2;
        }
        ctx.pop_clip(saved);
        let content_h = (y - scroll) - view.top + 14;
        ctx.max_scroll = (content_h - (view.bottom - view.top)).max(0);
        if !any {
            ctx.text_c(
                view,
                tr(en, "Ничего не найдено. Измените фильтр или поисковый запрос.", "Nothing found. Change the filter or search query."),
                f_base,
                MUTED,
            );
        }
        if ctx.max_scroll > 0 {
            let track = rect(right - 8, view.top, right - 2, view.bottom);
            ctx.round(track, 3, rgb(28, 26, 54), rgb(28, 26, 54));
            let vis_ratio = (view.bottom - view.top) as f32 / content_h.max(1) as f32;
            let thumb_h = ((view.bottom - view.top) as f32 * vis_ratio).max(36.0) as i32;
            let maxs = ctx.max_scroll as f32;
            let ty = view.top + (((view.bottom - view.top - thumb_h) as f32) * (scroll as f32 / maxs.max(1.0))) as i32;
            ctx.round(rect(right - 8, ty, right - 2, ty + thumb_h), 3, VIOLET, VIOLET);
        }
    } else {
        // Подвкладка «Пресеты».
        let cards = [
            (
                tr(en, "Лёгкий пресет", "Light preset"),
                tr(en, "L1 + 3 • 9", "L1 + 3 • 9"),
                tr(
                    en,
                    "Лёгкий старт: все оптимизации уровня 1 (6 пунктов) плюс таймер 0.5 мс, сетевой пинг-буст и авто-детект игр. Всего 9 пунктов, безопасно и обратимо.",
                    "Light start: all level 1 optimizations (6 items) plus 0.5 ms timer, network ping boost and game auto-detect. 9 items total, safe and reversible.",
                ),
                CYAN,
                0usize,
            ),
            (
                tr(en, "Мощный пресет", "Powerful preset"),
                tr(en, "L1–L3 • 14", "L1–L3 • 14"),
                tr(
                    en,
                    "Максимальная производительность: все оптимизации уровней 1–3 (14 пунктов). Уровень 4 и экспериментальные памятки не включаются.",
                    "Maximum performance: every optimization of levels 1–3 (14 items). Level 4 and experimental memos stay off.",
                ),
                VIOLET,
                1usize,
            ),
        ];
        for (i, (title, badge, desc, col, _)) in cards.iter().enumerate() {
            let r = rect(CX + i as i32 * 426, 116, CX + i as i32 * 426 + 406, 294);
            ctx.round(r, 14, CARD2, *col);
            ctx.fill(&rect(r.left, r.top + 14, r.left + 4, r.bottom - 14), *col);
            ctx.text_l(rect(r.left + 20, r.top + 12, r.right - 136, r.top + 42), title, f_bold, WHITE);
            ctx.chip(rect(r.right - 128, r.top + 14, r.right - 16, r.top + 38), badge, f_tiny, darken(*col, 0.62), lighten(*col, 0.3));
            ctx.wrap(rect(r.left + 20, r.top + 48, r.right - 20, r.top + 118), desc, f_small, MUTED);
            let b = rect(r.left + 20, r.bottom - 48, r.left + 212, r.bottom - 14);
            let id = format!("preset:{}", i);
            ctx.button(b, tr(en, "Активировать", "Activate"), f_med, "primary", &id);
            ctx.text_r(
                rect(r.left + 224, r.bottom - 48, r.right - 20, r.bottom - 14),
                tr(en, "Бесплатно • с откатом", "Free • rollback-safe"),
                f_tiny,
                *col,
            );
        }

        // Статус и прогресс.
        let status = rect(CX, 306, CX + CW, 390);
        ctx.round(status, 14, CARD, BORDER);
        ctx.text_l(rect(status.left + 16, status.top + 8, status.right - 16, status.top + 30), tr(en, "ПРОГРЕСС ПРЕСЕТА", "PRESET PROGRESS"), f_small, MUTED);
        let (txt, col, pct) = if let Some(s) = &st.preset_status {
            let prog = status_progress(s);
            let pct = prog.map(|(d, t)| if t > 0 { d as f32 / t as f32 * 100.0 } else { 0.0 }).unwrap_or(0.0);
            (s.clone(), if st.preset_busy { YELLOW } else { CYAN }, pct)
        } else {
            (tr(en, "Ожидание", "Pending").to_string(), MUTED, 0.0)
        };
        ctx.text_l(rect(status.left + 16, status.top + 30, status.right - 16, status.top + 54), &txt, f_med, col);
        ctx.progress(status.left + 16, status.top + 60, CW - 32, 10, pct, col);

        let newb = rect(CX, 402, CX + 292, 440);
        ctx.button(newb, tr(en, "+ Создать новый Пресет", "+ Create new Preset"), f_med, "soft", "cpreset_new");
        ctx.wrap(
            rect(CX + 308, 400, CX + CW, 442),
            tr(
                en,
                "Сохраняет текущий набор оптимизаций в JSON-файл в State\\presets — удобно делиться с друзьями.",
                "Saves the current optimization set to a JSON file in State\\presets — easy to share with friends.",
            ),
            f_tiny,
            MUTED,
        );

        ctx.text_l(
            rect(CX, 452, CX + CW, 474),
            &if en { format!("MY JSON PRESETS: {}", st.custom.len()) } else { format!("МОИ ПРЕСЕТЫ (JSON): {}", st.custom.len()) },
            f_small,
            MUTED,
        );
        let view = rect(CX, 480, CX + CW, 728);
        let saved = ctx.push_clip(view);
        if st.custom.is_empty() {
            let r = rect(CX, 480, CX + CW, 560);
            ctx.round(r, 12, CARD, BORDER);
            ctx.wrap(
                rect(r.left + 18, r.top + 12, r.right - 18, r.bottom - 10),
                tr(
                    en,
                    "Пользовательских пресетов пока нет. Настройте оптимизации во вкладке «Оптимизации» и нажмите «+ Создать новый Пресет» — набор сохранится в JSON для шаринга.",
                    "No custom presets yet. Configure optimizations in the Optimizations tab and press “+ Create new Preset” — the set will be saved to JSON for sharing.",
                ),
                f_small,
                MUTED,
            );
        }
        let scroll = st.opt_scroll;
        for (i, (name, file, ids)) in st.custom.iter().enumerate() {
            let top = 480 + i as i32 * 68 - scroll;
            let r = rect(CX, top, CX + CW, top + 60);
            if r.bottom > view.top && r.top < view.bottom {
                ctx.round(r, 12, CARD, BORDER2);
                ctx.fill(&rect(r.left, r.top + 10, r.left + 4, r.bottom - 10), ORANGE);
                ctx.text_l(rect(r.left + 18, r.top + 7, r.right - 330, r.top + 32), name, f_semi, WHITE);
                ctx.text_l(
                    rect(r.left + 18, r.top + 32, r.right - 330, r.bottom - 6),
                    &if en { format!("{} items • {}", ids.len(), file) } else { format!("Пунктов: {} • {}", ids.len(), file) },
                    f_tiny,
                    MUTED,
                );
                let ap = rect(r.right - 316, r.top + 13, r.right - 144, r.top + 47);
                let de = rect(r.right - 132, r.top + 13, r.right - 14, r.top + 47);
                ctx.button(ap, tr(en, "Активировать", "Activate"), f_med, "ghost", &format!("cpapply:{}", i));
                ctx.button(de, tr(en, "Удалить", "Delete"), f_med, "danger", &format!("cpdel:{}", i));
            }
        }
        ctx.pop_clip(saved);
        let content_h = st.custom.len() as i32 * 68;
        ctx.max_scroll = (content_h - (view.bottom - view.top) + 6).max(0);
    }

    reboot_banner(ctx, en);
}

fn paint_cleanup(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_med = ctx.fonts.med;
    let f_semi = ctx.fonts.semi;
    let f_bold = ctx.fonts.bold;
    let f_h2 = ctx.fonts.h2;
    let ext = cfg.clean_extended;

    // Верхняя панель запуска.
    let top = rect(CX, 80, CX + CW, 176);
    ctx.round(top, 14, CARD, BORDER);
    let all_b = rect(top.left + 18, top.top + 16, top.left + 360, top.top + 72);
    ctx.button(
        all_b,
        if st.clean_busy.is_some() {
            tr(en, "Очистка выполняется...", "Cleaning in progress...")
        } else {
            tr(en, "Запустить Все Ускорения", "Run All Boosts")
        },
        f_bold,
        "primary",
        "cleanall",
    );
    ctx.text_l(
        rect(top.left + 382, top.top + 10, top.left + 560, top.top + 32),
        tr(en, "РЕЖИМ ОЧИСТКИ", "CLEANUP MODE"),
        f_tiny,
        MUTED,
    );
    let m0 = rect(top.left + 382, top.top + 36, top.left + 502, top.top + 72);
    let m1 = rect(top.left + 510, top.top + 36, top.left + 666, top.top + 72);
    ctx.button(m0, tr(en, "Простая", "Simple"), f_med, if !ext { "accent" } else { "ghost" }, "cleanmode:0");
    ctx.button(m1, tr(en, "Расширенная", "Extended"), f_med, if ext { "accent" } else { "ghost" }, "cleanmode:1");
    ctx.wrap(
        rect(top.left + 684, top.top + 10, top.right - 16, top.bottom - 8),
        tr(
            en,
            "Простая — Temp и кэши без риска. Расширенная — плюс логи, дампы и кэш Проводника. Discord чистится без выхода из аккаунта.",
            "Simple — safe Temp and caches. Extended — adds logs, dumps and Explorer cache. Discord stays logged in.",
        ),
        f_tiny,
        MUTED,
    );

    let accents = [CYAN, VIOLET, ORANGE, ROSE, YELLOW, GREEN];
    for i in 0..CLEAN_COUNT {
        let col_i = (i % 2) as i32;
        let row_i = (i / 2) as i32;
        let r = rect(CX + col_i * 424, 194 + row_i * 162, CX + col_i * 424 + 408, 342 + row_i * 162);
        let accent = accents[i];
        ctx.round(r, 14, CARD, BORDER);
        ctx.fill(&rect(r.left, r.top + 14, r.left + 4, r.bottom - 14), accent);
        let (t_ru, t_en, d_ru, d_en) = cleaner::ITEMS[i];
        ctx.text_l(rect(r.left + 18, r.top + 10, r.right - 54, r.top + 36), tr(en, t_ru, t_en), f_semi, WHITE);
        ctx.text_r(rect(r.right - 52, r.top + 10, r.right - 14, r.top + 34), &format!("0{}", i + 1), f_tiny, DIM);
        ctx.wrap(rect(r.left + 18, r.top + 40, r.right - 18, r.top + 78), tr(en, d_ru, d_en), f_small, MUTED);
        let (size_text, size_col) = if let Some(sizes) = st.clean_sizes {
            (format!("≈ {}", cleaner::format_size(sizes[i])), accent)
        } else if st.clean_scanning {
            (tr(en, "Оценка...", "Estimating...").to_string(), YELLOW)
        } else {
            ("—".to_string(), MUTED)
        };
        ctx.text_l(rect(r.left + 18, r.top + 82, r.left + 220, r.top + 114), &size_text, f_h2, size_col);
        ctx.text_l(
            rect(r.left + 18, r.top + 116, r.left + 240, r.bottom - 10),
            tr(en, "предварительная оценка", "estimated size"),
            f_tiny,
            DIM,
        );
        let b = rect(r.right - 154, r.bottom - 50, r.right - 18, r.bottom - 14);
        let id = format!("clean:{}", i);
        let busy = st.clean_busy == Some(i);
        ctx.button(
            b,
            if busy {
                tr(en, "Очистка...", "Cleaning...")
            } else {
                tr(en, "Запустить", "Run")
            },
            f_med,
            if busy { "ghost" } else { "accent" },
            &id,
        );
    }

    let foot_y = 680;
    if let Some(mb) = st.clean_total {
        let txt = if mb >= 0 {
            if en {
                format!("Freed: +{} MB", mb)
            } else {
                format!("Освобождено: +{} МБ", mb)
            }
        } else if en {
            format!("Freed: {} MB", mb)
        } else {
            format!("Освобождено: {} МБ", mb)
        };
        ctx.text_l(rect(CX, foot_y, CX + 600, foot_y + 34), &txt, f_med, CYAN);
    } else if st.clean_scanning {
        ctx.text_l(rect(CX, foot_y, CX + 600, foot_y + 34), tr(en, "Идёт оценка размеров кэшей...", "Estimating cache sizes..."), f_med, YELLOW);
    } else {
        ctx.text_l(
            rect(CX, foot_y, CX + 640, foot_y + 34),
            tr(en, "Оценка предварительная: часть файлов занята системой.", "Estimates are approximate: some files may be in use."),
            f_small,
            DIM,
        );
    }
    let rb = rect(CX + CW - 140, foot_y, CX + CW, foot_y + 34);
    ctx.button(rb, tr(en, "Обновить оценку", "Refresh estimate"), f_tiny, "ghost", "cleanrescan");
}

fn paint_library(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_base = ctx.fonts.base;
    let f_med = ctx.fonts.med;
    let f_bold = ctx.fonts.bold;
    let f_h2 = ctx.fonts.h2;

    let add = rect(CX, 78, CX + 196, 116);
    ctx.button(add, tr(en, "+ Добавить игру", "+ Add game"), f_med, "primary", "game_add");
    let auto = rect(CX + 208, 78, CX + 496, 116);
    ctx.button(
        auto,
        if st.games_loading {
            tr(en, "Идёт автопоиск...", "Auto-detecting...")
        } else {
            tr(en, "Найти установленные игры", "Find installed games")
        },
        f_med,
        "accent",
        "game_auto",
    );
    let cnt = rect(CX + CW - 132, 80, CX + CW, 108);
    ctx.chip(
        cnt,
        &if en {
            format!("{} games", st.games.len())
        } else {
            format!("{} игр", st.games.len())
        },
        f_med,
        darken(VIOLET, 0.62),
        lighten(VIOLET, 0.35),
    );
    let status = st.games_status.clone().unwrap_or_else(|| {
        tr(
            en,
            "Выберите игру и нажмите «Запустить Игру»: GameMode включится сам, а после выхода всё откатится.",
            "Pick a game and press “Launch Game”: GameMode turns on automatically and rolls back on exit.",
        )
        .to_string()
    });
    ctx.text_l(rect(CX, 124, CX + CW, 146), &status, f_small, CYAN);

    let view = rect(CX, 154, CX + CW, 728);
    if st.games.is_empty() {
        let r = rect(CX, 160, CX + CW, 330);
        ctx.round(r, 14, CARD, BORDER2);
        ctx.text_c(rect(r.left + 20, r.top + 30, r.right - 20, r.top + 70), tr(en, "Библиотека игр пока пуста", "Your game library is empty"), f_h2, WHITE);
        ctx.wrap_center(
            rect(r.left + 70, r.top + 82, r.right - 70, r.top + 150),
            tr(
                en,
                "Нажмите «+ Добавить игру» и выберите .exe, либо «Найти установленные игры» — GameMode просканирует Steam, Epic, VK Play и популярные папки.",
                "Press “+ Add game” and choose an .exe, or “Find installed games” — GameMode scans Steam, Epic, VK Play and popular folders.",
            ),
            f_base,
            MUTED,
        );
        ctx.max_scroll = 0;
        return;
    }

    let scroll = st.games_scroll;
    let saved = ctx.push_clip(view);
    let accents = [CYAN, VIOLET, ORANGE, ROSE, GREEN, YELLOW];
    for (i, g) in st.games.iter().enumerate() {
        let top = 154 + i as i32 * 116 - scroll;
        let r = rect(CX, top, CX + CW, top + 106);
        if r.bottom <= view.top || r.top >= view.bottom {
            continue;
        }
        let name = g.name();
        let running = st.running_game.as_deref() == Some(name.as_str());
        let hover_card = ctx.is_hover(&format!("gamecard:{}", i));
        let accent = accents[i % accents.len()];
        ctx.round(
            r,
            13,
            if running { CARD2 } else if hover_card { CARD } else { CARD },
            if running { CYAN } else if hover_card { BORDER2 } else { BORDER },
        );
        ctx.fill(&rect(r.left, r.top + 12, r.left + 4, r.bottom - 12), accent);
        ctx.text_l(rect(r.left + 18, r.top + 8, r.right - 276, r.top + 34), &name, f_bold, WHITE);
        ctx.text_l(rect(r.left + 18, r.top + 36, r.right - 276, r.top + 56), &g.folder(), f_tiny, DIM);
        let preset_name = match g.preset {
            1 => tr(en, "Пресет: Лёгкий", "Preset: Light"),
            2 => tr(en, "Пресет: Мощный", "Preset: Powerful"),
            _ => tr(en, "Пресет: Авто", "Preset: Auto"),
        };
        let c1 = rect(r.left + 18, r.top + 66, r.left + 118, r.top + 90);
        if g.exclude_cpu0 {
            ctx.chip(c1, tr(en, "CPU 0: ВЫКЛ", "CPU 0: OFF"), f_tiny, rgb(24, 58, 46), GREEN);
        } else {
            ctx.chip(c1, tr(en, "CPU 0: АВТО", "CPU 0: AUTO"), f_tiny, CARD3, MUTED);
        }
        ctx.chip(rect(r.left + 126, r.top + 66, r.left + 292, r.top + 90), preset_name, f_tiny, CARD3, MUTED);
        if running {
            ctx.chip(rect(r.left + 300, r.top + 66, r.left + 398, r.top + 90), tr(en, "В ИГРЕ", "RUNNING"), f_tiny, rgb(20, 62, 66), CYAN);
        }
        ctx.zone(r, &format!("gamecard:{}", i));
        let launch = rect(r.right - 242, r.top + 12, r.right - 18, r.top + 46);
        ctx.button(launch, tr(en, "Запустить Игру", "Launch Game"), f_med, "accent", &format!("game_launch:{}", i));
        let cfg_b = rect(r.right - 242, r.top + 50, r.right - 18, r.top + 80);
        ctx.button(cfg_b, tr(en, "Настроить игру", "Configure game"), f_med, "ghost", &format!("game_cfg:{}", i));
        let del = rect(r.right - 110, r.top + 82, r.right - 18, r.top + 102);
        let did = format!("game_del:{}", i);
        let dh = ctx.is_hover(&did);
        ctx.text_r(del, tr(en, "Убрать из списка", "Remove from list"), f_tiny, if dh { ROSE } else { DIM });
        ctx.zone(del, &did);
    }
    ctx.pop_clip(saved);
    let content_h = st.games.len() as i32 * 116;
    ctx.max_scroll = (content_h - (view.bottom - view.top) + 6).max(0);
    if ctx.max_scroll > 0 {
        let track = rect(CX + CW - 8, view.top, CX + CW - 2, view.bottom);
        ctx.round(track, 3, rgb(28, 26, 54), rgb(28, 26, 54));
        let vis_ratio = (view.bottom - view.top) as f32 / content_h.max(1) as f32;
        let thumb_h = ((view.bottom - view.top) as f32 * vis_ratio).max(36.0) as i32;
        let ty = view.top + (((view.bottom - view.top - thumb_h) as f32) * (scroll as f32 / ctx.max_scroll.max(1) as f32)) as i32;
        ctx.round(rect(CX + CW - 8, ty, CX + CW - 2, ty + thumb_h), 3, VIOLET, VIOLET);
    }
    let _ = f_base;
}

fn short_chars(s: &str, max: usize) -> String {
    let cleaned: String = s.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    if cleaned.chars().count() > max {
        let mut cut: String = cleaned.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    } else {
        cleaned
    }
}

fn paint_backup(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_base = ctx.fonts.base;
    let f_med = ctx.fonts.med;
    let f_semi = ctx.fonts.semi;
    let f_bold = ctx.fonts.bold;

    // Верхние кнопки: бэкап, ручное восстановление из файла исходных значений, rstrui.
    let b1 = rect(CX, 78, CX + 264, 122);
    ctx.button(
        b1,
        tr(en, "Создать бэкап", "Create backup"),
        f_med,
        "primary",
        "backup_now",
    );
    let b2 = rect(CX + 276, 78, CX + 552, 122);
    ctx.button(
        b2,
        tr(en, "Восстановить из бэкапа", "Restore from backup"),
        f_med,
        "accent",
        "backup_restore",
    );
    let b3 = rect(CX + 564, 78, CX + CW, 122);
    ctx.button(
        b3,
        tr(en, "Система (rstrui.exe)", "System Restore (rstrui.exe)"),
        f_med,
        "ghost",
        "backup_rstrui",
    );
    let w3 = 268;
    let gap3 = 14;
    ctx.button(rect(CX, 130, CX + w3, 172), tr(en, "DISM + SFC проверка", "DISM + SFC scan"), f_med, "soft", "backup_dism");
    ctx.button(
        rect(CX + w3 + gap3, 130, CX + 2 * w3 + gap3, 172),
        tr(en, "Сброс сети (памятка)", "Network reset (memo)"),
        f_med,
        "ghost",
        "backup_netreset",
    );
    ctx.button(
        rect(CX + 2 * (w3 + gap3), 130, CX + CW, 172),
        tr(en, "Безопасный режим (памятка)", "Safe Mode (memo)"),
        f_med,
        "ghost",
        "backup_safemode",
    );

    // Дисклеймер Suslik.
    let disc_r = rect(CX, 182, CX + CW, 292);
    ctx.round(disc_r, 13, CARD, ROSE);
    ctx.fill(&rect(disc_r.left, disc_r.top + 12, disc_r.left + 4, disc_r.bottom - 12), ROSE);
    let disc = backup::DISCLAIMER.trim_start_matches('💬').trim_start();
    ctx.wrap(
        rect(disc_r.left + 18, disc_r.top + 10, disc_r.right - 16, disc_r.bottom - 8),
        disc,
        f_small,
        MUTED,
    );

    // 10 официальных сайтов: 4 программы бэкапа + 6 игр/диагностики.
    ctx.text_l(
        rect(CX, 298, CX + CW, 318),
        tr(en, "ПРОГРАММЫ ДЛЯ ПОЛНОГО ОБРАЗА WINDOWS • ОФИЦИАЛЬНЫЕ САЙТЫ:", "FULL WINDOWS IMAGE TOOLS • OFFICIAL SITES:"),
        f_tiny,
        CYAN,
    );
    for (i, (name, _)) in backup::BACKUP_PROGRAMS.iter().enumerate() {
        let r = rect(CX + i as i32 * 210, 322, CX + i as i32 * 210 + 200, 360);
        ctx.button(r, name, f_tiny, "ghost", &format!("site_b:{}", i));
    }
    ctx.text_l(
        rect(CX, 366, CX + CW, 386),
        tr(en, "ИГРЫ И ДИАГНОСТИКА • ОФИЦИАЛЬНЫЕ САЙТЫ:", "GAMES & DIAGNOSTICS • OFFICIAL SITES:"),
        f_tiny,
        CYAN,
    );
    for (i, (name, _)) in backup::GAME_PROGRAMS.iter().enumerate() {
        let col_i = (i % 3) as i32;
        let row_i = (i / 3) as i32;
        let r = rect(CX + col_i * 280, 390 + row_i * 45, CX + col_i * 280 + 272, 428 + row_i * 45);
        ctx.button(r, name, f_small, "ghost", &format!("site_g:{}", i));
    }

    // Аудит и полный откат.
    let au = rect(CX, 482, CX + CW, 728);
    ctx.round(au, 13, CARD, BORDER);
    ctx.text_l(rect(au.left + 18, au.top + 8, au.right - 18, au.top + 28), tr(en, "АУДИТ И ПОЛНЫЙ ОТКАТ", "AUDIT & FULL ROLLBACK"), f_small, MUTED);
    let cnt = backup_count();
    ctx.text_l(
        rect(au.left + 18, au.top + 28, au.right - 18, au.top + 48),
        &if en {
            format!("Registry backups in Backups: {}", cnt)
        } else {
            format!("Бэкапов реестра в Backups: {}", cnt)
        },
        f_med,
        if cnt > 0 { GREEN } else { ORANGE },
    );
    let src_ok = sysops::source_backup_exists();
    let def_added = sysops::defender_added_count();
    let src_line = if en {
        format!(
            "Source values file: {} • Defender exclusions added by app: {}",
            if src_ok { "saved" } else { "not created yet" },
            def_added
        )
    } else {
        format!(
            "Файл исходных значений: {} • исключений Defender добавлено: {}",
            if src_ok { "сохранён" } else { "ещё не создан" },
            def_added
        )
    };
    ctx.text_l(rect(au.left + 18, au.top + 48, au.right - 18, au.top + 66), &src_line, f_tiny, if src_ok { CYAN } else { ORANGE });
    let note_line = if let Some(n) = &st.backup_note {
        n.clone()
    } else {
        tr(
            en,
            "Восстановление возвращает исходные значения только по кнопке и после подтверждения.",
            "Restore brings source values back only via the button and confirmation.",
        )
        .to_string()
    };
    ctx.text_l(rect(au.left + 18, au.top + 66, au.right - 18, au.top + 84), &short_chars(&note_line, 120), f_tiny, MUTED);
    let last_log = audit::recent(1).into_iter().next().unwrap_or_else(|| {
        tr(en, "Журнал пока пуст.", "Audit log is empty.").to_string()
    });
    ctx.text_l(
        rect(au.left + 18, au.top + 84, au.right - 18, au.top + 102),
        &format!("{}: {}", tr(en, "Последнее действие", "Last action"), short_chars(&last_log, 110)),
        f_tiny,
        MUTED,
    );
    let bw = (CW - 32 - 20) / 3;
    let by1 = au.top + 106;
    let by2 = by1 + 36;
    ctx.button(rect(au.left + 16, by1, au.left + 16 + bw, by2), tr(en, "Экспортировать отчёт", "Export report"), f_med, "ghost", "audit_export");
    ctx.button(
        rect(au.left + 16 + bw + 10, by1, au.left + 16 + 2 * bw + 10, by2),
        tr(en, "Скопировать SHA-256", "Copy SHA-256"),
        f_med,
        "ghost",
        "audit_sha",
    );
    ctx.button(
        rect(au.left + 16 + 2 * (bw + 10), by1, au.right - 16, by2),
        tr(en, "Полный откат изменений", "Full rollback of changes"),
        f_med,
        "danger",
        "audit_rollback",
    );
    let mut ty = by2 + 8;
    if let Some(p) = &st.audit_export {
        ctx.text_l(rect(au.left + 18, ty, au.right - 18, ty + 20), &format!("{}: {}", tr(en, "Отчёт", "Report"), p), f_tiny, CYAN);
        ty += 21;
    }
    if st.copied_sha {
        ctx.text_l(
            rect(au.left + 18, ty, au.right - 18, ty + 20),
            tr(en, "SHA-256 скопирован в буфер обмена", "SHA-256 copied to clipboard"),
            f_tiny,
            ROSE,
        );
        ty += 21;
    }
    ctx.wrap(
        rect(au.left + 18, (ty + 4).max(au.bottom - 46), au.right - 18, au.bottom - 8),
        tr(
            en,
            "DISM + SFC запускаются с правами администратора. Сброс сети и Безопасный режим открывают штатные страницы Параметров Windows — без самовольных изменений.",
            "DISM + SFC run as administrator. Network reset and Safe Mode open standard Windows Settings pages — nothing is changed automatically.",
        ),
        f_tiny,
        DIM,
    );
    let _ = (f_base, f_semi, f_bold);
}

fn paint_settings(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings, info: &sysinfo::SystemInfo) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_base = ctx.fonts.base;
    let f_med = ctx.fonts.med;
    let f_semi = ctx.fonts.semi;

    // Язык интерфейса.
    let lang = rect(CX, 76, CX + CW, 118);
    ctx.round(lang, 13, CARD, BORDER);
    ctx.text_l(rect(lang.left + 18, lang.top + 2, lang.right - 280, lang.top + 20), tr(en, "Язык интерфейса", "Interface language"), f_semi, WHITE);
    ctx.text_l(
        rect(lang.left + 18, lang.top + 20, lang.right - 280, lang.top + 36),
        tr(en, "Русский / English — применяется сразу", "Русский / English — applies instantly"),
        f_tiny,
        MUTED,
    );
    ctx.button(rect(lang.right - 254, lang.top + 7, lang.right - 138, lang.top + 35), "Русский", f_med, if !en { "primary" } else { "ghost" }, "lang:0");
    ctx.button(rect(lang.right - 126, lang.top + 7, lang.right - 16, lang.top + 35), "English", f_med, if en { "primary" } else { "ghost" }, "lang:1");

    let toggles = [
        (
            "set_autostart",
            cfg.autostart,
            tr(en, "Автозагрузка при старте Windows", "Launch at Windows startup"),
            tr(en, "Задача GameAutoWatch_AutoStart запускает GameMode в трее", "GameAutoWatch_AutoStart task starts GameMode in tray"),
        ),
        (
            "set_min",
            cfg.start_minimized,
            tr(en, "Старт свёрнутым в трей", "Start minimized to tray"),
            tr(en, "При запуске окно не показывается — только иконка в трее", "Window stays hidden on launch — tray icon only"),
        ),
        (
            "set_mingame",
            cfg.minimize_on_game,
            tr(en, "Сворачивать окно при запуске игры", "Minimize window when a game launches"),
            tr(en, "Освобождает экран для игры, GameMode остаётся включённым", "Frees the screen for the game while GameMode stays on"),
        ),
        (
            "set_defender",
            st.defender_excl,
            tr(en, "Добавить папки шейдеров GPU в исключения Defender", "Add GPU shader folders to Defender exclusions"),
            tr(en, "По умолчанию выкл. Только существующие папки NVIDIA/AMD; откат удаляет только добавленное", "Off by default. Existing NVIDIA/AMD folders only; rollback removes only what was added"),
        ),
        (
            "set_hide_headset",
            cfg.hide_headset_widget,
            tr(en, "Скрыть виджет наушников", "Hide headset widget"),
            tr(en, "Для проводных наушников или если виджет не нужен (скрывает и из трея)", "For wired headsets or if you don't need the widget (also hides it from tray)"),
        ),
    ];
    for (i, (id, on, title, sub)) in toggles.iter().enumerate() {
        let top = 124 + i as i32 * 44;
        let r = rect(CX, top, CX + CW, top + 40);
        let hov = ctx.is_hover(id);
        ctx.round(r, 13, CARD, if hov { BORDER2 } else { BORDER });
        ctx.text_l(rect(r.left + 18, r.top + 3, r.right - 74, r.top + 21), title, f_semi, WHITE);
        ctx.text_l(rect(r.left + 18, r.top + 20, r.right - 74, r.top + 37), sub, f_tiny, MUTED);
        ctx.toggle(r.right - 62, r.top + 8, *on, id);
        ctx.zone(r, id);
    }

    // Автономность беспроводных наушников 2.4 ГГц: 5–100 часов с шагом 5.
    let hours_top = 124 + 5 * 44;
    let hr = rect(CX, hours_top, CX + CW, hours_top + 40);
    let hov = ctx.is_hover("headset_hours_row");
    ctx.round(hr, 13, CARD, if hov { BORDER2 } else { BORDER });
    ctx.text_l(
        rect(hr.left + 18, hr.top + 3, hr.right - 180, hr.top + 21),
        tr(en, "Автономность наушников 2.4 ГГц", "2.4 GHz headset autonomy"),
        f_semi,
        WHITE,
    );
    ctx.text_l(
        rect(hr.left + 18, hr.top + 20, hr.right - 180, hr.top + 37),
        &if en {
            format!("Timer range 5–100 h (step 5) • current {} h", cfg.headset_hours)
        } else {
            format!("Таймер 5–100 ч (шаг 5) • сейчас {} ч", cfg.headset_hours)
        },
        f_tiny,
        MUTED,
    );
    ctx.button(rect(hr.right - 166, hr.top + 6, hr.right - 130, hr.top + 34), "−", f_med, "ghost", "headset_h_dec");
    ctx.text_c(rect(hr.right - 126, hr.top + 6, hr.right - 64, hr.top + 34), &if en { format!("{} h", cfg.headset_hours) } else { format!("{} ч", cfg.headset_hours) }, f_med, CYAN);
    ctx.button(rect(hr.right - 60, hr.top + 6, hr.right - 24, hr.top + 34), "+", f_med, "ghost", "headset_h_inc");

    // Сброс настроек.
    let reset = rect(CX, 388, CX + CW, 430);
    ctx.round(reset, 13, CARD, BORDER);
    ctx.text_l(rect(reset.left + 18, reset.top + 3, reset.right - 250, reset.top + 21), tr(en, "Сброс настроек", "Reset settings"), f_semi, ROSE);
    ctx.text_l(
        rect(reset.left + 18, reset.top + 20, reset.right - 250, reset.bottom - 2),
        tr(en, "Вернуть параметры GameMode по умолчанию (твики не откатываются)", "Restore GameMode defaults (optimizations are not rolled back)"),
        f_tiny,
        MUTED,
    );
    ctx.button(rect(reset.right - 232, reset.top + 7, reset.right - 16, reset.top + 35), tr(en, "Сбросить настройки", "Reset settings"), f_med, "danger", "set_reset");

    // Живой DNS-тест сети + выбор и применение сервера.
    let net = rect(CX, 436, CX + CW, 728);
    ctx.round(net, 14, CARD, BORDER);
    ctx.text_l(rect(net.left + 18, net.top + 4, net.right - 18, net.top + 19), tr(en, "СЕТЬ И DNS — ЖИВОЙ ТЕСТ И ВЫБОР СЕРВЕРА", "NETWORK & DNS — LIVE TEST & SERVER PICK"), f_small, MUTED);
    ctx.text_l(
        rect(net.left + 18, net.top + 18, net.right - 18, net.top + 36),
        &if en { format!("Connection type: {}", info.net) } else { format!("Тип подключения: {}", info.net) },
        f_med,
        WHITE,
    );
    let diag = tr(
        en,
        "Замер 12 DNS (Казахстан, СНГ, Cloudflare, Google, Quad9). DNS меняется только по кнопке; клик по строке — выбор сервера.",
        "Probe 12 DNS servers (Kazakhstan, CIS, Cloudflare, Google, Quad9). DNS changes only via button; click a row to pick.",
    );
    ctx.text_l(rect(net.left + 18, net.top + 35, net.right - 18, net.top + 49), diag, f_tiny, DIM);
    let nb = rect(net.left + 18, net.top + 52, net.left + 290, net.top + 86);
    ctx.button(
        nb,
        if st.net_testing {
            tr(en, "Идёт проверка...", "Testing...")
        } else {
            tr(en, "Проверить сеть и пинг", "Test network & ping")
        },
        f_med,
        if st.net_testing { "ghost" } else { "accent" },
        "net_test",
    );
    let best = st
        .net_report
        .as_deref()
        .and_then(sysinfo::best_dns_from_report);
    let ab = rect(net.left + 302, net.top + 52, net.left + 574, net.top + 86);
    if let Some(ip) = &best {
        ctx.button(ab, &format!("{}: {}", tr(en, "Применить лучший DNS", "Apply best DNS"), ip), f_small, "primary", "net_apply_best");
    } else {
        ctx.button(ab, tr(en, "Apply best DNS", "Применить лучший DNS"), f_med, "ghost", "net_apply_best");
    }
    let rb = rect(net.left + 586, net.top + 52, net.right - 18, net.top + 86);
    ctx.button(
        rb,
        if sysops::has_dns_backup() {
            tr(en, "Restore DNS", "Вернуть DNS")
        } else {
            tr(en, "Restore DNS (no backup)", "Вернуть DNS (нет бэкапа)")
        },
        f_small,
        "ghost",
        "net_dns_restore",
    );
    let ry = net.top + 90;
    if let Some(report) = &st.net_report {
        let mut row = 0i32;
        for line in report.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            // Тип подключения уже показан выше — не дублируем строку отчёта.
            if trimmed.starts_with("Подключение")
                || trimmed.starts_with("Connection")
                || trimmed.starts_with("Совет")
                || trimmed.starts_with("Tip")
            {
                continue;
            }
            let rr = rect(net.left + 14, ry + row * 15, net.right - 14, ry + row * 15 + 15);
            let no_reply = trimmed.contains("нет ответа");
            let is_dns = !no_reply
                && trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
                && trimmed.matches('.').count() >= 3;
            let ip = if is_dns {
                trimmed.split_whitespace().next().unwrap_or("").to_string()
            } else {
                String::new()
            };
            let is_best = !ip.is_empty() && best.as_deref().map(|b| b == ip).unwrap_or(false);
            if is_dns {
                let id = format!("dns_pick:{}", ip);
                if ctx.is_hover(&id) || is_best {
                    ctx.round(rr, 6, CARD2, if ctx.is_hover(&id) { BORDER2 } else { BORDER });
                }
                ctx.zone(rr, &id);
            }
            let color = if is_best {
                GREEN
            } else if no_reply {
                ORANGE
            } else if !is_dns {
                MUTED
            } else if trimmed.contains("потерь:") {
                if trimmed.contains("потерь: 0%") { CYAN } else { YELLOW }
            } else {
                WHITE
            };
            let font = if is_best { f_med } else { f_small };
            ctx.text_l(rect(rr.left + 6, rr.top, rr.right - 6, rr.bottom), trimmed, font, color);
            row += 1;
        }
        if row == 0 {
            ctx.text_l(rect(net.left + 20, ry, net.right - 20, ry + 22), tr(en, "No report data.", "Отчёт пуст."), f_small, MUTED);
        }
    } else if st.net_testing {
        ctx.text_l(rect(net.left + 20, ry, net.right - 20, ry + 26), tr(en, "Probing DNS and ping (a few seconds)...", "Проверяем DNS и пинг (несколько секунд)..."), f_base, YELLOW);
        ctx.progress(net.left + 20, ry + 38, 260, 8, 60.0, CYAN);
    } else if let Some(note) = &st.dns_note {
        ctx.text_l(rect(net.left + 20, ry, net.right - 20, ry + 24), note, f_base, CYAN);
    } else {
        ctx.wrap(
            rect(net.left + 20, ry, net.right - 20, ry + 70),
            tr(
                en,
                "Нажмите «Проверить сеть и пинг»: покажем средний пинг и потери для DNS Казахстана и СНГ, лучший сервер окажется сверху. Кликните по строке, чтобы применить выбранный сервер, или верните исходный DNS из бэкапа.",
                "Press “Test network & ping”: average ping and loss for Kazakhstan & CIS DNS servers will be shown, fastest on top. Click a row to apply the chosen server, or restore the original DNS from backup.",
            ),
            f_small,
            MUTED,
        );
    }
}

fn paint_help(ctx: &mut PaintCtx, st: &State, cfg: &settings::Settings) {
    let en = cfg.lang_en;
    let f_tiny = ctx.fonts.tiny;
    let f_small = ctx.fonts.small;
    let f_med = ctx.fonts.med;
    let f_bold = ctx.fonts.bold;
    let disc = backup::DISCLAIMER.trim_start_matches('💬').trim_start();

    // Дисклеймер Suslik.
    let d = rect(CX, 80, CX + CW, 214);
    ctx.round(d, 14, CARD, ROSE);
    ctx.fill(&rect(d.left, d.top + 14, d.left + 4, d.bottom - 14), ROSE);
    ctx.text_l(rect(d.left + 18, d.top + 10, d.right - 18, d.top + 34), tr(en, "ЧЕСТНО ОТ РАЗРАБОТЧИКА SUSLIK", "HONESTLY FROM DEVELOPER SUSLIK"), f_small, ROSE);
    ctx.wrap(rect(d.left + 18, d.top + 38, d.right - 18, d.bottom - 10), disc, f_small, WHITE);

    // О программе + арт.
    let about = rect(CX, 224, CX + 392, 354);
    ctx.round(about, 13, CARD, BORDER);
    ctx.text_l(rect(about.left + 18, about.top + 10, about.right - 18, about.top + 32), tr(en, "О ПРОГРАММЕ", "ABOUT"), f_small, MUTED);
    ctx.text_l(rect(about.left + 18, about.top + 34, about.right - 18, about.top + 62), "GameMode", f_bold, WHITE);
    ctx.text_l(rect(about.left + 18, about.top + 62, about.right - 18, about.top + 84), tr(en, "Разработчик: Suslik • бесплатно навсегда", "Developer: Suslik • free forever"), f_small, ROSE);
    ctx.wrap(
        rect(about.left + 18, about.top + 86, about.right - 18, about.top + 108),
        tr(en, "Без рекламы, подписок и партнёрских ссылок.", "No ads, subscriptions or affiliate links."),
        f_tiny,
        MUTED,
    );
    let sha = audit::cached_sha256();
    ctx.text_l(
        rect(about.left + 18, about.bottom - 24, about.right - 18, about.bottom - 6),
        &format!("SHA-256: {}", short_chars(sha, 30)),
        f_tiny,
        DIM,
    );
    let art_r = rect(CX + 404, 224, CX + CW, 354);
    ctx.art(art_r, cfg.art_index);
    let _ = gdiplus::overlay(ctx.hdc, rect(art_r.left, art_r.bottom - 34, art_r.right, art_r.bottom), 0xB0090A16);
    let an = if en { ART_NAMES[cfg.art_index % 3].1 } else { ART_NAMES[cfg.art_index % 3].0 };
    ctx.text_l(rect(art_r.left + 12, art_r.bottom - 30, art_r.right - 120, art_r.bottom - 6), "GAMEMODE • DARK ANIME UI", f_tiny, WHITE);
    ctx.text_r(rect(art_r.right - 130, art_r.bottom - 30, art_r.right - 12, art_r.bottom - 6), an, f_tiny, CYAN);

    // Кнопки помощи.
    let bw = 268;
    let by1 = 366;
    let by2 = 406;
    ctx.button(rect(CX, by1, CX + bw, by2), tr(en, "Экспортировать отчёт", "Export report"), f_med, "ghost", "help_export");
    ctx.button(rect(CX + bw + 14, by1, CX + 2 * bw + 14, by2), tr(en, "Скопировать SHA-256", "Copy SHA-256"), f_med, "ghost", "help_sha");
    ctx.button(rect(CX + 2 * (bw + 14), by1, CX + CW, by2), tr(en, "Полный откат изменений", "Full rollback of changes"), f_med, "danger", "help_rollback");

    // Журнал действий.
    ctx.text_l(rect(CX, 418, CX + CW, 440), tr(en, "ЖУРНАЛ ДЕЙСТВИЙ • ПОСЛЕДНИЕ 8 ЗАПИСЕЙ", "ACTIVITY LOG • LAST 8 ENTRIES"), f_small, MUTED);
    let log = rect(CX, 446, CX + CW, 648);
    ctx.round(log, 13, CARD, BORDER);
    let recent = audit::recent(8);
    if recent.is_empty() {
        ctx.text_c(log, tr(en, "Журнал пока пуст.", "The log is empty."), f_med, MUTED);
    } else {
        for (i, line) in recent.iter().enumerate() {
            let col = if line.contains("ВЫКЛ") || line.contains("откат") { MUTED } else { WHITE };
            ctx.text_l(
                rect(log.left + 16, log.top + 10 + i as i32 * 23, log.right - 16, log.top + 30 + i as i32 * 23),
                &format!("{:02}  {}", i + 1, short_chars(line, 118)),
                f_tiny,
                col,
            );
        }
    }

    if let Some(p) = &st.audit_export {
        ctx.text_l(rect(CX, 656, CX + CW, 678), &format!("{}: {}", tr(en, "Отчёт", "Report"), p), f_tiny, CYAN);
    }
    if st.copied_sha {
        ctx.text_l(
            rect(CX, 678, CX + CW, 700),
            tr(en, "SHA-256 скопирован в буфер обмена", "SHA-256 copied to clipboard"),
            f_tiny,
            ROSE,
        );
    }
    ctx.wrap(
        rect(CX, 704, CX + CW, 732),
        tr(
            en,
            "Прозрачность: каждое действие записывается в журнал и аудит. Никакой телеметрии, рекламы и скрытых изменений.",
            "Transparency: every action is written to the log and audit. No telemetry, ads or hidden changes.",
        ),
        f_tiny,
        DIM,
    );
}

// ---------- Обработка кликов ----------
fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

fn parse_idx(id: &str, prefix: &str) -> Option<usize> {
    id.strip_prefix(prefix)?.parse::<usize>().ok()
}

fn do_backup(hwnd: HWND) {
    let ok = backup::create_backup(&crate::log);
    if ok {
        audit::record("Создан бэкап реестра Suslik и Точка восстановления");
        crate::log("Бэкап Suslik создан (Умница!)");
        let en = settings::get().lang_en;
        let mut st = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        st.backup_note = Some(
            tr(
                en,
                "Умница! Бэкап от Suslik создан и сохранён в папке Backups.",
                "Well done! Suslik's backup is saved in the Backups folder.",
            )
            .to_string(),
        );
        st.modal = Modal::Notice {
            title: tr(en, "Бэкап создан — умница!", "Backup created — well done!").to_string(),
            text: tr(
                en,
                "Реестр экспортирован в Backups, сохранены исходные значения параметров (suslik_source_values.txt) и создана Точка восстановления Windows. Откат и восстановление выполняются вручную по кнопке.",
                "The registry was exported to Backups, source values were saved (suslik_source_values.txt) and a Windows restore point was created. Rollback and restore are manual via buttons.",
            )
            .to_string(),
            kind: 0,
        };
        invalidate(hwnd);
    } else {
        crate::log("WARN: не удалось создать бэкап (UI)");
    }
}

fn toggle_tweak(hwnd: HWND, idx: usize) {
    let Some(def) = tweaks::TWEAKS.get(idx) else {
        return;
    };
    let cur = tweaks::is_enabled(def.id);
    let on = !cur;
    let _ = tweaks::set_enabled(def.id, on);
    crate::log(&format!("UI: оптимизация '{}' -> {}", def.id, if on { "ON" } else { "OFF" }));
    post_command(hwnd.0 as usize, IpcCommand::ReloadModules);
    invalidate(hwnd);
}

fn activate_profile(hwnd: HWND, i: usize) {
    let en = settings::get().lang_en;
    let label = match i {
        0 => tr(en, "Сбалансированный", "Balanced"),
        1 => tr(en, "Производительность", "Performance"),
        _ => tr(en, "Пользовательский", "Custom"),
    }
    .to_string();
    settings::update(|s| {
        s.profile = i.min(PROFILE_COUNT - 1);
        match i {
            0 => s.boosters = [true, false, false, false],
            1 => s.boosters = [true, true, true, false],
            _ => {}
        }
    });
    let hwnd_raw = hwnd.0 as usize;
    if i == 0 || i == 1 {
        let ids: Vec<String> = if i == 0 {
            tweaks::preset_light().into_iter().map(|s| s.to_string()).collect()
        } else {
            tweaks::preset_powerful().into_iter().map(|s| s.to_string()).collect()
        };
        start_preset_apply(hwnd_raw, ids, label.clone());
    } else {
        let mut st = st_slot().lock().unwrap_or_else(|e| e.into_inner());
        st.preset_status = Some(
            tr(
                en,
                "Пользовательский профиль: текущий набор без изменений",
                "Custom profile: current set unchanged",
            )
            .to_string(),
        );
        st.preset_busy = false;
        drop(st);
        post_command(hwnd_raw, IpcCommand::ReloadModules);
    }
    let msg = format!("Активирован профиль '{}'", label);
    crate::log(&msg);
    audit::record(&msg);
    invalidate(hwnd);
}

fn handle_startup_click(hwnd: HWND, id: &str) {
    let screen = st_slot().lock().map(|s| s.startup_screen).unwrap_or(0);
    match screen {
        0 => match id {
            "st_backup" => {
                let ok = backup::create_backup(&crate::log);
                if ok {
                    crate::log("Бэкап Suslik создан — Умница!");
                    if let Ok(mut st) = st_slot().lock() {
                        st.startup_screen = 2;
                        st.backup_note = Some("Умница! Бэкап от Suslik создан.".to_string());
                    }
                }
            }
            "st_progs" | "st_cancel" => {
                if let Ok(mut st) = st_slot().lock() {
                    st.startup_screen = 1;
                }
            }
            _ => {}
        },
        1 => {
            if let Some(i) = parse_idx(id, "st_prog:") {
                if let Some((_, url)) = backup::BACKUP_PROGRAMS.get(i) {
                    backup::open_url(url);
                }
            } else if id == "st_back" {
                if let Ok(mut st) = st_slot().lock() {
                    st.startup_screen = 0;
                }
            } else if id == "st_quit" {
                unsafe { PostQuitMessage(0) };
                return;
            }
        }
        _ => {
            if id == "st_continue" {
                if let Ok(mut st) = st_slot().lock() {
                    st.startup_screen = 3;
                    st.page = 0;
                }
                crate::log("Доступ к настройкам GameMode открыт (бэкап подтверждён)");
            }
        }
    }
    invalidate(hwnd);
}

fn handle_modal_click(hwnd: HWND, id: &str) {
    let modal = match st_slot().lock() {
        Ok(st) => st.modal.clone(),
        Err(_) => return,
    };
    match modal {
        Modal::None => {}
        Modal::GameSetup(idx) => match id {
            "modal_cancel" => {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            }
            "game_excl" => {
                if let Ok(mut st) = st_slot().lock() {
                    st.game_edit_excl = !st.game_edit_excl;
                }
            }
            "game_save" => {
                let (excl, preset) = match st_slot().lock() {
                    Ok(st) => (st.game_edit_excl, st.game_edit_preset),
                    Err(_) => return,
                };
                let _ = games::update(idx, excl, preset);
                let en = settings::get().lang_en;
                if let Ok(mut st) = st_slot().lock() {
                    st.games = games::list();
                    st.modal = Modal::None;
                    st.games_status = Some(
                        tr(en, "Настройки игры сохранены", "Game settings saved").to_string(),
                    );
                }
                crate::log(&format!("UI: настройки игры #{} сохранены (CPU0 off={}, preset={})", idx, excl, preset));
                audit::record("Изменены индивидуальные настройки игры");
            }
            _ => {
                if let Some(n) = parse_idx(id, "game_preset:") {
                    if let Ok(mut st) = st_slot().lock() {
                        st.game_edit_preset = n.min(2) as u8;
                    }
                }
            }
        },
        Modal::ConfirmTweak(idx) => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
                toggle_tweak(hwnd, idx);
                return;
            }
        }
        Modal::ConfirmDeleteGame(idx) => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                let name = games::list().get(idx).map(|g| g.name()).unwrap_or_default();
                let _ = games::remove(idx);
                let en = settings::get().lang_en;
                if let Ok(mut st) = st_slot().lock() {
                    st.games = games::list();
                    st.modal = Modal::None;
                    st.games_status = Some(if en {
                        format!("Removed from library: {}", name)
                    } else {
                        format!("Убрано из библиотеки: {}", name)
                    });
                }
                audit::record(&format!("Игра убрана из библиотеки: {}", name));
            }
        }
        Modal::ConfirmResetSettings => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                let keep_enabled = settings::get().game_mode_enabled;
                let def = settings::Settings::default();
                let new_auto = def.autostart;
                settings::update(|s| {
                    *s = def;
                    s.game_mode_enabled = keep_enabled;
                });
                let ok = settings::apply_autostart(new_auto);
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::Notice {
                        title: tr(settings::get().lang_en, "Настройки сброшены", "Settings reset").to_string(),
                        text: tr(
                            settings::get().lang_en,
                            "Параметры GameMode возвращены к значениям по умолчанию. Активные оптимизации не откатывались.",
                            "GameMode settings are back to defaults. Active optimizations were not rolled back.",
                        )
                        .to_string(),
                        kind: 0,
                    };
                    st.boost_note = None;
                }
                crate::log(&format!("UI: сброс настроек GameMode (autostart={})", ok));
                audit::record("Сброс настроек GameMode");
                update_ui_state(UI_ON.load(Ordering::Relaxed));
            }
        }
        Modal::ConfirmRollback => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::Notice {
                        title: tr(settings::get().lang_en, "Полный откат запущен", "Full rollback started").to_string(),
                        text: tr(
                            settings::get().lang_en,
                            "Изменения GameMode, оптимизаций и исходные значения из файла бэкапа (питание AC, реестр, Memory Compression, адаптер, добавленные исключения Defender, DNS) восстанавливаются. Через несколько секунд статус обновится на «ВЫКЛ».",
                            "GameMode/optimization changes and source values from the backup file (AC power, registry, Memory Compression, adapter, added Defender exclusions, DNS) are being restored. Status will update to OFF in a moment.",
                        )
                        .to_string(),
                        kind: 0,
                    };
                    st.defender_excl = false;
                    st.dns_note = Some(tr(
                        settings::get().lang_en,
                        "DNS восстановлен из бэкапа (если менялся)",
                        "DNS restored from backup (if changed)",
                    ).to_string());
                }
                post_command(hwnd.0 as usize, IpcCommand::FullRollback);
                crate::log("UI: запрошен полный откат изменений");
                return;
            }
        }
        Modal::ConfirmRecommended => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                    st.preset_busy = true;
                    st.preset_status = Some(tr(
                        settings::get().lang_en,
                        "Рекомендованные настройки: применение...",
                        "Recommended settings: applying...",
                    ).to_string());
                }
                let hwnd_raw = hwnd.0 as usize;
                audit::record("Подтверждено применение рекомендованных настроек");
                thread::spawn(move || {
                    let info = sysinfo::detect();
                    let ids: Vec<String> = sysinfo::recommended_tweaks(&info)
                        .into_iter()
                        .map(|s| s.to_string())
                        .collect();
                    let (done, _total) = tweaks::apply_ids(&ids, &crate::log);
                    let (sops, issues) = sysops::apply_recommended_sysops(info.ram_gb, &crate::log);
                    post_async(
                        hwnd_raw,
                        AsyncMsg::RecommendedDone { tweaks: done, sysops: sops, issues },
                    );
                });
                invalidate(hwnd);
                return;
            }
        }
        Modal::ConfirmDefender => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                let was_on = st_slot().lock().map(|s| s.defender_excl).unwrap_or(false);
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
                let hwnd_raw = hwnd.0 as usize;
                thread::spawn(move || {
                    let (on, added, removed) = if was_on {
                        let r = sysops::restore_defender_shader_exclusions(&crate::log);
                        (false, 0, r)
                    } else {
                        let a = sysops::apply_defender_shader_exclusions(&crate::log);
                        (true, a, 0)
                    };
                    post_async(hwnd_raw, AsyncMsg::DefenderDone { on, added, removed });
                });
                invalidate(hwnd);
                return;
            }
        }
        Modal::ConfirmDns(ip) => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                    st.dns_note = Some(tr(
                        settings::get().lang_en,
                        "Применяю DNS-сервер...",
                        "Applying DNS server...",
                    ).to_string());
                }
                let hwnd_raw = hwnd.0 as usize;
                let en = settings::get().lang_en;
                thread::spawn(move || {
                    let (ok, text) = match sysops::apply_dns(&ip, &crate::log) {
                        Ok(_detail) => (
                            true,
                            if en {
                                format!("DNS {} applied. Original DNS saved to Backups.", ip)
                            } else {
                                format!("DNS {} применён. Исходный DNS сохранён в Backups.", ip)
                            },
                        ),
                        Err(e) => (
                            false,
                            if en {
                                format!("Could not apply DNS {}: {}", ip, e)
                            } else {
                                format!("Не удалось применить DNS {}: {}", ip, e)
                            },
                        ),
                    };
                    post_async(hwnd_raw, AsyncMsg::DnsDone { ok, text });
                });
                invalidate(hwnd);
                return;
            }
        }
        Modal::ConfirmDnsRestore => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                    st.dns_note = Some(tr(
                        settings::get().lang_en,
                        "Возвращаю DNS из бэкапа...",
                        "Restoring DNS from backup...",
                    ).to_string());
                }
                let hwnd_raw = hwnd.0 as usize;
                let en = settings::get().lang_en;
                thread::spawn(move || {
                    let (ok, text) = match sysops::restore_dns(&crate::log) {
                        Ok(n) => (
                            true,
                            if en {
                                format!("Original DNS restored (interfaces: {})", n)
                            } else {
                                format!("Исходный DNS восстановлен (интерфейсов: {})", n)
                            },
                        ),
                        Err(e) => (
                            false,
                            if en {
                                format!("Could not restore DNS: {}", e)
                            } else {
                                format!("Не удалось вернуть DNS: {}", e)
                            },
                        ),
                    };
                    post_async(hwnd_raw, AsyncMsg::DnsDone { ok, text });
                });
                invalidate(hwnd);
                return;
            }
        }
        Modal::ConfirmRestoreSource => {
            if id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            } else if id == "modal_ok" {
                if let Ok(mut st) = st_slot().lock() {
                    let en = settings::get().lang_en;
                    st.modal = Modal::Notice {
                        title: tr(en, "Восстановление запущено", "Restore started").to_string(),
                        text: tr(
                            en,
                            "Исходные значения из файла Backups\\suslik_source_values.txt и активные оптимизации восстанавливаются. Через несколько секунд статус обновится.",
                            "Source values from Backups\\suslik_source_values.txt and active optimizations are being restored. Status will update in a moment.",
                        )
                        .to_string(),
                        kind: 0,
                    };
                    st.defender_excl = false;
                    st.dns_note = Some(tr(en, "DNS восстановлен из бэкапа (если менялся)", "DNS restored from backup (if changed)").to_string());
                }
                post_command(hwnd.0 as usize, IpcCommand::FullRollback);
                crate::log("UI: запрошено ручное восстановление из файла исходных значений");
                return;
            }
        }
        Modal::Notice { .. } => {
            if id == "modal_ok" || id == "modal_cancel" {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::None;
                }
            }
        }
    }
    invalidate(hwnd);
}

fn handle_click(hwnd: HWND, x: i32, y: i32) {
    let (id, modal_active, startup) = match st_slot().lock() {
        Ok(st) => {
            let id = st
                .zones
                .iter()
                .rev()
                .find(|z| hit(&z.rect, x, y))
                .map(|z| z.id.clone())
                .unwrap_or_default();
            (id, st.modal != Modal::None, st.startup_screen)
        }
        Err(_) => return,
    };
    if id.is_empty() {
        if let Ok(mut st) = st_slot().lock() {
            if st.search_focus {
                st.search_focus = false;
                invalidate(hwnd);
            }
        }
        return;
    }
    if startup <= STARTUP_LOCKED_MAX {
        handle_startup_click(hwnd, &id);
        return;
    }
    if modal_active {
        handle_modal_click(hwnd, &id);
        return;
    }

    let hwnd_raw = hwnd.0 as usize;
    let en = settings::get().lang_en;
    if id != "search" {
        if let Ok(mut st) = st_slot().lock() {
            st.search_focus = false;
        }
    }

    // Смена встроенного аниме-арта (3 PNG через GDI+).
    if id == "art_next" {
        let cfg = settings::update(|s| {
            s.art_index = (s.art_index + 1) % ART_PATHS.len();
        });
        crate::log(&format!("UI: смена арта -> {}", cfg.art_index % ART_PATHS.len()));
        invalidate(hwnd);
        return;
    }

    // Главный переключатель GameMode (шапка и плита на главной).
    if id == "hdr_toggle" || id == "home_toggle" {
        toggle_click();
        return;
    }

    // Рекомендованные настройки в 1 клик (с подтверждением).
    if id == "home_recommend" {
        if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::ConfirmRecommended;
        }
        invalidate(hwnd);
        return;
    }

    // Таймер наушников RS322 ROX: «Наушники заряжены».
    if id == "battery_reset" {
        reset_battery();
        invalidate(hwnd);
        return;
    }

    // Навигация по разделам.
    if let Some(i) = parse_idx(&id, "nav:") {
        if i < NAV_COUNT {
            if let Ok(mut st) = st_slot().lock() {
                st.page = i;
                st.opt_scroll = 0;
                st.games_scroll = 0;
                st.search_focus = false;
                st.hover.clear();
                if i == 2 {
                    refresh_custom_presets(&mut st);
                }
                if i == 4 {
                    st.games = games::list();
                }
            }
            if i == 3 {
                notify_clean_scan();
            }
        }
        invalidate(hwnd);
        return;
    }

    // Усилители.
    if let Some(i) = parse_idx(&id, "boost:") {
        if i < BOOSTER_COUNT {
            let cfg = settings::update(|s| {
                if let Some(b) = s.boosters.get_mut(i) {
                    *b = !*b;
                }
            });
            let now_on = cfg.boosters.get(i).copied().unwrap_or(false);
            let note = match i {
                0 => {
                    if now_on {
                        tr(
                            en,
                            "Питание сохранено как безопасная настройка: схема Windows не изменяется.",
                            "Power saved as a safe setting: the Windows power plan is not changed.",
                        )
                    } else {
                        tr(en, "Усилитель питания выключен.", "Power booster disabled.")
                    }
                }
                1 => {
                    if now_on {
                        tr(en, "CPU Affinity без CPU 0 включён для игр.", "CPU Affinity excluding CPU 0 is enabled for games.")
                    } else {
                        tr(en, "CPU Affinity без CPU 0 выключен.", "CPU Affinity excluding CPU 0 is disabled.")
                    }
                }
                2 => {
                    if now_on {
                        tr(en, "GPU Priority (MMCSS Games, GPU Priority=8) включён.", "GPU Priority (MMCSS Games, GPU Priority=8) is enabled.")
                    } else {
                        tr(en, "GPU Priority выключен.", "GPU Priority is disabled.")
                    }
                }
                _ => {
                    if now_on {
                        tr(
                            en,
                            "Core Parking OFF сохранён как безопасная настройка (Windows не меняется).",
                            "Core Parking OFF saved as a safe app setting (Windows is not changed).",
                        )
                    } else {
                        tr(en, "Core Parking OFF выключен.", "Core Parking OFF is disabled.")
                    }
                }
            };
            if let Ok(mut st) = st_slot().lock() {
                st.boost_note = Some(note.to_string());
            }
            let msg = format!("Усилитель #{}: {}", i + 1, if now_on { "ВКЛ" } else { "ВЫКЛ" });
            crate::log(&msg);
            audit::record(&msg);
            post_command(hwnd_raw, IpcCommand::ReloadModules);
        }
        invalidate(hwnd);
        return;
    }

    if let Some(i) = parse_idx(&id, "profile:") {
        if i < PROFILE_COUNT {
            activate_profile(hwnd, i);
        }
        return;
    }

    // Оптимизации и пресеты.
    if let Some(i) = parse_idx(&id, "opttab:") {
        if let Ok(mut st) = st_slot().lock() {
            st.opt_tab = i.min(1);
            st.opt_scroll = 0;
            st.search_focus = false;
            if st.opt_tab == 1 {
                refresh_custom_presets(&mut st);
            }
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "cat:") {
        if let Ok(mut st) = st_slot().lock() {
            st.filter_cat = i.min(4);
            st.opt_scroll = 0;
        }
        invalidate(hwnd);
        return;
    }
    if id == "search" {
        if let Ok(mut st) = st_slot().lock() {
            st.search_focus = true;
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "tw:") {
        if let Some(def) = tweaks::TWEAKS.get(i) {
            let on = tweaks::is_enabled(def.id);
            if def.level >= 3 && !on {
                if let Ok(mut st) = st_slot().lock() {
                    st.modal = Modal::ConfirmTweak(i);
                }
                invalidate(hwnd);
            } else {
                toggle_tweak(hwnd, i);
            }
        }
        return;
    }
    if let Some(i) = parse_idx(&id, "preset:") {
        if i <= 1 {
            let (ids, label): (Vec<String>, String) = if i == 0 {
                (
                    tweaks::preset_light().into_iter().map(|s| s.to_string()).collect(),
                    tr(en, "Лёгкий пресет", "Light preset").to_string(),
                )
            } else {
                (
                    tweaks::preset_powerful().into_iter().map(|s| s.to_string()).collect(),
                    tr(en, "Мощный пресет", "Powerful preset").to_string(),
                )
            };
            start_preset_apply(hwnd_raw, ids, label);
            audit::record("Запущено применение пресета оптимизаций");
        }
        invalidate(hwnd);
        return;
    }
    if id == "cpreset_new" {
        let saved = tweaks::save_custom_preset();
        if let Ok(mut st) = st_slot().lock() {
            refresh_custom_presets(&mut st);
            match &saved {
                Some(path) => {
                    let fname = path.rsplit('\\').next().unwrap_or(path).to_string();
                    st.preset_status = Some(if en {
                        format!("Preset saved: {}", fname)
                    } else {
                        format!("Пресет сохранён: {}", fname)
                    });
                }
                None => {
                    st.modal = Modal::Notice {
                        title: tr(en, "Пресет не сохранён", "Preset not saved").to_string(),
                        text: tr(
                            en,
                            "Не удалось записать JSON-файл в State\\presets. Проверьте права на папку GameMode.",
                            "Could not write the JSON file to State\\presets. Check permissions on the GameMode folder.",
                        )
                        .to_string(),
                        kind: 1,
                    };
                }
            }
        }
        if let Some(p) = &saved {
            crate::log(&format!("Пользовательский пресет сохранён: {}", p));
            audit::record("Создан пользовательский JSON-пресет");
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "cpapply:") {
        let picked = st_slot()
            .lock()
            .ok()
            .and_then(|st| st.custom.get(i).map(|c| (c.0.clone(), c.2.clone())));
        if let Some((name, ids)) = picked {
            start_preset_apply(hwnd_raw, ids, name);
            audit::record("Запущено применение пользовательского пресета");
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "cpdel:") {
        let file = st_slot()
            .lock()
            .ok()
            .and_then(|st| st.custom.get(i).map(|c| c.1.clone()));
        if let Some(file) = file {
            if tweaks::delete_custom_preset(&file) {
                if let Ok(mut st) = st_slot().lock() {
                    refresh_custom_presets(&mut st);
                    st.preset_status = Some(tr(en, "Пресет удалён", "Preset deleted").to_string());
                }
                crate::log(&format!("Пользовательский пресет удалён: {}", file));
                audit::record("Удалён пользовательский пресет");
            }
        }
        invalidate(hwnd);
        return;
    }
    if id == "reboot" {
        if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::Notice {
                title: tr(en, "Перезагрузка ПК", "Restart PC").to_string(),
                text: tr(
                    en,
                    "Автоматическая перезагрузка отключена правилами безопасности Suslik. Сохраните работу и перезагрузите Windows вручную: Пуск → Завершение работы → Перезагрузка. Все оптимизации сохранены и при необходимости откатятся.",
                    "Automatic restart is disabled by Suslik's safety rules. Save your work and restart Windows manually: Start → Power → Restart. All optimizations are saved and can be rolled back.",
                )
                .to_string(),
                kind: 1,
            };
        }
        audit::record("Нажата кнопка «Перезагрузить ПК» — показана безопасная памятка");
        invalidate(hwnd);
        return;
    }

    // Очистка.
    if id == "cleanall" || id == "home_boost" {
        let busy = st_slot().lock().map(|st| st.clean_busy.is_some()).unwrap_or(false);
        if busy {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::Notice {
                    title: tr(en, "Дождитесь очистки", "Cleanup in progress").to_string(),
                    text: tr(
                        en,
                        "Одна из категорий ещё очищается. Дождитесь её завершения и запустите ускорение снова.",
                        "One category is still being cleaned. Wait for it to finish and run the boost again.",
                    )
                    .to_string(),
                    kind: 1,
                };
            }
        } else {
            if let Ok(mut st) = st_slot().lock() {
                st.clean_status = Some(tr(en, "Ускорение запущено...", "Boost started...").to_string());
                st.clean_total = None;
            }
            if id == "cleanall" {
                audit::record("Запустить Все Ускорения");
            } else {
                audit::record("Запустить ускорение (Главная)");
            }
            crate::log(&format!("UI: {}", id));
            post_command(hwnd_raw, IpcCommand::CleanAll);
        }
        invalidate(hwnd);
        return;
    }
    if id == "cleanrescan" {
        if let Ok(mut st) = st_slot().lock() {
            st.clean_sizes = None;
        }
        notify_clean_scan();
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "cleanmode:") {
        let ext = i == 1;
        settings::update(|s| s.clean_extended = ext);
        if let Ok(mut st) = st_slot().lock() {
            st.clean_extended = ext;
            st.clean_sizes = None;
        }
        notify_clean_scan();
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "clean:") {
        if i < CLEAN_COUNT {
            let busy = st_slot().lock().map(|st| st.clean_busy.is_some()).unwrap_or(false);
            if !busy {
                start_item_clean(hwnd_raw, i);
            }
        }
        invalidate(hwnd);
        return;
    }

    // Библиотека игр.
    if id == "game_add" {
        if let Some(path) = games::pick_exe_dialog(hwnd.0 as isize) {
            let _ = games::add_path(&path);
            let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
            if let Ok(mut st) = st_slot().lock() {
                st.games = games::list();
                st.games_status = Some(if en {
                    format!("Added to library: {}", name)
                } else {
                    format!("Добавлено в библиотеку: {}", name)
                });
            }
            crate::log(&format!("UI: добавлена игра {}", path));
            audit::record("Добавлена игра в библиотеку");
        }
        invalidate(hwnd);
        return;
    }
    if id == "game_auto" {
        let already = match st_slot().lock() {
            Ok(mut st) => {
                if st.games_loading {
                    true
                } else {
                    st.games_loading = true;
                    st.games_status = Some(tr(en, "Автопоиск установленных игр...", "Auto-detecting installed games...").to_string());
                    false
                }
            }
            Err(_) => true,
        };
        if !already {
            thread::spawn(move || {
                let found = games::autodetect();
                post_async(hwnd_raw, AsyncMsg::AutoDetectDone(found));
            });
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "game_launch:") {
        let running = st_slot().lock().ok().and_then(|st| st.running_game.clone());
        if let Some(name) = running {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::Notice {
                    title: tr(en, "Игра уже запущена", "A game is already running").to_string(),
                    text: if en {
                        format!("«{}» ещё работает. Дождитесь выхода: GameMode выключится и откатит изменения автоматически.", name)
                    } else {
                        format!("«{}» ещё работает. Дождитесь выхода: GameMode выключится и откатит изменения автоматически.", name)
                    },
                    kind: 0,
                };
            }
        } else {
            start_game_launch(hwnd_raw, i);
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "game_cfg:") {
        if let Some(entry) = games::list().get(i).cloned() {
            if let Ok(mut st) = st_slot().lock() {
                st.game_edit_excl = entry.exclude_cpu0;
                st.game_edit_preset = entry.preset;
                st.modal = Modal::GameSetup(i);
            }
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "game_del:") {
        if i < games::list().len() {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::ConfirmDeleteGame(i);
            }
            invalidate(hwnd);
        }
        return;
    }
    if id.starts_with("gamecard:") {
        return;
    }

    // Бэкапы и восстановление.
    if id == "home_backup" || id == "backup_now" {
        do_backup(hwnd);
        return;
    }
    if id == "backup_restore" {
        if sysops::source_backup_exists() {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::ConfirmRestoreSource;
            }
        } else if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::Notice {
                title: tr(en, "Файл исходных значений не найден", "Source values file not found").to_string(),
                text: tr(
                    en,
                    "Сначала нажмите «Создать бэкап» — программа сохранит реестр, точку восстановления и исходные значения изменяемых параметров в Backups. Автоматического восстановления нет.",
                    "Press “Create backup” first — the app will save the registry, a restore point and source values of all modified parameters to Backups. There is no automatic restore.",
                )
                .to_string(),
                kind: 1,
            };
        }
        invalidate(hwnd);
        return;
    }
    if id == "backup_rstrui" {
        backup::open_restore_ui();
        audit::record("Открыто восстановление системы Windows (rstrui.exe)");
        crate::log("UI: открыт rstrui.exe");
        return;
    }
    if id == "backup_dism" {
        backup::run_integrity_check();
        audit::record("Запущена проверка DISM + SFC");
        if let Ok(mut st) = st_slot().lock() {
            st.backup_note = Some(tr(en, "Запущена проверка DISM + SFC (окно администратора).", "DISM + SFC scan started (administrator window).").to_string());
        }
        invalidate(hwnd);
        return;
    }
    if id == "backup_netreset" || id == "backup_safemode" {
        let is_net = id == "backup_netreset";
        if is_net {
            backup::open_settings_page("ms-settings:network-status");
            audit::record("Открыта памятка по сбросу сети (без автоматических изменений)");
        } else {
            backup::open_settings_page("ms-settings:recovery");
            audit::record("Открыта памятка по безопасному режиму (без автоматических изменений)");
        }
        let (title, text) = if is_net {
            (
                tr(en, "Сброс сети — безопасная памятка", "Network reset — safe memo"),
                tr(
                    en,
                    "Открыты штатные Параметры Windows → Сеть. Автоматический сброс сети, DNS и маршрутов запрещён правилами Suslik, чтобы не затронуть zapret. При необходимости нажмите «Сеть и Интернет → Дополнительные параметры сети → Сброс сети» вручную.",
                    "Windows Settings → Network is now open. Automatic reset of network, DNS and routes is forbidden by Suslik's rules so zapret is never affected. If needed, click “Network & Internet → Advanced network settings → Network reset” manually.",
                ),
            )
        } else {
            (
                tr(en, "Безопасный режим — безопасная памятка", "Safe Mode — safe memo"),
                tr(
                    en,
                    "Открыты Параметры Windows → Система → Восстановление. Автоматически менять загрузку запрещено правилами Suslik. При необходимости выберите «Перезагрузить сейчас» в разделе «Дополнительные параметры запуска», затем «Диагностика → Дополнительные параметры → Параметры загрузки → Безопасный режим» вручную.",
                    "Windows Settings → System → Recovery is now open. Changing boot options automatically is forbidden by Suslik's rules. If needed, choose “Restart now” under Advanced startup, then “Troubleshoot → Advanced options → Startup Settings → Safe Mode” manually.",
                ),
            )
        };
        if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::Notice { title: title.to_string(), text: text.to_string(), kind: 1 };
        }
        invalidate(hwnd);
        return;
    }
    if let Some(i) = parse_idx(&id, "site_b:") {
        if let Some((_, url)) = backup::BACKUP_PROGRAMS.get(i) {
            backup::open_url(url);
        }
        return;
    }
    if let Some(i) = parse_idx(&id, "site_g:") {
        if let Some((_, url)) = backup::GAME_PROGRAMS.get(i) {
            backup::open_url(url);
        }
        return;
    }

    // Настройки.
    if let Some(i) = parse_idx(&id, "lang:") {
        let new_en = i == 1;
        settings::update(|s| s.lang_en = new_en);
        crate::log(&format!("UI: язык интерфейса -> {}", if new_en { "English" } else { "Русский" }));
        update_ui_state(UI_ON.load(Ordering::Relaxed));
        invalidate(hwnd);
        return;
    }
    if id == "set_autostart" {
        let want = !settings::get().autostart;
        let ok = settings::apply_autostart(want);
        settings::update(|s| s.autostart = want);
        let ne = settings::get().lang_en;
        let text = if want {
            tr(ne, "Автозагрузка при старте Windows включена.", "Launch at Windows startup enabled.")
        } else {
            tr(ne, "Автозагрузка при старте Windows выключена.", "Launch at Windows startup disabled.")
        };
        let text = if ok { text.to_string() } else { tr(ne, "Не удалось изменить задачу автозагрузки.", "Could not update the autostart task.").to_string() };
        if let Ok(mut st) = st_slot().lock() {
            st.clean_status = Some(text.clone());
        }
        audit::record(&text);
        crate::log(&text);
        invalidate(hwnd);
        return;
    }
    if id == "set_min" {
        settings::update(|s| s.start_minimized = !s.start_minimized);
        invalidate(hwnd);
        return;
    }
    if id == "set_mingame" {
        settings::update(|s| s.minimize_on_game = !s.minimize_on_game);
        invalidate(hwnd);
        return;
    }
    if id == "set_defender" {
        if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::ConfirmDefender;
        }
        invalidate(hwnd);
        return;
    }
    if id == "set_hide_headset" {
        let cfg = settings::update(|s| s.hide_headset_widget = !s.hide_headset_widget);
        crate::log(&format!(
            "UI: виджет наушников {}",
            if cfg.hide_headset_widget { "скрыт" } else { "показан" }
        ));
        refresh_battery();
        invalidate(hwnd);
        return;
    }
    if id == "headset_h_dec" || id == "headset_h_inc" {
        let delta = if id == "headset_h_inc" { 5i32 } else { -5i32 };
        let cfg = settings::update(|s| {
            let cur = s.headset_hours.clamp(5, 100) as i32;
            s.headset_hours = (cur + delta).clamp(5, 100) as u32;
        });
        crate::log(&format!("UI: автономность наушников 2.4 ГГц = {} ч", cfg.headset_hours));
        audit::record(&format!("Автономность наушников 2.4 ГГц: {} ч", cfg.headset_hours));
        refresh_battery();
        invalidate(hwnd);
        return;
    }
    if id == "set_reset" {
        if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::ConfirmResetSettings;
        }
        invalidate(hwnd);
        return;
    }
    if id == "net_test" {
        notify_net_test();
        invalidate(hwnd);
        return;
    }
    if let Some(ip) = id.strip_prefix("dns_pick:") {
        if ip.parse::<std::net::Ipv4Addr>().is_ok() {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::ConfirmDns(ip.to_string());
            }
            invalidate(hwnd);
        }
        return;
    }
    if id == "net_apply_best" {
        let best = st_slot()
            .lock()
            .ok()
            .and_then(|st| st.net_report.as_deref().and_then(sysinfo::best_dns_from_report));
        if let Some(ip) = best {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::ConfirmDns(ip);
            }
        } else if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::Notice {
                title: tr(en, "Сначала выполните замер", "Run the ping test first").to_string(),
                text: tr(
                    en,
                    "Нажмите «Проверить сеть и пинг»: программа измерит задержку 12 DNS-серверов Казахстана и СНГ, а затем предложит применить самый быстрый.",
                    "Press “Test network & ping”: the app will probe 12 DNS servers in Kazakhstan & CIS and then offer to apply the fastest one.",
                )
                .to_string(),
                kind: 0,
            };
        }
        invalidate(hwnd);
        return;
    }
    if id == "net_dns_restore" {
        if sysops::has_dns_backup() {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::ConfirmDnsRestore;
            }
        } else if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::Notice {
                title: tr(en, "Резервная копия DNS не найдена", "DNS backup not found").to_string(),
                text: tr(
                    en,
                    "DNS ещё не менялся этой программой. При первом применении DNS исходные серверы автоматически сохраняются в Backups, после чего их можно вернуть этой кнопкой.",
                    "DNS has not been changed by this app yet. On the first apply, the original servers are saved to Backups automatically, and this button restores them.",
                )
                .to_string(),
                kind: 0,
            };
        }
        invalidate(hwnd);
        return;
    }

    // Аудит и помощь.
    if id == "audit_export" || id == "help_export" {
        let p = audit::export_report();
        if let Ok(mut st) = st_slot().lock() {
            st.audit_export = Some(p.clone());
        }
        crate::log(&format!("UI: отчёт экспортирован: {}", p));
        invalidate(hwnd);
        return;
    }
    if id == "audit_sha" || id == "help_sha" {
        let ok = audit::copy_to_clipboard(&audit::sha256_self());
        if let Ok(mut st) = st_slot().lock() {
            st.copied_sha = ok;
        }
        crate::log(&format!("UI: копирование SHA-256 -> {}", if ok { "OK" } else { "FAIL" }));
        invalidate(hwnd);
        return;
    }
    if id == "audit_rollback" || id == "help_rollback" {
        if let Ok(mut st) = st_slot().lock() {
            st.modal = Modal::ConfirmRollback;
        }
        invalidate(hwnd);
        return;
    }

    invalidate(hwnd);
}

// ---------- Асинхронные события ----------
fn handle_async(hwnd: HWND, msg: AsyncMsg) {
    let hwnd_raw = hwnd.0 as usize;
    let en = settings::get().lang_en;
    match msg {
        AsyncMsg::NetDone(report) => {
            if let Ok(mut st) = st_slot().lock() {
                st.net_testing = false;
                st.net_report = Some(report);
            }
            crate::log("UI: DNS-тест сети завершён");
            invalidate(hwnd);
        }
        AsyncMsg::CleanScan { sizes, extended } => {
            let mut retry = false;
            if let Ok(mut st) = st_slot().lock() {
                st.clean_scanning = false;
                let cur = settings::get().clean_extended;
                if extended == cur {
                    st.clean_sizes = Some(sizes);
                    st.clean_extended = extended;
                } else {
                    st.clean_sizes = None;
                    retry = true;
                }
            }
            if retry {
                notify_clean_scan();
            }
            invalidate(hwnd);
        }
        AsyncMsg::ItemCleaned { idx, freed } => {
            let mb = (freed / 1_048_576) as i64;
            let mut title = String::from("Очистка");
            if let Some(item) = cleaner::ITEMS.get(idx) {
                title = if en { item.1 } else { item.0 }.to_string();
            }
            if let Ok(mut st) = st_slot().lock() {
                st.clean_busy = None;
                if let Some(sizes) = st.clean_sizes.as_mut() {
                    if idx < CLEAN_COUNT {
                        sizes[idx] = 0;
                    }
                }
                st.clean_total = Some(st.clean_total.unwrap_or(0) + mb);
            }
            let text = format!("{}: {} ({})", title, tr(en, "очищено", "cleaned"), cleaner::format_size(freed));
            crate::log(&text);
            audit::record(&format!("Очистка: {} — {}", title, cleaner::format_size(freed)));
            show_clean_status(mb);
            notify_clean_scan();
        }
        AsyncMsg::PresetProgress { done, total } => {
            if let Ok(mut st) = st_slot().lock() {
                let label = st
                    .preset_status
                    .as_deref()
                    .and_then(|s| s.split_once(": "))
                    .map(|(l, _)| l.to_string())
                    .unwrap_or_else(|| tr(en, "Пресет", "Preset").to_string());
                st.preset_status = Some(format!("{}: {} {}/{}", label, tr(en, "Активировано", "Activated"), done, total));
                st.preset_busy = true;
            }
            invalidate(hwnd);
        }
        AsyncMsg::PresetDone { done, total } => {
            if let Ok(mut st) = st_slot().lock() {
                let label = st
                    .preset_status
                    .as_deref()
                    .and_then(|s| s.split_once(": "))
                    .map(|(l, _)| l.to_string())
                    .unwrap_or_else(|| tr(en, "Пресет", "Preset").to_string());
                st.preset_status = Some(format!("{}: {} {}/{}", label, tr(en, "Активировано", "Activated"), done, total));
                st.preset_busy = false;
            }
            crate::log(&format!("UI: пресет применён ({}/{})", done, total));
            audit::record("Пресет оптимизаций применён");
            post_command(hwnd_raw, IpcCommand::ReloadModules);
            invalidate(hwnd);
        }
        AsyncMsg::AutoDetectDone(found) => {
            if let Ok(mut st) = st_slot().lock() {
                st.games_loading = false;
                st.games = games::list();
                st.games_status = Some(if en {
                    format!("Auto-detect finished: {} new game(s) found", found)
                } else {
                    format!("Автопоиск завершён: найдено и добавлено {} игр(ы)", found)
                });
            }
            crate::log(&format!("UI: автопоиск игр завершён, найдено {}", found));
            audit::record(&format!("Автопоиск установленных игр: добавлено {}", found));
            invalidate(hwnd);
        }
        AsyncMsg::RecommendedDone { tweaks: tw, sysops: so, issues } => {
            if let Ok(mut st) = st_slot().lock() {
                st.preset_busy = false;
                st.preset_status = Some(if en {
                    format!("Recommended: {} tweaks + {} system blocks", tw, so)
                } else {
                    format!("Рекомендовано: {} твиков + {} системных блока", tw, so)
                });
                let mut body = if en {
                    format!(
                        "Applied recommended settings for your system: {} safe tweaks + {} system blocks (power AC, registry, Memory Compression, network adapter).\n\nSource values are saved to Backups\\suslik_source_values.txt. Reboot is suggested to finish applying: use Start → Power → Restart or the reboot memo on the Optimizations page.",
                        tw, so
                    )
                } else {
                    format!(
                        "Применены рекомендованные настройки под вашу систему: {} безопасных твиков + {} системных блока (питание AC, реестр, Memory Compression, сетевой адаптер).\n\nИсходные значения сохранены в Backups\\suslik_source_values.txt. Для полного применения рекомендуется перезагрузить ПК вручную: Пуск → Завершение работы → Перезагрузка либо памятка на странице «Оптимизации».",
                        tw, so
                    )
                };
                if !issues.is_empty() {
                    body.push_str(if en { "\n\nNotes: " } else { "\n\nПримечания: " });
                    body.push_str(&issues.join("; "));
                }
                st.modal = Modal::Notice {
                    title: tr(en, "Рекомендованные настройки применены", "Recommended settings applied").to_string(),
                    text: body,
                    kind: if issues.is_empty() { 0 } else { 1 },
                };
            }
            crate::log(&format!("UI: рекомендованные настройки применены (твиков {}, системных блоков {})", tw, so));
            audit::record(&format!("Применены рекомендованные настройки: твиков {}, системных блоков {}", tw, so));
            post_command(hwnd_raw, IpcCommand::ReloadModules);
            invalidate(hwnd);
        }
        AsyncMsg::DefenderDone { on, added, removed } => {
            if let Ok(mut st) = st_slot().lock() {
                st.defender_excl = on;
                let (title, text) = if on {
                    (
                        tr(en, "Исключения Defender обновлены", "Defender exclusions updated"),
                        if en {
                            format!("Added GPU shader folders: {}. Only existing paths were added; rollback removes only paths added by the app.", added)
                        } else {
                            format!("Добавлено папок шейдеров GPU: {}. Добавлялись только существующие пути; откат удалит только добавленное программой.", added)
                        },
                    )
                } else {
                    (
                        tr(en, "Исключения Defender восстановлены", "Defender exclusions restored"),
                        if en {
                            format!("Removed paths added by the app: {}. Your own exclusions are untouched.", removed)
                        } else {
                            format!("Удалено путей, добавленных программой: {}. Ваши собственные исключения не тронуты.", removed)
                        },
                    )
                };
                st.modal = Modal::Notice { title: title.to_string(), text: text.to_string(), kind: 0 };
            }
            crate::log(&format!("UI: Defender exclusions on={} added={} removed={}", on, added, removed));
            audit::record(&format!("Исключения шейдеров Defender: вкл={}, добавлено {}, удалено {}", on, added, removed));
            invalidate(hwnd);
        }
        AsyncMsg::DnsDone { ok, text } => {
            if let Ok(mut st) = st_slot().lock() {
                st.dns_note = Some(text.clone());
                st.modal = Modal::Notice {
                    title: tr(en, "Настройки DNS", "DNS settings").to_string(),
                    text,
                    kind: if ok { 0 } else { 1 },
                };
            }
            crate::log(&format!("UI: DNS операция ok={}", ok));
            invalidate(hwnd);
        }
        AsyncMsg::Notice { title, text, kind } => {
            if let Ok(mut st) = st_slot().lock() {
                st.modal = Modal::Notice { title, text, kind };
            }
            invalidate(hwnd);
        }
        AsyncMsg::GameStarted(name) => {
            if let Ok(mut st) = st_slot().lock() {
                st.running_game = Some(name.clone());
                st.games_status = Some(if en {
                    format!("Running: {} — GameMode is ON, settings applied", name)
                } else {
                    format!("Запущено: {} — GameMode включён, настройки применены", name)
                });
            }
            crate::log(&format!("UI: игра запущена: {}", name));
            audit::record(&format!("Запущена игра из библиотеки: {}", name));
            invalidate(hwnd);
        }
        AsyncMsg::GameEnded(name) => {
            if let Ok(mut st) = st_slot().lock() {
                st.running_game = None;
                st.games_status = Some(if en {
                    format!("Finished: {} — GameMode is OFF, changes rolled back", name)
                } else {
                    format!("Игра завершена: {} — GameMode выключен, изменения откачены", name)
                });
            }
            crate::log(&format!("UI: игра завершена: {}", name));
            audit::record(&format!("Игра завершена, выполнен откат: {}", name));
            invalidate(hwnd);
        }
        AsyncMsg::LaunchFailed(name) => {
            if let Ok(mut st) = st_slot().lock() {
                st.running_game = None;
                st.games_status = Some(if en {
                    format!("Failed to launch: {}", name)
                } else {
                    format!("Не удалось запустить: {}", name)
                });
                st.modal = Modal::Notice {
                    title: tr(en, "Не удалось запустить игру", "Could not launch the game").to_string(),
                    text: if en {
                        format!("«{}» не запустилась. Проверьте, что .exe существует и запускается вручную (возможно, нужны права администратора или лаунчер).", name)
                    } else {
                        format!("«{}» не запустилась. Проверьте, что .exe существует и запускается вручную (возможно, нужны права администратора или лаунчер).", name)
                    },
                    kind: 1,
                };
            }
            crate::log(&format!("UI: не удалось запустить игру {}", name));
            invalidate(hwnd);
        }
        AsyncMsg::MinimizeForGame => unsafe {
            let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE);
        },
    }
}

// ---------- Трей и экспортируемые функции ----------
fn apply_tray(is_on: bool, primary: Option<&str>) {
    let Ok(mut guard) = res_slot().lock() else {
        return;
    };
    let Some(r) = guard.as_mut() else {
        return;
    };
    unsafe {
        let hwnd = HWND(r.hwnd_raw as *mut c_void);
        let en = settings::get().lang_en;
        let base = if is_on {
            tr(en, "GameMode: ВКЛ", "GameMode: ON")
        } else {
            tr(en, "GameMode: ВЫКЛ", "GameMode: OFF")
        };
        let head = match primary {
            Some(p) => p.to_string(),
            None => base.to_string(),
        };
        let bs = battery_short(en);
        let tip = if bs.is_empty() {
            head
        } else {
            format!("{} | {}", head, bs)
        };
        let mut nid = notify_data(hwnd, if is_on { r.icon_on } else { r.icon_off }, &tip);
        nid.uFlags = NIF_ICON | NIF_TIP;
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        let flags = MF_BYCOMMAND | MF_STRING | if is_on { MF_CHECKED } else { MF_UNCHECKED };
        let label = wide(if is_on {
            tr(en, "GameMode: ВКЛ (выключить)", "GameMode: ON (turn off)")
        } else {
            tr(en, "GameMode: ВЫКЛ (включить)", "GameMode: OFF (turn on)")
        });
        let _ = ModifyMenuW(r.menu, 1, flags, 1, PCWSTR(label.as_ptr()));
        let bl = wide(&battery_menu_label());
        let _ = ModifyMenuW(r.menu, 5, MF_BYCOMMAND | MF_STRING, 5, PCWSTR(bl.as_ptr()));
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// Запускает таймер автономности при первом обнаружении 2.4 ГГц-наушников,
/// если файл состояния ещё не создан (чистая установка).
pub fn ensure_battery_timer() {
    if battery_used_hours().is_some() {
        return;
    }
    let _ = fs::create_dir_all(r"State");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if fs::write(BATTERY_STATE, now.to_string()).is_ok() {
        crate::log("Таймер автономности наушников запущен (файл состояния создан)");
        audit::record("Таймер автономности наушников запущен");
    }
}

pub fn refresh_battery() {
    let on = UI_ON.load(Ordering::Relaxed);
    let extra = st_slot().lock().ok().and_then(|st| st.clean_status.clone());
    apply_tray(on, extra.as_deref());
}

pub fn reset_battery() {
    let _ = fs::create_dir_all(r"State");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = fs::write(BATTERY_STATE, now.to_string());
    let hs = headset::snapshot();
    let name = if hs.device_name.is_empty() {
        "наушники".to_string()
    } else {
        hs.device_name
    };
    let cap = settings::get().headset_hours.clamp(5, 100);
    crate::log(&format!(
        "Таймер автономности сброшен: {} ({} ч, наушники заряжены)",
        name, cap
    ));
    audit::record(&format!(
        "Сброс таймера автономности {} ({} ч, «Наушники заряжены»)",
        name, cap
    ));
    refresh_battery();
}

pub fn post_command(hwnd_raw: usize, cmd: IpcCommand) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let _ = PostMessageW(Some(hwnd), WM_GAMEMODE_IPC, WPARAM(cmd as usize), LPARAM(0));
    }
}

pub fn toggle_click() {
    let locked = st_slot().lock().map(|st| st.startup_screen <= STARTUP_LOCKED_MAX).unwrap_or(true);
    if locked {
        return;
    }
    let hwnd = hwnd_raw();
    if hwnd == 0 {
        return;
    }
    let want_on = !UI_ON.load(Ordering::Relaxed);
    let cmd = if want_on { IpcCommand::On } else { IpcCommand::Off };
    crate::log(&format!(
        "UI: переключатель GameMode -> {} ({:?})",
        if want_on { "ВКЛ" } else { "ВЫКЛ" },
        cmd
    ));
    if let Ok(mut st) = st_slot().lock() {
        st.on = want_on;
    }
    update_ui_state(want_on);
    post_command(hwnd, cmd);
}

pub fn update_ui_state(is_on: bool) {
    UI_ON.store(is_on, Ordering::Relaxed);
    if let Ok(mut st) = st_slot().lock() {
        st.on = is_on;
    }
    let extra = st_slot().lock().ok().and_then(|st| st.clean_status.clone());
    apply_tray(is_on, extra.as_deref());
    let hwnd = hwnd_raw();
    if hwnd != 0 {
        invalidate(HWND(hwnd as *mut c_void));
    }
}

pub fn post_ui_state(is_on: bool) {
    let hwnd = hwnd_raw();
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd as *mut c_void)),
            WM_GAMEMODE_UI_STATE,
            WPARAM(if is_on { 1 } else { 0 }),
            LPARAM(0),
        );
    }
}

pub fn post_clean_status(freed_mb: i64) {
    let hwnd = hwnd_raw();
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd as *mut c_void)),
            WM_GAMEMODE_CLEAN_STATUS,
            WPARAM(freed_mb as usize),
            LPARAM(0),
        );
    }
}

pub fn show_clean_status(freed_mb: i64) {
    let en = settings::get().lang_en;
    let text = if freed_mb > 0 {
        if en { format!("Cleaned: +{} MB", freed_mb) } else { format!("Очищено: +{} МБ", freed_mb) }
    } else if en {
        format!("Cleaned: {:+} MB", freed_mb)
    } else {
        format!("Очищено: {:+} МБ", freed_mb)
    };
    if let Ok(mut st) = st_slot().lock() {
        st.clean_status = Some(text.clone());
        if st.clean_total.is_none() {
            st.clean_total = Some(freed_mb);
        }
    }
    let hwnd = hwnd_raw();
    if hwnd != 0 {
        unsafe {
            let _ = SetTimer(Some(HWND(hwnd as *mut c_void)), 3, 6000, None);
        }
    }
    apply_tray(UI_ON.load(Ordering::Relaxed), Some(&text));
}

pub fn clear_clean_status() {
    let hwnd = hwnd_raw();
    if hwnd != 0 {
        unsafe {
            let _ = KillTimer(Some(HWND(hwnd as *mut c_void)), 3);
        }
    }
    if let Ok(mut st) = st_slot().lock() {
        st.clean_status = None;
    }
    apply_tray(UI_ON.load(Ordering::Relaxed), None);
}

pub fn post_done() {
    let hwnd = hwnd_raw();
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_GAMEMODE_DONE, WPARAM(0), LPARAM(0));
    }
}

// ---------- Окно, сообщения, трей ----------
use windows::Win32::UI::WindowsAndMessaging::{HTCLIENT, SM_CXSCREEN, SM_CYSCREEN, WM_LBUTTONUP};

fn zone_at(x: i32, y: i32) -> String {
    st_slot()
        .lock()
        .ok()
        .and_then(|st| {
            st.zones
                .iter()
                .rev()
                .find(|z| hit(&z.rect, x, y))
                .map(|z| z.id.clone())
        })
        .unwrap_or_default()
}

fn load_icon(path: &str) -> HICON {
    unsafe {
        let wpath = wide(path);
        LoadImageW(None, PCWSTR(wpath.as_ptr()), IMAGE_ICON, 32, 32, LR_LOADFROMFILE)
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

fn show_tray_menu(hwnd: HWND) {
    let menu = match res_slot().lock() {
        Ok(g) => match g.as_ref() {
            Some(r) => r.menu,
            None => return,
        },
        Err(_) => return,
    };
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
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
            2 => post_command(hwnd_raw, IpcCommand::Clean),
            3 => post_command(hwnd_raw, IpcCommand::Show),
            4 => post_command(hwnd_raw, IpcCommand::Exit),
            5 => reset_battery(),
            _ => {}
        }
    }
}

pub fn on_tick(hwnd: HWND) {
    let live = metrics::get();
    let temp = live.gpu_temp_c;
    let mut auto_off = false;
    let mut show_warn = false;
    if let Ok(mut st) = st_slot().lock() {
        st.live = live;
        st.gpu_temp = temp;
        if temp > 85.0 {
            if temp >= 90.0 && st.on {
                if st.gpu_warn < 2 {
                    st.gpu_warn = 2;
                    auto_off = true;
                }
            } else if st.gpu_warn < 2 {
                st.gpu_warn = 1;
                show_warn = true;
            }
        } else if st.gpu_warn != 0 {
            st.gpu_warn = 0;
        }
    }
    if show_warn {
        crate::log(&format!("GPU перегрев: {:.0}°C (>85°C)", temp));
    }
    if auto_off {
        let msg = format!("GPU {:.0}°C (>=90°C): GameMode автоматически выключен", temp);
        crate::log(&msg);
        audit::record(&msg);
        post_command(hwnd.0 as usize, IpcCommand::AutoOff);
    }
    unsafe {
        if IsWindowVisible(hwnd).as_bool() {
            let screen = st_slot().lock().map(|s| s.startup_screen).unwrap_or(0);
            if screen > STARTUP_LOCKED_MAX {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

static REG_MSG: OnceLock<u32> = OnceLock::new();

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let reg_msg = *REG_MSG.get_or_init(|| unsafe {
        RegisterWindowMessageW(PCWSTR(wide("GameMode_SingleInstance_Command").as_ptr()))
    });
    if reg_msg != 0 && msg == reg_msg {
        post_command(
            hwnd.0 as usize,
            IpcCommand::from_u32(wparam.0 as u32).unwrap_or(IpcCommand::Toggle),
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
            handle_click(hwnd, x, y);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let new_hover = zone_at(x, y);
            let changed = match st_slot().lock() {
                Ok(mut st) => {
                    if st.hover != new_hover {
                        st.hover = new_hover;
                        true
                    } else {
                        false
                    }
                }
                Err(_) => false,
            };
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let changed = match st_slot().lock() {
                Ok(mut st) => {
                    if !st.hover.is_empty() {
                        st.hover.clear();
                        true
                    } else {
                        false
                    }
                }
                Err(_) => false,
            };
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut step = delta / 2;
            if step == 0 && delta != 0 {
                step = if delta > 0 { 10 } else { -10 };
            }
            let mut changed = false;
            if let Ok(mut st) = st_slot().lock() {
                if st.startup_screen > STARTUP_LOCKED_MAX && st.modal == Modal::None {
                    let maxs = st.max_scroll.max(0);
                    if st.page == 2 {
                        let next = (st.opt_scroll - step).clamp(0, maxs);
                        if next != st.opt_scroll {
                            st.opt_scroll = next;
                            changed = true;
                        }
                    } else if st.page == 4 {
                        let next = (st.games_scroll - step).clamp(0, maxs);
                        if next != st.games_scroll {
                            st.games_scroll = next;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let handled = match st_slot().lock() {
                Ok(mut st) => {
                    let active = st.startup_screen > STARTUP_LOCKED_MAX
                        && st.modal == Modal::None
                        && st.page == 2
                        && st.opt_tab == 0
                        && st.search_focus;
                    if active {
                        let ch = char::from_u32(wparam.0 as u32).unwrap_or('\0');
                        if ch == '\x08' {
                            st.search.pop();
                            st.opt_scroll = 0;
                            true
                        } else if ch.is_control() {
                            false
                        } else if st.search.chars().count() < 48 {
                            st.search.push(ch);
                            st.opt_scroll = 0;
                            true
                        } else {
                            true
                        }
                    } else {
                        false
                    }
                }
                Err(_) => false,
            };
            if handled {
                invalidate(hwnd);
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                let changed = match st_slot().lock() {
                    Ok(mut st) => {
                        let mut c = false;
                        if st.modal != Modal::None {
                            st.modal = Modal::None;
                            c = true;
                        }
                        if st.search_focus {
                            st.search_focus = false;
                            c = true;
                        }
                        c
                    }
                    Err(_) => false,
                };
                if changed {
                    invalidate(hwnd);
                }
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let modal = st_slot().lock().map(|st| st.modal.clone()).unwrap_or(Modal::None);
                match modal {
                    Modal::None => {
                        let changed = match st_slot().lock() {
                            Ok(mut st) => {
                                if st.search_focus {
                                    st.search_focus = false;
                                    true
                                } else {
                                    false
                                }
                            }
                            Err(_) => false,
                        };
                        if changed {
                            invalidate(hwnd);
                        }
                    }
                    Modal::GameSetup(_) => handle_modal_click(hwnd, "game_save"),
                    _ => handle_modal_click(hwnd, "modal_ok"),
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                let mut pt = POINT::default();
                unsafe {
                    if GetCursorPos(&mut pt).is_ok() {
                        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                        if !zone_at(pt.x, pt.y).is_empty() {
                            if let Ok(hand) = LoadCursorW(None, IDC_HAND) {
                                SetCursor(Some(hand));
                                return LRESULT(1);
                            }
                        }
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SIZE => {
            // SIZE_MINIMIZED == 1: сворачивание в трей вместо панели задач.
            if wparam.0 == 1 {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let ptr = lparam.0 as *mut MINMAXINFO;
            if !ptr.is_null() {
                unsafe {
                    let mmi = &mut *ptr;
                    let mut wr = rect(0, 0, CLIENT_W, CLIENT_H);
                    let _ = AdjustWindowRectEx(&mut wr, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0));
                    mmi.ptMinTrackSize.x = wr.right - wr.left;
                    mmi.ptMinTrackSize.y = wr.bottom - wr.top;
                }
            }
            LRESULT(0)
        }
        WM_TRAYICON => {
            match lparam.0 as u32 {
                WM_LBUTTONUP => show_window(hwnd),
                WM_RBUTTONUP => show_tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u32;
            let hwnd_raw = hwnd.0 as usize;
            match id {
                1 => toggle_click(),
                2 => post_command(hwnd_raw, IpcCommand::Clean),
                3 => post_command(hwnd_raw, IpcCommand::Show),
                4 => post_command(hwnd_raw, IpcCommand::Exit),
                5 => reset_battery(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let locked = st_slot()
                .lock()
                .map(|st| st.startup_screen <= STARTUP_LOCKED_MAX)
                .unwrap_or(false);
            if locked {
                unsafe { PostQuitMessage(0) };
            } else {
                post_command(hwnd.0 as usize, IpcCommand::Exit);
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => {
            post_command(hwnd.0 as usize, IpcCommand::Exit);
            LRESULT(1)
        }
        WM_ENDSESSION => {
            post_command(hwnd.0 as usize, IpcCommand::Exit);
            LRESULT(0)
        }
        WM_ASYNC => {
            if lparam.0 != 0 {
                let boxed = unsafe { Box::from_raw(lparam.0 as *mut AsyncMsg) };
                handle_async(hwnd, *boxed);
            }
            LRESULT(0)
        }
        WM_GAMEMODE_IPC | WM_GAMEMODE_UI_STATE | WM_GAMEMODE_DONE | WM_GAMEMODE_CLEAN_STATUS => {
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn create_ui() -> Option<HWND> {
    unsafe {
        let cls = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: HINSTANCE::default(),
            lpszClassName: CLASS_NAME,
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            ..Default::default()
        };
        if RegisterClassW(&cls) == 0 {
            crate::log("FATAL: RegisterClassW failed");
            return None;
        }

        let style = WS_OVERLAPPEDWINDOW;
        let exstyle = WINDOW_EX_STYLE(0);
        let mut wr = rect(0, 0, CLIENT_W, CLIENT_H);
        let _ = AdjustWindowRectEx(&mut wr, style, false, exstyle);
        let ww = (wr.right - wr.left).max(CLIENT_W);
        let wh = (wr.bottom - wr.top).max(CLIENT_H);
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let x = ((sw - ww) / 2).max(0);
        let y = ((sh - wh) / 2).max(0);
        let hwnd = CreateWindowExW(
            exstyle,
            CLASS_NAME,
            WINDOW_TITLE,
            style,
            x,
            y,
            ww,
            wh,
            None,
            None,
            None,
            None,
        )
        .ok()?;

        let cfg = settings::get();
        let en = cfg.lang_en;

        // Постоянное меню трея (пункты 1, 5 обновляются в apply_tray).
        let menu = CreatePopupMenu().ok()?;
        let l1 = wide(if en {
            "GameMode: OFF (enable)"
        } else {
            "GameMode: ВЫКЛ (включить)"
        });
        let l2 = wide(tr(en, "Очистить память", "Clean RAM"));
        let l3 = wide(tr(en, "Показать окно", "Show window"));
        let l4 = wide(tr(en, "Выход", "Exit"));
        let l5 = wide(&battery_menu_label());
        let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(l1.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(l2.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(l3.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 5, PCWSTR(l5.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, 4, PCWSTR(l4.as_ptr()));

        let icon_off = load_icon(ICON_OFF_PATH);
        let icon_on = load_icon(ICON_ON_PATH);

        let startup_screen = if backup::has_backup() {
            crate::log("Вижу, у вас уже есть бэкап от программы разработчика Suslik! Доступ к настройкам открыт.");
            3
        } else {
            crate::log("Бэкап Suslik не найден — показан стартовый экран защиты");
            0
        };
        let backup_note = if startup_screen > STARTUP_LOCKED_MAX {
            Some("Вижу, у вас уже есть бэкап от разработчика Suslik!".to_string())
        } else {
            None
        };
        let games_list = games::list();
        let live = metrics::get();
        if let Ok(mut st) = st_slot().lock() {
            *st = State::default();
            st.startup_screen = startup_screen;
            st.backup_note = backup_note;
            st.clean_extended = cfg.clean_extended;
            st.games = games_list;
            st.live = live;
            st.gpu_temp = live.gpu_temp_c;
            st.defender_excl = sysops::defender_added_count() > 0;
            refresh_custom_presets(&mut st);
        }

        {
            let mut guard = res_slot().lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(Resources {
                hwnd_raw: hwnd.0 as usize,
                icon_on,
                icon_off,
                menu,
            });
        }

        let tip = format!(
            "{} | {}",
            tr(en, "GameMode: ВЫКЛ", "GameMode: OFF"),
            battery_short(en)
        );
        let nid = notify_data(hwnd, icon_off, &tip);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let _ = SetTimer(Some(hwnd), 1, 250, None);
        let _ = SetTimer(Some(hwnd), 2, 30_000, None);
        let _ = SetTimer(Some(hwnd), 4, 60_000, None);
        let _ = SetTimer(Some(hwnd), 5, 1000, None);

        let watch_mode = std::env::args().any(|a| a.eq_ignore_ascii_case("--watch"));
        let start_hidden = startup_screen > STARTUP_LOCKED_MAX && (watch_mode || cfg.start_minimized);
        if !start_hidden {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
        }
        apply_tray(false, None);
        Some(hwnd)
    }
}

pub fn show_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}
