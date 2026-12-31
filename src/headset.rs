// Автоопределение активного устройства воспроизведения (Windows Core Audio)
// и заряда Bluetooth-наушников (PnP DEVPKEY_Device_BatteryLevel).

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES, DIGCF_PRESENT,
    SP_DEVINFO_DATA,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Devices::Properties::DEVPROPTYPE;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED, STGM_READ,
};

const DEVPROP_TYPE_BYTE: u32 = 3;
const DEVPROP_TYPE_UINT16: u32 = 5;
const DEVPROP_TYPE_UINT32: u32 = 7;

const DEVPKEY_DEVICE_BATTERY_LEVEL: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};

const DEVPKEY_DEVICE_FRIENDLY_NAME: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadsetKind {
    Bluetooth,
    Wireless24,
    Wired,
    Speakers,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct HeadsetInfo {
    pub active: bool,
    pub full_name: String,
    pub device_name: String,
    pub kind: HeadsetKind,
    pub battery_percent: Option<u8>,
}

impl Default for HeadsetInfo {
    fn default() -> Self {
        Self {
            active: false,
            full_name: String::new(),
            device_name: String::new(),
            kind: HeadsetKind::Unknown,
            battery_percent: None,
        }
    }
}

#[derive(Clone, Debug)]
struct BatteryDevice {
    name: String,
    instance: String,
    percent: u8,
}

static INFO: OnceLock<Mutex<HeadsetInfo>> = OnceLock::new();

fn slot() -> &'static Mutex<HeadsetInfo> {
    INFO.get_or_init(|| Mutex::new(HeadsetInfo::default()))
}

pub fn snapshot() -> HeadsetInfo {
    slot()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// Короткое имя устройства: «Наушники (RS322 ROX)» -> «RS322 ROX».
pub fn short_device_name(full: &str) -> String {
    if let (Some(a), Some(b)) = (full.find('('), full.rfind(')')) {
        if b > a + 1 {
            let inner = full[a + 1..b].trim();
            if !inner.is_empty() {
                return inner.to_string();
            }
        }
    }
    full.trim().to_string()
}

fn default_render_endpoint() -> Option<(String, String)> {
    let co = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let uninit = co.is_ok();
    let result = (|| unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let mut id = String::new();
        if let Ok(pw) = device.GetId() {
            id = pw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pw.0 as *const c_void));
        }
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut pv = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let name = PropVariantToStringAlloc(&pv)
            .ok()
            .and_then(|p| p.to_string().ok())
            .unwrap_or_default();
        let _ = PropVariantClear(&mut pv);
        Some((name.trim().to_string(), id))
    })();
    if uninit {
        unsafe { CoUninitialize() };
    }
    result
}

unsafe fn read_u32_prop(
    set: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<u32> {
    let mut ty = DEVPROPTYPE::default();
    let mut buf = [0u8; 8];
    let mut req = 0u32;
    unsafe {
        SetupDiGetDevicePropertyW(set, data, key, &mut ty, Some(&mut buf), Some(&mut req), 0).ok()?;
    }
    match ty.0 {
        DEVPROP_TYPE_BYTE => Some(buf[0] as u32),
        DEVPROP_TYPE_UINT16 => Some(u16::from_le_bytes([buf[0], buf[1]]) as u32),
        DEVPROP_TYPE_UINT32 => Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])),
        _ => None,
    }
}

