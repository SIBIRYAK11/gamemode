// Системные операции GameMode:
// - ручной файл исходных значений (Backups\suslik_source_values.txt);
// - твики питания только для текущей схемы (SCHEME_CURRENT, AC, без смены плана);
// - системные/сетевые твики (GameDVR, AppPrivacy, PrioritySeparation, Memory Compression >=24 ГБ,
//   питание активного сетевого адаптера);
// - опциональные исключения шейдеров GPU в Defender (только существующие папки);
// - DNS Казахстана/СНГ с замером пинга, применением и откатом;
// - журналирование каждой команды в лог и аудит.

use std::fs;
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_BINARY, REG_DWORD,
    REG_OPEN_CREATE_OPTIONS, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
};

const BACKUP_DIR: &str = r"Backups";
const SOURCE_FILE: &str = "suslik_source_values.txt";
const KEY_ACCESS: REG_SAM_FLAGS = REG_SAM_FLAGS(0x0002_001F);

pub const POWER_AC: [(&str, &str); 6] = [
    ("2a737441-1930-4402-8d77-b2bebba308a3", "48e6b7a6-50f5-4782-a5d4-53bb8f07e226"),
    ("2a737441-1930-4402-8d77-b2bebba308a3", "d4e98f31-5ffe-4ce1-be31-1b38b384c009"),
    ("2a737441-1930-4402-8d77-b2bebba308a3", "0853a681-27c8-4100-a2fd-82013e970683"),
    ("19cbb8fa-5279-450e-9fac-8a3d5fedd0c1", "12bbebe6-58d6-4636-95bb-3217ef867c1a"),
    ("501a4d13-42af-4429-9fd1-a8218c268e20", "ee12f906-d277-404b-b6da-e5fa1a576df5"),
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "6738e2c4-e8a5-4a42-b16a-e040e769756e"),
];

const ADAPTER_KEYWORDS: [&str; 6] = [
    "*GigabitLite",
    "*EEE",
    "*SelectiveSuspend",
    "PowerSavingMode",
    "GreenEthernet",
    "EnableGreenEthernet",
];

fn ps_prefix() -> &'static str {
    "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $ErrorActionPreference='SilentlyContinue'; "
}

