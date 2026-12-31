// Настройки GameMode (RU/EN, автозагрузка, профиль, усилители, аниме-арт, режим очистки).
// Хранятся в State\settings.ini — простой и устойчивый формат без внешних зависимостей.

use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const STATE_DIR: &str = r"State";
const SETTINGS_FILE: &str = "settings.ini";

#[derive(Clone, Debug)]
pub struct Settings {
    pub lang_en: bool,
    pub autostart: bool,
    pub start_minimized: bool,
    pub minimize_on_game: bool,
    pub art_index: usize,
    pub profile: usize,
    pub boosters: [bool; 4],
    pub clean_extended: bool,
    pub game_mode_enabled: bool,
    pub headset_hours: u32,
    pub hide_headset_widget: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang_en: false,
            autostart: true,
            start_minimized: false,
            minimize_on_game: true,
            art_index: 0,
            profile: 0,
            boosters: [false, false, true, false],
            clean_extended: false,
            game_mode_enabled: false,
            headset_hours: 20,
            hide_headset_widget: false,
        }
    }
}

impl Settings {
    fn from_text(txt: &str) -> Self {
        let mut s = Self::default();
        for line in txt.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            match k {
                "lang_en" => s.lang_en = v == "1" || v == "true",
                "autostart" => s.autostart = v == "1" || v == "true",
                "start_minimized" => s.start_minimized = v == "1" || v == "true",
                "minimize_on_game" => s.minimize_on_game = v == "1" || v == "true",
                "art_index" => s.art_index = v.parse::<usize>().unwrap_or(0) % 3,
                "profile" => s.profile = v.parse::<usize>().unwrap_or(0) % 3,
                "booster0" => s.boosters[0] = v == "1" || v == "true",
                "booster1" => s.boosters[1] = v == "1" || v == "true",
                "booster2" => s.boosters[2] = v == "1" || v == "true",
                "booster3" => s.boosters[3] = v == "1" || v == "true",
                "clean_extended" => s.clean_extended = v == "1" || v == "true",
                "game_mode_enabled" => s.game_mode_enabled = v == "1" || v == "true",
                "headset_hours" => s.headset_hours = v.parse::<u32>().unwrap_or(20).clamp(5, 100),
                "hide_headset_widget" => s.hide_headset_widget = v == "1" || v == "true",
                _ => {}
            }
        }
        s
    }

    fn to_text(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        format!(
            "lang_en={}\nautostart={}\nstart_minimized={}\nminimize_on_game={}\nart_index={}\nprofile={}\nbooster0={}\nbooster1={}\nbooster2={}\nbooster3={}\nclean_extended={}\ngame_mode_enabled={}\nheadset_hours={}\nhide_headset_widget={}\n",
            b(self.lang_en),
            b(self.autostart),
            b(self.start_minimized),
            b(self.minimize_on_game),
            self.art_index % 3,
            self.profile % 3,
            b(self.boosters[0]),
            b(self.boosters[1]),
            b(self.boosters[2]),
            b(self.boosters[3]),
            b(self.clean_extended),
            b(self.game_mode_enabled),
            self.headset_hours.clamp(5, 100),
            b(self.hide_headset_widget)
        )
    }

    pub fn save(&self) {
        let _ = fs::create_dir_all(STATE_DIR);
        let _ = fs::write(PathBuf::from(STATE_DIR).join(SETTINGS_FILE), self.to_text());
    }
}

static SETTINGS: OnceLock<Mutex<Settings>> = OnceLock::new();

fn slot() -> &'static Mutex<Settings> {
    SETTINGS.get_or_init(|| {
        let loaded = fs::read_to_string(PathBuf::from(STATE_DIR).join(SETTINGS_FILE))
            .map(|t| Settings::from_text(&t))
            .unwrap_or_default();
        Mutex::new(loaded)
    })
}

pub fn get() -> Settings {
    slot().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn update<F: FnOnce(&mut Settings)>(f: F) -> Settings {
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard);
    guard.art_index %= 3;
    guard.profile %= 3;
    guard.headset_hours = guard.headset_hours.clamp(5, 100);
    guard.save();
    guard.clone()
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn schtasks(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("C:\\Windows\\System32\\schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn task_exists() -> bool {
    schtasks(&["/Query", "/TN", "GameAutoWatch_AutoStart"])
}

/// Включение/выключение автозагрузки через планировщик задач (задача GameAutoWatch_AutoStart).
pub fn apply_autostart(enable: bool) -> bool {
    let task = "GameAutoWatch_AutoStart";
    if task_exists() {
        let ok = schtasks(&["/Change", "/TN", task, if enable { "/ENABLE" } else { "/DISABLE" }]);
        if ok {
            return true;
        }
    }
    if enable {
        let script = r"Configure-Autostart.ps1";
        let _ = crate::run_quiet(
            "pwsh.exe",
            &["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
        );
        task_exists()
    } else {
        schtasks(&["/Delete", "/TN", task, "/F"]) || !task_exists()
    }
}

pub fn is_autostart_enabled() -> bool {
    task_exists()
}
