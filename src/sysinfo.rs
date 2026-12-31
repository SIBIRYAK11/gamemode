// Автоопределение характеристик ПК и сетевая диагностика (только чтение).

use std::sync::OnceLock;

use windows::core::PCSTR;
use windows::Win32::System::LibraryLoader::GetProcAddress;

use crate::{memory, run_quiet};

#[derive(Clone, Debug)]
pub struct SystemInfo {
    pub device: &'static str,
    pub is_laptop: bool,
    pub os: String,
    pub os_kind: &'static str,
    pub cpu: String,
    pub gpu: String,
    pub ram_gb: f64,
    pub net: String,
    pub adapter: String,
    pub power_plan: String,
}

impl SystemInfo {
    pub fn device_label(&self, en: bool) -> &'static str {
        if self.is_laptop {
            if en { "Laptop" } else { "Ноутбук" }
        } else if en {
            "Desktop PC"
        } else {
            "Стационарный ПК"
        }
    }
}

#[repr(C)]
struct OsVersionInfoW {
    dw_os_version_size: u32,
    dw_major_version: u32,
    dw_minor_version: u32,
    dw_build_number: u32,
    dw_platform_id: u32,
    sz_csd_version: [u16; 128],
}

#[repr(C)]
#[derive(Default)]
struct SystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    reserved: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn power_status() -> Option<SystemPowerStatus> {
    let dll = wide("kernel32.dll");
    let name = b"GetSystemPowerStatus\0";
    unsafe {
        let m = windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::PCWSTR(dll.as_ptr())).ok()?;
        let f = GetProcAddress(m, PCSTR(name.as_ptr()))?;
        let func: unsafe extern "system" fn(*mut SystemPowerStatus) -> i32 =
            std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(f);
        let mut st = SystemPowerStatus::default();
        if func(&mut st) == 0 {
            return None;
        }
        Some(st)
    }
}

fn has_battery() -> bool {
    let Some(st) = power_status() else {
        return false;
    };
    // 0x80 = BATTERY_FLAG_NO_BATTERY
    st.battery_flag != 0x80 && st.battery_life_percent != 255
}

/// true, если это стационарный ПК или ноутбук подключён к сети.
pub fn is_on_ac_or_desktop() -> bool {
    let Some(st) = power_status() else {
        return true;
    };
    if st.battery_flag == 0x80 || st.battery_life_percent == 255 {
        return true;
    }
    st.ac_line_status == 1
}

fn chassis_is_laptop() -> bool {
    let out = crate::run_quiet(
        "pwsh.exe",
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-CimInstance Win32_SystemEnclosure -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty ChassisTypes) -join ','",
        ],
    )
    .unwrap_or_default();
    for part in out.trim().split(',') {
        if let Ok(code) = part.trim().parse::<u32>() {
            if matches!(code, 8 | 9 | 10 | 11 | 12 | 14 | 18 | 21 | 30 | 31 | 32) {
                return true;
            }
        }
    }
    false
}

fn is_laptop() -> bool {
    has_battery() || chassis_is_laptop()
}

fn is_wine() -> bool {
    let dll = wide("ntdll.dll");
    unsafe {
        let Ok(m) = windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::PCWSTR(dll.as_ptr())) else {
            return false;
        };
        GetProcAddress(m, PCSTR(b"wine_get_version\0".as_ptr())).is_some()
    }
}

impl Default for OsVersionInfoW {
    fn default() -> Self {
        Self {
            dw_os_version_size: 0,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0; 128],
        }
    }
}

fn os_name() -> (String, &'static str) {
    let wine = is_wine();
    let mut build = 0u32;
    let dll = wide("ntdll.dll");
    unsafe {
        if let Ok(m) = windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::PCWSTR(dll.as_ptr())) {
            if let Some(f) = GetProcAddress(m, PCSTR(b"RtlGetVersion\0".as_ptr())) {
                let func: unsafe extern "system" fn(*mut OsVersionInfoW) -> i32 =
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(f);
                let mut v = OsVersionInfoW {
                    dw_os_version_size: std::mem::size_of::<OsVersionInfoW>() as u32,
                    ..Default::default()
                };
                if func(&mut v) == 0 && v.dw_major_version >= 10 {
                    build = v.dw_build_number;
                }
            }
        }
    }
    if wine {
        let label = if build > 0 {
            format!("Linux/Wine (Windows build {})", build)
        } else {
            "Linux/Wine".to_string()
        };
        return (label, "wine");
    }
    if build >= 22000 {
        (format!("Windows 11 (build {})", build), "win11")
    } else if build > 0 {
        (format!("Windows 10 (build {})", build), "win10")
    } else {
        ("Windows 10/11".to_string(), "win11")
    }
}