fn reg_targets() -> Vec<(u8, &'static str, &'static str, u32)> {
    vec![
        (0, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0),
        (0, r"System\GameConfigStore", "GameDVR_Enabled", 0),
        (1, r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", 2),
        (1, r"SYSTEM\CurrentControlSet\Control\PriorityControl", "Win32PrioritySeparation", 0x26),
        (
            1,
            r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings\2a737441-1930-4402-8d77-b2bebba308a3\d4e98f31-5ffe-4ce1-be31-1b38b384c009",
            "Attributes",
            2,
        ),
        (
            1,
            r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings\2a737441-1930-4402-8d77-b2bebba308a3\0853a681-27c8-4100-a2fd-82013e970683",
            "Attributes",
            2,
        ),
    ]
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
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

fn enc(s: &str) -> String {
    hex_encode(s.as_bytes())
}

fn dec(s: &str) -> String {
    String::from_utf8_lossy(&hex_decode(s)).to_string()
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

// ---------- Журналирование команд ----------

fn short_text(s: &str, max: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    if clean.chars().count() <= max {
        clean
    } else {
        let mut out: String = clean.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// Запускает внешнюю команду, логируя её в файл, аудит и окно прозрачности.
fn run_logged(program: &str, args: &[&str], log: &dyn Fn(&str)) -> Option<String> {
    let short_prog = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let shown = format!("{} {}", short_prog, args.join(" "));
    log(&format!("CMD: {}", short_text(&shown, 260)));
    crate::audit::record(&format!("CMD: {}", short_text(&shown, 180)));
    let out = crate::run_quiet(program, args);
    if let Some(o) = &out {
        for line in o.lines().filter(|l| !l.trim().is_empty()).take(6) {
            log(&format!("OUT: {}", short_text(line.trim(), 200)));
        }
    } else {
        log(&format!("OUT: команда не выполнена ({})", short_prog));
    }
    out
}

fn run_ps(script: &str, log: &dyn Fn(&str)) -> Option<String> {
    let full = format!("{}{}", ps_prefix(), script);
    run_logged(
        "pwsh.exe",
        &["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", full.as_str()],
        log,
    )
}

fn first_marker(out: &str, marker: &str) -> bool {
    out.lines().any(|l| l.trim().eq_ignore_ascii_case(marker) || l.trim().starts_with(marker))
}

// ---------- Реестр Win32 ----------

#[derive(Clone, Debug, PartialEq)]
enum RegVal {
    None,
    Dword(u32),
    Sz(Vec<u8>),
    Bin(Vec<u8>),
}

#[derive(Clone, Debug)]
struct RegEntry {
    hive: u8,
    path: String,
    name: String,
    prev: RegVal,
}

fn hive_root(hive: u8) -> HKEY {
    if hive == 0 {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    }
}

fn reg_read(hive: u8, path: &str, name: &str) -> RegVal {
    let wpath = wide(path);
    let wname = wide(name);
    let mut h = HKEY::default();
    unsafe {
        let err = RegOpenKeyExW(hive_root(hive), PCWSTR(wpath.as_ptr()), None, KEY_ACCESS, &mut h);
        if err.0 != 0 {
            return RegVal::None;
        }
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let err = RegQueryValueExW(h, PCWSTR(wname.as_ptr()), None, Some(&mut ty), None, Some(&mut size));
        if err.0 != 0 {
            let _ = RegCloseKey(h);
            return RegVal::None;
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
            return RegVal::None;
        }
        buf.truncate(size as usize);
        if ty == REG_DWORD && buf.len() >= 4 {
            RegVal::Dword(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]))
        } else if ty == REG_SZ {
            RegVal::Sz(buf)
        } else {
            RegVal::Bin(buf)
        }
    }
}

fn reg_write(hive: u8, path: &str, name: &str, data: &RegVal) -> bool {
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
            RegVal::None => RegDeleteValueW(h, PCWSTR(wname.as_ptr())).0 == 0,
            RegVal::Dword(v) => {
                let bytes = v.to_le_bytes();
                RegSetValueExW(h, PCWSTR(wname.as_ptr()), None, REG_DWORD, Some(&bytes)).0 == 0
            }
            RegVal::Sz(bytes) => {
                RegSetValueExW(h, PCWSTR(wname.as_ptr()), None, REG_SZ, Some(bytes)).0 == 0
            }
            RegVal::Bin(bytes) => {
                RegSetValueExW(h, PCWSTR(wname.as_ptr()), None, REG_BINARY, Some(bytes)).0 == 0
            }
        };
        let _ = RegCloseKey(h);
        ok
    }
}

// ---------- Файл исходных значений ----------

#[derive(Clone, Debug, Default)]
struct SourceBackup {
    power: Vec<(String, String, String)>,
    regs: Vec<RegEntry>,
    mem_comp: Option<bool>,
    adapter: Option<String>,
    adv: Vec<(String, String, String)>,
    defender_recorded: bool,
    defender_prev: Vec<String>,
    defender_added: Vec<String>,
    dns_recorded: bool,
    dns: Vec<(String, String, String)>, // interface index, alias, static NameServer (empty = DHCP)
}

fn source_path() -> PathBuf {
    PathBuf::from(BACKUP_DIR).join(SOURCE_FILE)
}

impl SourceBackup {
    fn load() -> Self {
        let Ok(txt) = fs::read_to_string(source_path()) else {
            return Self::default();
        };
        let mut b = Self::default();
        for line in txt.lines() {
            let p: Vec<&str> = line.split('|').collect();
            match p.first().copied() {
                Some("P") if p.len() >= 4 => {
                    b.power.push((p[1].to_string(), p[2].to_string(), p[3].to_string()));
                }
                Some("R") if p.len() >= 6 => {
                    let hive = p[1].parse::<u8>().unwrap_or(0);
                    let prev = match p[4] {
                        "D" => RegVal::Dword(p[5].parse::<u32>().unwrap_or(0)),
                        "S" => RegVal::Sz(hex_decode(p[5])),
                        "X" => RegVal::Bin(hex_decode(p[5])),
                        _ => RegVal::None,
                    };
                    b.regs.push(RegEntry {
                        hive,
                        path: p[2].to_string(),
                        name: p[3].to_string(),
                        prev,
                    });
                }
                Some("M") if p.len() >= 2 => {
                    b.mem_comp = Some(p[1] == "1");
                }
                Some("A") if p.len() >= 2 => {
                    b.adapter = Some(dec(p[1]));
                }
                Some("AP") if p.len() >= 4 => {
                    b.adv.push((dec(p[1]), dec(p[2]), dec(p[3])));
                }
                Some("DF") if p.len() >= 2 => {
                    b.defender_recorded = p[1] == "1";
                }
                Some("DP") if p.len() >= 2 => {
                    b.defender_prev.push(dec(p[1]));
                }
                Some("DE") if p.len() >= 2 => {
                    b.defender_added.push(dec(p[1]));
                }
                Some("NR") if p.len() >= 2 => {
                    b.dns_recorded = p[1] == "1";
                }
                Some("N") if p.len() >= 4 => {
                    b.dns.push((p[1].to_string(), dec(p[2]), dec(p[3])));
                }
                _ => {}
            }
        }
        b
    }

    fn save(&self) {
        let _ = fs::create_dir_all(BACKUP_DIR);
        let mut lines: Vec<String> = Vec::new();
        lines.push("# GameMode — исходные значения параметров (ручное восстановление)".to_string());
        for (sub, set, orig) in &self.power {
            lines.push(format!("P|{}|{}|{}", sub, set, orig));
        }
        for r in &self.regs {
            let (kind, data) = match &r.prev {
                RegVal::None => ("N", String::new()),
                RegVal::Dword(v) => ("D", v.to_string()),
                RegVal::Sz(bytes) => ("S", hex_encode(bytes)),
                RegVal::Bin(bytes) => ("X", hex_encode(bytes)),
            };
            lines.push(format!("R|{}|{}|{}|{}|{}", r.hive, r.path, r.name, kind, data));
        }
        if let Some(m) = self.mem_comp {
            lines.push(format!("M|{}", if m { 1 } else { 0 }));
        }
        if let Some(a) = &self.adapter {
            lines.push(format!("A|{}", enc(a)));
        }
        for (name, kw, val) in &self.adv {
            lines.push(format!("AP|{}|{}|{}", enc(name), enc(kw), enc(val)));
        }
        lines.push(format!("DF|{}", if self.defender_recorded { 1 } else { 0 }));
        for p in &self.defender_prev {
            lines.push(format!("DP|{}", enc(p)));
        }
        for p in &self.defender_added {
            lines.push(format!("DE|{}", enc(p)));
        }
        lines.push(format!("NR|{}", if self.dns_recorded { 1 } else { 0 }));
        for (idx, alias, ns) in &self.dns {
            lines.push(format!("N|{}|{}|{}", idx, enc(alias), enc(ns)));
        }
        let _ = fs::write(source_path(), lines.join("\n") + "\n");
    }

    fn record_power(&mut self) {
        for (sub, set) in POWER_AC.iter() {
            if self.power.iter().any(|(s, g, _)| s == sub && g == set) {
                continue;
            }
            if let Some(v) = query_power_ac(sub, set) {
                self.power.push((sub.to_string(), set.to_string(), v));
            }
        }
    }

    fn record_regs(&mut self) {
        for (hive, path, name, _) in reg_targets() {
            if self.regs.iter().any(|r| r.hive == hive && r.path == path && r.name == name) {
                continue;
            }
            let prev = reg_read(hive, path, name);
            self.regs.push(RegEntry {
                hive,
                path: path.to_string(),
                name: name.to_string(),
                prev,
            });
        }
    }

    fn record_mem(&mut self) {
        if self.mem_comp.is_some() {
            return;
        }
        let script = "$m=(Get-MMAgent -ErrorAction SilentlyContinue).MemoryCompression; if($null -eq $m){'UNKNOWN'} elseif($m){'1'}else{'0'}";
        if let Some(out) = run_ps(script, &|m| crate::log(m)) {
            let t = out.trim();
            if t == "1" {
                self.mem_comp = Some(true);
            } else if t == "0" {
                self.mem_comp = Some(false);
            }
        }
    }

    fn record_adapter(&mut self) {
        if self.adapter.is_some() {
            return;
        }
        let script = "$n=(Get-NetAdapter | Where-Object {$_.Status -eq 'Up'} | Select-Object -First 1 -ExpandProperty Name); if($n){ 'NAME=' + $n; Get-NetAdapterAdvancedProperty -Name $n -ErrorAction SilentlyContinue | Where-Object { $_.RegistryKeyword -in @('*GigabitLite','*EEE','*SelectiveSuspend','PowerSavingMode','GreenEthernet','EnableGreenEthernet') } | ForEach-Object { 'PROP=' + $_.RegistryKeyword + '=' + ($_.RegistryValue -join ',') } }";
        let Some(out) = run_ps(script, &|m| crate::log(m)) else {
            return;
        };
        let mut name: Option<String> = None;
        let mut props: Vec<(String, String, String)> = Vec::new();
        for line in out.lines() {
            let l = line.trim();
            if let Some(n) = l.strip_prefix("NAME=") {
                name = Some(n.trim().to_string());
            } else if let Some(rest) = l.strip_prefix("PROP=") {
                if let Some((kw, val)) = rest.split_once('=') {
                    props.push((name.clone().unwrap_or_default(), kw.trim().to_string(), val.trim().to_string()));
                }
            }
        }
        if let Some(n) = name {
            for (_nm, k, v) in props {
                self.adv.push((n.clone(), k, v));
            }
            self.adapter = Some(n);
        }
    }

    fn record_defender(&mut self) {
        if self.defender_recorded {
            return;
        }
        self.defender_recorded = true;
        let script = "$p=@((Get-MpPreference -ErrorAction SilentlyContinue).ExclusionPath); if($p.Count -eq 0){'NONE'} else { $p | ForEach-Object { 'EXCL=' + $_ } }";
        if let Some(out) = run_ps(script, &|m| crate::log(m)) {
            for line in out.lines() {
                let l = line.trim();
                if let Some(p) = l.strip_prefix("EXCL=") {
                    let p = p.trim().to_string();
                    if !p.is_empty() && !self.defender_prev.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                        self.defender_prev.push(p);
                    }
                }
            }
        }
    }

    fn record_dns(&mut self) {
        if self.dns_recorded {
            return;
        }
        self.dns_recorded = true;
        let script = "$rows=@(Get-DnsClientServerAddress -AddressFamily IPv4 | Where-Object { $_.ServerAddresses.Count -gt 0 }); foreach($r in $rows){ $ns=''; try { $g=(Get-NetAdapter -InterfaceIndex $r.InterfaceIndex -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty InterfaceGuid); if($g){ $ns=[string](Get-ItemProperty -Path (\"HKLM:\\SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces\\\" + $g) -Name NameServer -ErrorAction SilentlyContinue).NameServer } } catch {}; 'DNS=' + $r.InterfaceIndex + '=' + $r.InterfaceAlias + '=' + ($ns -replace ' ','') }";
        if let Some(out) = run_ps(script, &|m| crate::log(m)) {
            for line in out.lines() {
                let l = line.trim();
                if let Some(rest) = l.strip_prefix("DNS=") {
                    let parts: Vec<&str> = rest.splitn(3, '=').collect();
                    if parts.len() == 3 {
                        self.dns.push((
                            parts[0].trim().to_string(),
                            parts[1].trim().to_string(),
                            parts[2].trim().to_string(),
                        ));
                    }
                }
            }
        }
    }
}