unsafe fn read_string_prop(
    set: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut ty = DEVPROPTYPE::default();
    let mut req = 0u32;
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 2)
    };
    unsafe {
        SetupDiGetDevicePropertyW(set, data, key, &mut ty, Some(bytes), Some(&mut req), 0).ok()?;
    }
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn pnp_battery_devices() -> Vec<BatteryDevice> {
    let mut out = Vec::new();
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(
            None,
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        ) else {
            return out;
        };
        let mut idx = 0u32;
        loop {
            let mut data = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(set, idx, &mut data).is_err() {
                break;
            }
            idx += 1;
            if let Some(level) = read_u32_prop(set, &data, &DEVPKEY_DEVICE_BATTERY_LEVEL) {
                if level <= 100 {
                    let mut idbuf = [0u16; 512];
                    let mut req = 0u32;
                    let _ = SetupDiGetDeviceInstanceIdW(
                        set,
                        &data,
                        Some(&mut idbuf),
                        Some(&mut req),
                    );
                    let id_end = idbuf.iter().position(|c| *c == 0).unwrap_or(idbuf.len());
                    let instance = String::from_utf16_lossy(&idbuf[..id_end]);
                    let name = read_string_prop(set, &data, &DEVPKEY_DEVICE_FRIENDLY_NAME)
                        .unwrap_or_default();
                    if !name.trim().is_empty() {
                        out.push(BatteryDevice {
                            name: name.trim().to_string(),
                            instance,
                            percent: level as u8,
                        });
                    }
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out
}

fn norm_name(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        }
    }
    out
}

fn core_name(s: &str) -> String {
    let mut n = norm_name(s);
    for w in [
        "headphones",
        "headphone",
        "headset",
        "stereo",
        "handsfree",
        "handsfreeag",
        "ag",
        "audio",
        "wireless",
        "bluetooth",
        "наушники",
        "наушник",
        "гарнитура",
        "стерео",
        "аудио",
    ] {
        if n.len() > w.len() {
            n = n.replace(w, "");
        }
    }
    n
}

fn names_match(battery_name: &str, short: &str, full: &str) -> bool {
    let a = norm_name(battery_name);
    let b = norm_name(short);
    let c = norm_name(full);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b || b.contains(&a) || a.contains(&b) || c.contains(&a) || a.contains(&c) {
        return true;
    }
    let ca = core_name(battery_name);
    let cb = core_name(short);
    !ca.is_empty() && !cb.is_empty() && (ca == cb || ca.contains(&cb) || cb.contains(&ca))
}

fn looks_bluetooth(full: &str, id: &str) -> bool {
    let low = full.to_lowercase();
    let idl = id.to_lowercase();
    if idl.contains("bthenum") || idl.contains("bthle") {
        return true;
    }
    [
        "bluetooth",
        "hands-free",
        "handsfree",
        "a2dp",
        "airpods",
        "buds",
        "tws",
        "wh-1000",
        "wf-1000",
        "jabra",
        "soundcore",
        "freebuds",
        "galaxy buds",
        "pixel buds",
        "quietcomfort",
        "bose",
        "beats",
        "bth",
        "ble",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn detect_info() -> HeadsetInfo {
    let Some((full, id)) = default_render_endpoint() else {
        return HeadsetInfo {
            active: false,
            full_name: String::new(),
            device_name: "Нет активного устройства".to_string(),
            kind: HeadsetKind::Unknown,
            battery_percent: None,
        };
    };
    let short = short_device_name(&full);
    let low = full.to_lowercase();
    let batteries = pnp_battery_devices();
    let bt_names = looks_bluetooth(&full, &id);
    let matched = batteries
        .iter()
        .find(|b| names_match(&b.name, &short, &full))
        .or_else(|| {
            if bt_names {
                batteries
                    .iter()
                    .find(|b| b.instance.to_lowercase().contains("bth"))
            } else {
                None
            }
        });
    let bt_by_battery = matched
        .map(|b| {
            let i = b.instance.to_lowercase();
            i.contains("bth")
        })
        .unwrap_or(false);
    let is_bt = bt_names || bt_by_battery;
    let headset_kw = [
        "headphone",
        "headset",
        "earphone",
        "наушник",
        "гарнитура",
        "airpods",
        "buds",
    ];
    let wireless_kw = [
        "2.4g",
        "2.4 ghz",
        "2.4ghz",
        "wireless",
        "receiver",
        "dongle",
        "gaming",
        "logitech",
        "razer",
        "hyperx",
        "steelseries",
        "arctis",
        "corsair",
        "turtle beach",
        "roccat",
        "g435",
        "g733",
        "g535",
        "gpro",
    ];
    let wired_generic = [
        "realtek",
        "high definition",
        "hdaudio",
        "usb audio",
        "generic",
        "conexant",
        "cirrus",
        "intel",
        "3.5",
        "analog",
        "built-in",
        "встроен",
        "sst",
    ];
    let speakers_kw = [
        "speaker",
        "динамик",
        "display",
        "monitor",
        "hdmi",
        "nvidia",
        "amd high definition",
        "digital output",
        "spdif",
        "digital audio",
    ];
    let is_headset = headset_kw.iter().any(|k| low.contains(k));
    let kind = if is_bt {
        HeadsetKind::Bluetooth
    } else if wireless_kw.iter().any(|k| low.contains(k)) {
        HeadsetKind::Wireless24
    } else if is_headset && !wired_generic.iter().any(|k| low.contains(k)) {
        HeadsetKind::Wireless24
    } else if is_headset || wired_generic.iter().any(|k| low.contains(k)) {
        HeadsetKind::Wired
    } else if speakers_kw.iter().any(|k| low.contains(k)) {
        HeadsetKind::Speakers
    } else {
        HeadsetKind::Unknown
    };
    let percent = if is_bt {
        matched.map(|b| b.percent)
    } else {
        None
    };
    HeadsetInfo {
        active: true,
        full_name: full,
        device_name: short,
        kind,
        battery_percent: percent,
    }
}

pub fn refresh_now() -> HeadsetInfo {
    let info = detect_info();
    if let Ok(mut g) = slot().lock() {
        *g = info.clone();
    }
    info
}

/// Фоновый монитор: активное устройство и заряд Bluetooth в реальном времени.
pub fn start_monitor() {
    thread::spawn(move || {
        let mut last_key = String::new();
        loop {
            let info = refresh_now();
            if info.kind == HeadsetKind::Wireless24 {
                crate::ui::ensure_battery_timer();
            }
            let key = format!(
                "{:?}|{}|{:?}",
                info.kind, info.device_name, info.battery_percent
            );
            if key != last_key {
                last_key = key;
                let kind = match info.kind {
                    HeadsetKind::Bluetooth => "Bluetooth",
                    HeadsetKind::Wireless24 => "2.4 ГГц / беспроводные",
                    HeadsetKind::Wired => "проводные",
                    HeadsetKind::Speakers => "динамики",
                    HeadsetKind::Unknown => "неизвестно",
                };
                crate::log(&format!(
                    "Аудиоустройство: '{}' ({}), тип: {}, заряд: {}",
                    info.device_name,
                    info.full_name,
                    kind,
                    info.battery_percent
                        .map(|p| format!("{}%", p))
                        .unwrap_or_else(|| "н/д".to_string())
                ));
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
}