fn adapter_info() -> (String, String) {
    let out = run_quiet(
        "pwsh.exe",
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$a = Get-NetAdapter | Where-Object {$_.Status -eq 'Up'} | Select-Object -First 1; if ($a) { \"$($a.Name)|$($a.InterfaceType)\" }",
        ],
    )
    .unwrap_or_default();
    let line = out.trim().lines().last().unwrap_or("").trim();
    let (name, itype) = match line.split_once('|') {
        Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
        None => (String::new(), String::new()),
    };
    let kind = if itype.contains("Wireless") || itype == "71" {
        "Wi-Fi".to_string()
    } else if itype.contains("Ethernet") || itype == "6" {
        "Кабель Ethernet".to_string()
    } else if itype.is_empty() {
        "Не подключено".to_string()
    } else {
        itype
    };
    let label = if name.is_empty() {
        kind
    } else if kind == "Не подключено" {
        name.clone()
    } else {
        format!("{} ({})", name, kind)
    };
    (name, label)
}

fn active_power_plan() -> String {
    let out = run_quiet("powercfg.exe", &["/getactivescheme"]).unwrap_or_default();
    let line = out.trim();
    if let (Some(a), Some(b)) = (line.rfind('('), line.rfind(')')) {
        if b > a + 1 {
            let name = line[a + 1..b].trim();
            if !name.is_empty() {
                return name.to_string();
            }
        }
    }
    if line.is_empty() {
        "Неизвестно".to_string()
    } else {
        line.to_string()
    }
}

pub fn detect() -> SystemInfo {
    static CACHE: OnceLock<SystemInfo> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let cpu = crate::state::reg_read_sz_path(
                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
                "ProcessorNameString",
            )
            .unwrap_or_else(|| "Unknown CPU".to_string());
            let gpu = crate::state::reg_read_sz_path(
                r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000",
                "DriverDesc",
            )
            .unwrap_or_else(|| "Unknown GPU".to_string());
            let ram_gb = memory::memory_status().map(|m| m.total_gb).unwrap_or(0.0);
            let laptop = is_laptop();
            let (os, os_kind) = os_name();
            let (adapter, net) = adapter_info();
            let power_plan = active_power_plan();
            SystemInfo {
                device: if laptop { "Ноутбук" } else { "Стационарный ПК" },
                is_laptop: laptop,
                os,
                os_kind,
                cpu: cpu.trim().to_string(),
                gpu: gpu.trim().to_string(),
                ram_gb,
                net,
                adapter,
                power_plan,
            }
        })
        .clone()
}

/// Лучшие публичные DNS для Казахстана и СНГ + глобальные, с региональными узлами.
pub const DNS_SERVERS: [(&str, &str); 12] = [
    ("1.1.1.1", "Cloudflare"),
    ("1.0.0.1", "Cloudflare"),
    ("8.8.8.8", "Google"),
    ("8.8.4.4", "Google"),
    ("77.88.8.8", "Яндекс DNS"),
    ("77.88.8.1", "Яндекс DNS"),
    ("77.88.8.7", "Яндекс Safe"),
    ("9.9.9.9", "Quad9"),
    ("212.154.168.1", "Казахтелеком DNS 1"),
    ("212.154.168.2", "Казахтелеком DNS 2"),
    ("2.132.110.103", "Megaline Алматы 1"),
    ("2.132.146.101", "Megaline Алматы 2"),
];

/// Диагностика DNS: реальный пинг и потери по списку серверов, без изменения сети.
pub fn analyze_network(log: &dyn Fn(&str)) -> String {
    let info = detect();
    let mut lines = vec![format!("Подключение: {}", info.net)];
    if info.net.contains("Wi-Fi") {
        lines.push("Совет: для минимального пинга в онлайн-играх рекомендуется кабель Ethernet".to_string());
    }
    let dns = run_quiet(
        "pwsh.exe",
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-DnsClientServerAddress -AddressFamily IPv4 | Where-Object {$_.ServerAddresses.Count -gt 0} | Select-Object -First 1 -ExpandProperty ServerAddresses) -join ','",
        ],
    )
    .unwrap_or_default();
    let dns_trim = dns.trim();
    let current = if dns_trim.is_empty() {
        "авто (DHCP)".to_string()
    } else {
        dns_trim.replace(',', ", ")
    };
    lines.push(format!("Текущий DNS: {}", current));

    let ips_list = DNS_SERVERS
        .iter()
        .map(|(ip, _)| format!("'{}'", ip))
        .collect::<Vec<_>>()
        .join(",");
    let script = "$ips = @(__IPS__); $ips | ForEach-Object -Parallel { $ip = $_; $r = @(Test-Connection -TargetName $ip -Count 3 -TimeoutSeconds 2 -ErrorAction SilentlyContinue | Where-Object { $_.Status -eq 'Success' }); $avg = if($r.Count){ [math]::Round(($r | Measure-Object Latency -Average).Average,1) } else { -1 }; \"$ip|$avg|$([int](3 - $r.Count))\" } -ThrottleLimit 12"
        .replace("__IPS__", &ips_list);
    let out = run_quiet(
        "pwsh.exe",
        &["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script.as_str()],
    )
    .unwrap_or_default();
    let mut probes: Vec<(f64, String)> = Vec::new();
    for (ip, name) in DNS_SERVERS.iter() {
        let mut avg: Option<f64> = None;
        let mut loss: Option<i32> = None;
        for line in out.lines() {
            let parts: Vec<&str> = line.trim().split('|').collect();
            if parts.len() >= 3 && parts[0].trim().eq_ignore_ascii_case(ip) {
                avg = parts[1].trim().replace(',', ".").parse::<f64>().ok();
                loss = parts[2].trim().parse::<i32>().ok();
                break;
            }
        }
        let (score, s) = match (avg, loss) {
            (Some(a), Some(l)) if a >= 0.0 => (
                if l == 0 { a } else { a + 500.0 },
                format!("{} {}: {:.1} ms, потерь: {}%", ip, name, a, l),
            ),
            _ => (99999.0, format!("{} {}: нет ответа", ip, name)),
        };
        log(&format!("DNS probe: {}", s));
        probes.push((score, s));
    }
    // Лучшие серверы — первыми, чтобы в интерфейсе сразу был виден быстрейший.
    probes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, s) in probes {
        lines.push(s);
    }
    lines.join("\n")
}