pub fn source_backup_exists() -> bool {
    source_path().is_file()
}

pub fn defender_added_count() -> usize {
    SourceBackup::load().defender_added.len()
}

pub fn has_dns_backup() -> bool {
    let b = SourceBackup::load();
    b.dns_recorded && !b.dns.is_empty()
}

/// Сохраняет исходные значения всех параметров в Backups\suslik_source_values.txt.
/// Уже записанные ранее значения не перезаписываются — они считаются исходными.
pub fn save_all_sources(log: &dyn Fn(&str)) -> bool {
    let mut b = SourceBackup::load();
    b.record_power();
    b.record_regs();
    b.record_mem();
    b.record_adapter();
    b.record_defender();
    b.save();
    let ok = source_path().is_file();
    log(&format!(
        "Исходные значения сохранены: {} (powercfg: {}, реестр: {}, Memory Compression: {}, адаптер: {}, исключений Defender: {}, DNS-интерфейсов: {})",
        source_path().display(),
        b.power.len(),
        b.regs.len(),
        if b.mem_comp.is_some() { "да" } else { "нет" },
        if b.adapter.is_some() { "да" } else { "нет" },
        b.defender_prev.len(),
        b.dns.len()
    ));
    crate::audit::record("Сохранён файл исходных значений параметров (Backups)");
    ok
}

