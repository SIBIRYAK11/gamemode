// Живой монитор нагрузки: CPU (GetSystemTimes), RAM (memory_status), GPU (nvidia-smi).
// Опрос идёт в фоновом потоке, UI лишь читает готовый снимок.

use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub gpu_percent: f32,
    pub gpu_temp_c: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
}

#[repr(C)]
struct FileTime {
    lo: u32,
    hi: u32,
}

impl FileTime {
    fn as_u64(&self) -> u64 {
        ((self.hi as u64) << 32) | self.lo as u64
    }
}

impl Default for FileTime {
    fn default() -> Self {
        Self { lo: 0, hi: 0 }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
}

fn cpu_times() -> Option<(u64, u64)> {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    let total = kernel.as_u64() + user.as_u64();
    Some((idle.as_u64(), total))
}

fn query_gpu() -> Option<(f32, f32)> {
    let out = crate::run_quiet(
        "nvidia-smi",
        &[
            "--query-gpu=utilization.gpu,temperature.gpu",
            "--format=csv,noheader,nounits",
        ],
    )?;
    let line = out.lines().next()?.trim();
    let mut parts = line.split(',').map(|s| s.trim());
    let util = parts.next()?.parse::<f32>().ok()?;
    let temp = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
    Some((util, temp))
}

static LIVE: OnceLock<Mutex<Live>> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

fn slot() -> &'static Mutex<Live> {
    LIVE.get_or_init(|| Mutex::new(Live::default()))
}

pub fn get() -> Live {
    slot().lock().map(|g| *g).unwrap_or_default()
}

pub fn start_monitor() {
    if STARTED.set(()).is_err() {
        return;
    }
    thread::spawn(move || {
        let mut prev: Option<(u64, u64)> = cpu_times();
        let mut gpu_counter = 0u32;
        loop {
            let mut live = Live::default();
            if let Some((idle, total)) = cpu_times() {
                if let Some((pidle, ptotal)) = prev {
                    let dt = total.saturating_sub(ptotal) as f64;
                    let di = idle.saturating_sub(pidle) as f64;
                    if dt > 0.0 {
                        live.cpu_percent = ((dt - di) / dt * 100.0).clamp(0.0, 100.0) as f32;
                    }
                }
                prev = Some((idle, total));
            }
            if let Some(m) = crate::memory::memory_status() {
                live.ram_percent = m.load_percent as f32;
                live.ram_total_gb = m.total_gb as f32;
                live.ram_used_gb = (m.total_gb - m.avail_gb).max(0.0) as f32;
            }
            // nvidia-smi запускаем раз в ~4.5 секунды, чтобы не создавать лишнюю нагрузку.
            if gpu_counter % 3 == 0 {
                if let Some((util, temp)) = query_gpu() {
                    if let Ok(mut g) = slot().lock() {
                        g.gpu_percent = util;
                        g.gpu_temp_c = temp;
                    }
                }
            }
            gpu_counter = gpu_counter.wrapping_add(1);
            {
                let old_gpu = slot().lock().map(|g| (g.gpu_percent, g.gpu_temp_c)).unwrap_or((0.0, 0.0));
                live.gpu_percent = old_gpu.0;
                live.gpu_temp_c = old_gpu.1;
                if let Ok(mut g) = slot().lock() {
                    *g = live;
                }
            }
            thread::sleep(Duration::from_millis(1500));
        }
    });
}
