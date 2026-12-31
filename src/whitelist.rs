// Строгий WhiteList: эти процессы и службы GameMode никогда не завершает,
// не замораживает (Suspend), не трогает по приоритету и не чистит по working set.
// Реестр (MinAnimate, горячие клавиши) и сетевые/энергетические настройки не меняются вообще.

const EXACT_PROCESSES: &[&str] = &[
    // Stardock Fences и мои рамки myFences
    "fences.exe",
    "desktopdock.exe",
    "myfences.exe",
    "myfences.wpf.exe",
    "desktoplock.exe",
    "desktopdock64.exe",
    // Скриншоты и уведомления
    "snippingtool.exe",
    "screenclippinghost.exe",
    "snapix.exe",
    // Живые обои Wallpaper Engine
    "wallpaper64.exe",
    "wallpaper32.exe",
    "wallpaperservice64.exe",
    "webwallpaper32.exe",
    "webwallpaper64.exe",
    "wallpaper_engine.exe",
    // Системные процессы Windows
    "explorer.exe",
    "dwm.exe",
    "svchost.exe",
    "csrss.exe",
    "system",
    "memory compression",
    "audiodg.exe",
    "peace.exe",
    "discord.exe",
    // Мои Rust-утилиты
    "rustyfiles.exe",
    "argus.exe",
    "gameboost.exe",
    // Защита самого твикера и окружения
    "gamemode.exe",
    "opencode.exe",
    "powershell.exe",
    "pwsh.exe",
    "nvidia-smi.exe",
    "nvcontainer.exe",
    "steam.exe",
    "aikomateguard.exe",
    "desktopgirl.exe",
    "windhawk.exe",
];

const SUBSTRING_PROCESSES: &[&str] = &[
    "myfences",
    "fences",
    "desktopdock",
    "snapix",
    "wallpaper",
    "rustyfiles",
    "gameboost",
    "argus",
    "opencode",
    "peace",
    "nvidia",
    "aikomateguard",
    "desktopgirl",
];

const PROTECTED_SERVICES: &[&str] = &[
    "wpnsvc",
    "wpnservice",
    "zapret",
    "windefend",
    "audiosrv",
    "rpcss",
    "dcomlaunch",
    "wallpaperengineservice",
    "myfenceswpfa utostart",
];

pub fn is_protected_process(name: &str) -> bool {
    let n = name.to_lowercase();
    if EXACT_PROCESSES.contains(&n.as_str()) {
        return true;
    }
    SUBSTRING_PROCESSES.iter().any(|p| n.contains(p))
}

pub fn is_protected_service(name: &str) -> bool {
    let n = name.to_lowercase();
    PROTECTED_SERVICES.iter().any(|p| n.contains(p))
}

/// Тяжёлые фоновые процессы, у которых безопасно сбросить рабочий набор
/// (только вне WhiteList и только если это не игровой процесс).
pub fn is_heavy_background(name: &str) -> bool {
    if is_protected_process(name) {
        return false;
    }
    let n = name.to_lowercase();
    [
        "chrome.exe",
        "msedge.exe",
        "yandex.exe",
        "yandexbrowser.exe",
        "browser.exe",
        "steamwebhelper.exe",
        "epicwebhelper.exe",
        "telegram.exe",
        "code.exe",
        "obs64.exe",
        "python.exe",
        "pythonw.exe",
        "bionic.exe",
        "lms.exe",
        "comfyui",
        "fish_tts",
        "f5_tts",
        "node.exe",
    ]
    .iter()
    .any(|p| n.contains(p))
}

/// Фоновые ИИ-движки и ассистенты, которые приглушаются при включении GameMode.
pub fn is_background_ai(name: &str) -> bool {
    if is_protected_process(name) {
        return false;
    }
    let n = name.to_lowercase();
    [
        "bionic.exe",
        "lms.exe",
        "comfyui",
        "fish_tts",
        "f5_tts",
        "ollama.exe",
        "pythonw.exe",
    ]
    .iter()
    .any(|p| n.contains(p))
}