// ---------- Питание: только SCHEME_CURRENT (AC) ----------

fn query_power_ac(sub: &str, setting: &str) -> Option<String> {
    let out = crate::run_quiet("powercfg.exe", &["/query", "SCHEME_CURRENT", sub, setting])?;
    // Вывод powercfg локализован, но индексы всегда в виде 0xXXXXXXXX.
    // В конце вывода идут два текущих индекса: сначала «для сети» (AC), затем «для батареи» (DC).
    let lower = out.to_lowercase();
    let bytes = lower.as_bytes();
    let mut hexes: Vec<u32> = Vec::new();
    let mut i = 0usize;
    while i + 3 < bytes.len() {
        if bytes[i] == b'0' && bytes[i + 1] == b'x' {
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && (bytes[end] as char).is_ascii_hexdigit() {
                end += 1;
            }
            if end - start == 8 {
                if let Ok(v) = u32::from_str_radix(&lower[start..end], 16) {
                    hexes.push(v);
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    if hexes.len() >= 2 {
        Some(format!("0x{:08X}", hexes[hexes.len() - 2]))
    } else {
        None
    }
}

fn power_hex_to_dec(s: &str) -> Option<String> {
    let t = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    u32::from_str_radix(t, 16).ok().map(|v| v.to_string())
}

fn set_power_ac(sub: &str, setting: &str, val: &str, log: &dyn Fn(&str)) -> bool {
    let out = run_logged(
        "powercfg.exe",
        &["/setacvalueindex", "SCHEME_CURRENT", sub, setting, val],
        log,
    )
    .unwrap_or_default();
    out.trim().is_empty()
}

/// Применяет 6 параметров питания AC к текущей схеме. Возвращает число успешных.
pub fn apply_power_ac(log: &dyn Fn(&str)) -> usize {
    let mut b = SourceBackup::load();
    b.record_power();
    b.save();
    let mut ok = 0usize;
    for (sub, setting) in POWER_AC.iter() {
        if set_power_ac(sub, setting, "0", log) {
            ok += 1;
        }
    }
    let _ = run_logged("powercfg.exe", &["/setactive", "SCHEME_CURRENT"], log);
    log(&format!("Питание AC (SCHEME_CURRENT): применено {}/{}", ok, POWER_AC.len()));
    crate::audit::record(&format!("Твики питания AC SCHEME_CURRENT: {}/{}", ok, POWER_AC.len()));
    ok
}

fn restore_power_ac(b: &SourceBackup, log: &dyn Fn(&str)) -> usize {
    let mut ok = 0usize;
    for (sub, setting, orig) in &b.power {
        if let Some(dec_val) = power_hex_to_dec(orig) {
            if set_power_ac(sub, setting, &dec_val, log) {
                ok += 1;
            }
        }
    }
    if ok > 0 {
        let _ = run_logged("powercfg.exe", &["/setactive", "SCHEME_CURRENT"], log);
    }
    ok
}

// ---------- Реестр: системные твики ----------

pub fn apply_reg_tweaks(log: &dyn Fn(&str)) -> usize {
    let mut b = SourceBackup::load();
    b.record_regs();
    b.save();
    let mut ok = 0usize;
    for (hive, path, name, val) in reg_targets() {
        let written = reg_write(hive, path, name, &RegVal::Dword(val));
        log(&format!(
            "REG {} {}\\{} = {} -> {}",
            if hive == 0 { "HKCU" } else { "HKLM" },
            path,
            name,
            val,
            if written { "OK" } else { "FAIL" }
        ));
        crate::audit::record(&format!(
            "CMD reg set {}\\{} {}={} -> {}",
            if hive == 0 { "HKCU" } else { "HKLM" },
            path,
            name,
            val,
            if written { "OK" } else { "FAIL" }
        ));
        if written {
            ok += 1;
        }
    }
    ok
}

fn restore_regs(b: &SourceBackup, log: &dyn Fn(&str)) -> usize {
    let mut ok = 0usize;
    for r in &b.regs {
        let written = reg_write(r.hive, &r.path, &r.name, &r.prev);
        log(&format!(
            "REG restore {} {}\\{} -> {}",
            if r.hive == 0 { "HKCU" } else { "HKLM" },
            r.path,
            r.name,
            if written { "OK" } else { "FAIL" }
        ));
        if written {
            ok += 1;
        }
    }
    ok
}

// ---------- Memory Compression (только при ОЗУ >= 24 ГБ) ----------

pub fn apply_memory_compression(ram_gb: f64, log: &dyn Fn(&str)) -> bool {
    if ram_gb < 24.0 {
        log(&format!("Memory Compression: пропуск (ОЗУ {:.1} ГБ < 24 ГБ)", ram_gb));
        return false;
    }
    let mut b = SourceBackup::load();
    b.record_mem();
    b.save();
    let out = run_ps("Disable-MMAgent -mc; if($?){'OK'}else{'FAIL'}", log).unwrap_or_default();
    let ok = first_marker(&out, "OK");
    log(&format!("Memory Compression: Disable-MMAgent -mc -> {}", if ok { "OK" } else { "FAIL" }));
    crate::audit::record("Memory Compression: Disable-MMAgent -mc");
    ok
}

fn restore_mem(b: &SourceBackup, log: &dyn Fn(&str)) -> bool {
    match b.mem_comp {
        Some(true) => {
            let out = run_ps("Enable-MMAgent -mc; if($?){'OK'}else{'FAIL'}", log).unwrap_or_default();
            let ok = first_marker(&out, "OK");
            log(&format!("Memory Compression restore: Enable-MMAgent -mc -> {}", if ok { "OK" } else { "FAIL" }));
            crate::audit::record("Memory Compression: Enable-MMAgent -mc (откат)");
            ok
        }
        Some(false) => {
            log("Memory Compression: исходно была выключена — восстановление не требуется");
            true
        }
        None => false,
    }
}

// ---------- Питание сетевого адаптера ----------

pub fn apply_adapter_power(log: &dyn Fn(&str)) -> bool {
    let mut b = SourceBackup::load();
    b.record_adapter();
    b.save();
    let Some(name) = b.adapter.clone() else {
        log("Адаптер: активный сетевой адаптер не найден");
        return false;
    };
    let script = format!(
        "$n='{}'; try {{ Disable-NetAdapterPowerManagement -Name $n -ErrorAction Stop; 'PM_OK' }} catch {{ 'PM_FAIL' }}; foreach($k in @('*GigabitLite','*EEE','*SelectiveSuspend','PowerSavingMode','GreenEthernet','EnableGreenEthernet')){{ try {{ Set-NetAdapterAdvancedProperty -Name $n -RegistryKeyword $k -RegistryValue 0 -ErrorAction Stop; 'SET_OK ' + $k }} catch {{ 'SET_SKIP ' + $k }} }}",
        ps_quote(&name)
    );
    let out = run_ps(&script, log).unwrap_or_default();
    let pm = first_marker(&out, "PM_OK");
    let set_ok = out.lines().filter(|l| l.trim().starts_with("SET_OK")).count();
    log(&format!(
        "Адаптер '{}': power management={}, advanced props={}",
        name,
        if pm { "OFF" } else { "недоступно" },
        set_ok
    ));
    crate::audit::record(&format!("Питание адаптера '{}': Disable-NetAdapterPowerManagement и энергосберегающие свойства", name));
    pm || set_ok > 0
}

fn restore_adapter(b: &SourceBackup, log: &dyn Fn(&str)) -> bool {
    let Some(name) = b.adapter.clone() else {
        return false;
    };
    let mut script = format!(
        "$n='{}'; try {{ Enable-NetAdapterPowerManagement -Name $n -ErrorAction Stop; 'PM_OK' }} catch {{ 'PM_FAIL' }}; ",
        ps_quote(&name)
    );
    for (n, kw, val) in &b.adv {
        if n != &name {
            continue;
        }
        let v = if val.is_empty() { "0".to_string() } else { val.clone() };
        script.push_str(&format!(
            "try {{ Set-NetAdapterAdvancedProperty -Name $n -RegistryKeyword '{}' -RegistryValue @({}) -ErrorAction Stop; 'SET_OK {}' }} catch {{ 'SET_SKIP {}' }}; ",
            ps_quote(kw),
            v.split(',')
                .map(|x| if x.trim().parse::<i64>().is_ok() { x.trim().to_string() } else { "0".to_string() })
                .collect::<Vec<_>>()
                .join(","),
            ps_quote(kw),
            ps_quote(kw)
        ));
    }
    let out = run_ps(&script, log).unwrap_or_default();
    let ok = first_marker(&out, "PM_OK") || first_marker(&out, "SET_OK");
    log(&format!(
        "Адаптер '{}': восстановлено {}",
        name,
        if ok { "OK" } else { "FAIL" }
    ));
    crate::audit::record(&format!("Восстановлены настройки питания адаптера '{}'", name));
    ok
}

// ---------- Defender: исключения шейдеров GPU ----------

fn shader_paths() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        v.push(format!(r"{}\NVIDIA", local));
        v.push(format!(r"{}\NVIDIA Corporation\NV_Cache", local));
        v.push(format!(r"{}\AMD", local));
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        v.push(format!(r"{}\AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache", profile));
    }
    v.retain(|p| std::path::Path::new(p).is_dir());
    v
}

/// Добавляет только существующие папки шейдеров, которых ещё нет в исключениях.
pub fn apply_defender_shader_exclusions(log: &dyn Fn(&str)) -> usize {
    let mut b = SourceBackup::load();
    b.record_defender();
    b.save();
    let paths = shader_paths();
    if paths.is_empty() {
        log("Defender: папки шейдеров GPU не найдены — ничего не добавлено");
        return 0;
    }
    let mut added = 0usize;
    for p in &paths {
        if b.defender_prev.iter().any(|x| x.eq_ignore_ascii_case(p))
            || b.defender_added.iter().any(|x| x.eq_ignore_ascii_case(p))
        {
            log(&format!("Defender: уже в исключениях — {}", p));
            continue;
        }
        let script = format!(
            "try {{ Add-MpPreference -ExclusionPath '{}' -ErrorAction Stop; 'OK' }} catch {{ 'FAIL' }}",
            ps_quote(p)
        );
        let out = run_ps(&script, log).unwrap_or_default();
        if first_marker(&out, "OK") {
            b.defender_added.push(p.clone());
            b.save();
            added += 1;
            log(&format!("Defender: добавлено исключение — {}", p));
            crate::audit::record(&format!("Defender: добавлено исключение шейдеров {}", p));
        } else {
            log(&format!("Defender: не удалось добавить исключение — {}", p));
        }
    }
    added
}

/// Удаляет только те пути, которые были добавлены программой.
pub fn restore_defender_shader_exclusions(log: &dyn Fn(&str)) -> usize {
    let mut b = SourceBackup::load();
    let to_remove = b.defender_added.clone();
    let mut removed = 0usize;
    let mut left: Vec<String> = Vec::new();
    for p in to_remove {
        let script = format!(
            "try {{ Remove-MpPreference -ExclusionPath '{}' -ErrorAction Stop; 'OK' }} catch {{ 'FAIL' }}",
            ps_quote(&p)
        );
        let out = run_ps(&script, log).unwrap_or_default();
        if first_marker(&out, "OK") {
            removed += 1;
            log(&format!("Defender: удалено исключение — {}", p));
            crate::audit::record(&format!("Defender: удалено исключение шейдеров {}", p));
        } else {
            left.push(p);
        }
    }
    if left.is_empty() {
        b.defender_added.clear();
        b.save();
    }
    removed
}

// ---------- DNS Казахстана и СНГ ----------

pub fn apply_dns(ip: &str, log: &dyn Fn(&str)) -> Result<String, String> {
    if ip.parse::<std::net::Ipv4Addr>().is_err() {
        return Err("Некорректный IPv4-адрес DNS".to_string());
    }
    let mut b = SourceBackup::load();
    b.record_dns();
    b.save();
    let script = format!(
        "$n=(Get-NetAdapter | Where-Object {{$_.Status -eq 'Up'}} | Select-Object -First 1); if(-not $n){{ 'NOADAPTER'; exit }}; $idx=$n.InterfaceIndex; try {{ Set-DnsClientServerAddress -InterfaceIndex $idx -ServerAddresses '{}' -ErrorAction Stop; Clear-DnsClientCache -ErrorAction SilentlyContinue; 'OK ' + $n.Name }} catch {{ 'FAIL ' + $_.Exception.Message }}",
        ps_quote(ip)
    );
    let out = run_ps(&script, log).unwrap_or_default();
    if first_marker(&out, "OK") {
        log(&format!("DNS: применён сервер {} на активном адаптере", ip));
        crate::audit::record(&format!("DNS применён: {}", ip));
        Ok(out.trim().to_string())
    } else if first_marker(&out, "NOADAPTER") {
        Err("Активный сетевой адаптер не найден".to_string())
    } else {
        Err(short_text(out.trim(), 120))
    }
}

pub fn restore_dns(log: &dyn Fn(&str)) -> Result<usize, String> {
    let b = SourceBackup::load();
    if !b.dns_recorded {
        return Err("Резервная копия DNS ещё не создавалась".to_string());
    }
    let mut restored = 0usize;
    for (_idx, alias, ns) in &b.dns {
        let script = if ns.trim().is_empty() {
            format!(
                "try {{ Set-DnsClientServerAddress -InterfaceAlias '{}' -ResetServerAddresses -ErrorAction Stop; 'OK' }} catch {{ 'FAIL ' + $_.Exception.Message }}",
                ps_quote(alias)
            )
        } else {
            let servers = ns
                .split(',')
                .filter(|s| s.trim().parse::<std::net::Ipv4Addr>().is_ok())
                .map(|s| format!("'{}'", s.trim()))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "try {{ Set-DnsClientServerAddress -InterfaceAlias '{}' -ServerAddresses @({}) -ErrorAction Stop; 'OK' }} catch {{ 'FAIL ' + $_.Exception.Message }}",
                ps_quote(alias),
                servers
            )
        };
        let out = run_ps(&script, log).unwrap_or_default();
        if first_marker(&out, "OK") {
            restored += 1;
            log(&format!("DNS restore: интерфейс '{}' -> {}", alias, if ns.trim().is_empty() { "авто (DHCP)" } else { ns.as_str() }));
        }
    }
    if restored > 0 {
        let _ = run_ps("Clear-DnsClientCache -ErrorAction SilentlyContinue", log);
    }
    crate::audit::record(&format!("DNS восстановлен из бэкапа (интерфейсов: {})", restored));
    if restored > 0 {
        Ok(restored)
    } else {
        Err("Не удалось восстановить DNS".to_string())
    }
}

// ---------- Рекомендованный набор ----------

pub fn apply_recommended_sysops(ram_gb: f64, log: &dyn Fn(&str)) -> (usize, Vec<String>) {
    let mut total = 0usize;
    let mut issues: Vec<String> = Vec::new();
    save_all_sources(log);
    let p = apply_power_ac(log);
    if p > 0 {
        total += 1;
    } else {
        issues.push("powercfg AC недоступен".to_string());
    }
    let r = apply_reg_tweaks(log);
    if r > 0 {
        total += 1;
    } else {
        issues.push("реестр: нет доступа".to_string());
    }
    if ram_gb >= 24.0 {
        if apply_memory_compression(ram_gb, log) {
            total += 1;
        } else {
            issues.push("Memory Compression не изменена".to_string());
        }
    }
    if apply_adapter_power(log) {
        total += 1;
    } else {
        issues.push("питание адаптера недоступно".to_string());
    }
    (total, issues)
}

/// Полное ручное восстановление исходных значений из файла бэкапа.
pub fn restore_source_values(log: &dyn Fn(&str)) -> usize {
    if !source_backup_exists() {
        log("Файл исходных значений не найден — восстанавливать нечего");
        return 0;
    }
    let b = SourceBackup::load();
    let mut count = 0usize;
    let p = restore_power_ac(&b, log);
    if p > 0 {
        count += 1;
    }
    let r = restore_regs(&b, log);
    if r > 0 {
        count += 1;
    }
    if restore_mem(&b, log) {
        count += 1;
    }
    if restore_adapter(&b, log) {
        count += 1;
    }
    let d = restore_defender_shader_exclusions(log);
    if d > 0 {
        count += 1;
    }
    let dns = restore_dns(log);
    if let Ok(n) = dns {
        if n > 0 {
            count += 1;
        }
    }
    log(&format!("Восстановление исходных значений из бэкапа завершено (блоков: {})", count));
    crate::audit::record(&format!("Восстановлены исходные значения из бэкапа (блоков: {})", count));
    count
}