/// Рекомендованный набор безопасных оптимизаций под конкретное устройство и ОС.
pub fn recommended_tweaks(info: &SystemInfo) -> Vec<&'static str> {
    if info.os_kind == "wine" {
        return vec!["l1_access", "l2_timer"];
    }
    if info.is_laptop {
        // Ноутбук: термозащита и батарея — без агрессивных изменений.
        vec![
            "l1_visual",
            "l1_mouse",
            "l1_ecoqos",
            "l1_access",
            "l2_timer",
            "l2_autogame",
            "l2_ads",
        ]
    } else {
        // Стационарный ПК: производительность и задержка.
        vec![
            "l1_visual",
            "l1_mouse",
            "l1_menu",
            "l1_compact",
            "l1_ecoqos",
            "l2_gamemode",
            "l2_timer",
            "l2_netboost",
            "l2_autogame",
            "l2_ads",
        ]
    }
}

/// Короткое описание рекомендации для главной страницы.
pub fn recommendation_summary(info: &SystemInfo, en: bool) -> String {
    let ids = recommended_tweaks(info);
    let kind = if info.is_laptop {
        if en { "laptop: thermal care" } else { "ноутбук: термозащита" }
    } else if en {
        "desktop: performance"
    } else {
        "ПК: производительность"
    };
    let os = if info.os_kind == "wine" {
        if en { "Linux/Wine" } else { "Linux/Wine" }
    } else if info.os_kind == "win11" {
        "Windows 11"
    } else {
        "Windows 10"
    };
    let sys = if info.os_kind == "wine" {
        0
    } else {
        let mut n = 3;
        if info.ram_gb >= 24.0 {
            n += 1;
        }
        n
    };
    if en {
        format!("Recommended: {} • {} • {} tweaks + {} sys items", os, kind, ids.len(), sys)
    } else {
        format!("Рекомендовано: {} • {} • {} твиков + {} сист.", os, kind, ids.len(), sys)
    }
}

/// Выбирает DNS с нулевыми потерями и минимальным пингом из отчёта analyze_network.
pub fn best_dns_from_report(report: &str) -> Option<String> {
    let mut best: Option<(f64, String)> = None;
    for line in report.lines() {
        let first = line.chars().next()?;
        if !first.is_ascii_digit() {
            continue;
        }
        let ip = line.split_whitespace().next()?.trim_end_matches(':').to_string();
        if ip.matches('.').count() != 3 {
            continue;
        }
        if !line.contains("потерь: 0%") {
            continue;
        }
        let ms_pos = line.find(" ms")?;
        let before = &line[..ms_pos];
        let num = before.split_whitespace().last()?;
        let avg = num.replace(',', ".").parse::<f64>().ok()?;
        if avg < 0.0 {
            continue;
        }
        if best.as_ref().map(|(b, _)| avg < *b).unwrap_or(true) {
            best = Some((avg, ip));
        }
    }
    best.map(|(_, ip)| ip)
}

/// Очистка только временных файлов и шейдерных кэшей (без настроек и документов).
pub fn cleanup_caches(log: &dyn Fn(&str)) -> usize {
    let mut removed = 0usize;
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut dirs = vec![
        format!("{}\\D3DShaderCache", local),
        format!("{}\\NVIDIA\\DXCache", local),
        format!("{}\\NVIDIA\\GLCache", local),
        format!("{}\\AMD\\DxCache", local),
        std::env::var("TEMP").unwrap_or_default(),
    ];
    dirs.push(format!("F:\\AI\\temp\\cache"));
    for d in dirs {
        if d.is_empty() {
            continue;
        }
        let path = std::path::Path::new(&d);
        if let Ok(entries) = std::fs::read_dir(path) {
            for e in entries.flatten() {
                let p = e.path();
                let res = if p.is_dir() {
                    std::fs::remove_dir_all(&p)
                } else {
                    std::fs::remove_file(&p)
                };
                if res.is_ok() {
                    removed += 1;
                }
            }
        }
    }
    log(&format!("Temp/shader cache cleaned: {} items", removed));
    removed
}

