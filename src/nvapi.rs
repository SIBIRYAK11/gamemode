// Безопасная работа с профилями драйвера NVIDIA.
// nvapi64.dll экспортирует NvAPI_* только по ординалам (GetProcAddress по имени
// возвращает 0 без nvapi64.lib из Driver SDK), поэтому вместо непроверенных
// ординалов и числовых ID DRS выполняется полный транзакционный бэкап базы
// профилей DRS и её возврат при выключении GameMode.
// Частоты, вольтаж, вентиляторы, лимиты мощности и NVIDIA App оверлей НЕ трогаются.

use std::fs;
use std::path::Path;

use crate::state::{Snapshot, STATE_DIR};

const DRS_DIR: &str = r"C:\ProgramData\NVIDIA Corporation\Drs";
const DRS_FILES: &[&str] = &["nvdrsdb0.bin", "nvdrsdb1.bin", "nvdrssel.bin"];

pub fn apply(snap: &mut Snapshot, log: &dyn Fn(&str)) {
    let backup_dir = format!("{}\\nvapi_drs_backup_{}", STATE_DIR, crate::stamp());
    let mut copied = 0usize;
    for name in DRS_FILES {
        let src = Path::new(DRS_DIR).join(name);
        if let Ok(bytes) = fs::read(&src) {
            let _ = fs::create_dir_all(&backup_dir);
            if fs::write(Path::new(&backup_dir).join(name), &bytes).is_ok() {
                copied += 1;
            }
        }
    }
    if copied > 0 {
        if snap.nvidia_backup.is_none() {
            snap.nvidia_backup = Some(backup_dir.clone());
        }
        log(&format!(
            "NVIDIA DRS backup: {} files in {} (clocks/fans/voltage/overlay untouched)",
            copied, backup_dir
        ));
    } else {
        log("NVIDIA DRS: profile DB unavailable; DRS settings not modified (DirectX GPU preference used)");
    }
}

pub fn restore(backup: Option<&str>, log: &dyn Fn(&str)) {
    let Some(dir) = backup else {
        return;
    };
    let mut restored = 0usize;
    for name in DRS_FILES {
        let src = Path::new(dir).join(name);
        if let Ok(bytes) = fs::read(&src) {
            let dst = Path::new(DRS_DIR).join(name);
            if fs::write(&dst, &bytes).is_ok() {
                restored += 1;
            }
        }
    }
    log(&format!("NVIDIA DRS rollback: {} files restored from {}", restored, dir));
}
