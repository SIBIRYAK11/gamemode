// Одиночный экземпляр + быстрая связь с уже запущенным процессом.
// CreateMutexW определяет, кто первый; Named Pipe (с низкой целостностью SDDL)
// передаёт команду без блокировок; RegisterWindowMessageW — запасной канал.

use std::sync::{Arc, Mutex};
use std::thread;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, OPEN_EXISTING,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, NAMED_PIPE_MODE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    RegisterWindowMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_USER,
};

const MUTEX_NAME: &str = r"Local\GameMode_SingleInstance_Mutex";
const PIPE_NAME: &str = r"\\.\pipe\GameMode_SingleInstance";
const WINDOW_MSG_NAME: &str = "GameMode_SingleInstance_Command";
// СDDL: доступ Everyone + метка низкой целостности, чтобы клиент из обычного
// процесса мог написать в pipe, созданный повышенным экземпляром.
const PIPE_SDDL: &str = "D:P(A;;GA;;;WD)(A;;GA;;;SY)S:(ML;;NW;;;LW)";
pub const WM_GAMEMODE_IPC: u32 = WM_USER + 77;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Toggle = 1,
    Show = 2,
    Clean = 3,
    On = 4,
    Off = 5,
    Exit = 6,
    Trim = 7, // внутренняя команда: ужимание нефокусных фоновых процессов
    ReloadModules = 8, // внутренняя команда: пересобрать активные модули
    AutoOptimize = 9,  // «Подобрать оптимально для вашего ПК»
    CleanCaches = 10,  // очистка Temp / шейдерного кэша
    FullRollback = 11, // полный откат изменений GameMode
    CleanAll = 12,     // все ускорения: файловые кэши + очистка ОЗУ
    AutoOff = 13,      // авто-выключение рантайма (флаг game_mode_enabled сохраняется)
    ResumeSaved = 14,  // авто-восстановление рантайма при старте (реестр не трогается)
}

impl Command {
    pub fn from_u32(v: u32) -> Option<Self> {
        match v {
            1 => Some(Self::Toggle),
            2 => Some(Self::Show),
            3 => Some(Self::Clean),
            4 => Some(Self::On),
            5 => Some(Self::Off),
            6 => Some(Self::Exit),
            7 => Some(Self::Trim),
            8 => Some(Self::ReloadModules),
            9 => Some(Self::AutoOptimize),
            10 => Some(Self::CleanCaches),
            11 => Some(Self::FullRollback),
            12 => Some(Self::CleanAll),
            13 => Some(Self::AutoOff),
            14 => Some(Self::ResumeSaved),
            _ => None,
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Возвращает HANDLE мьютекса для первого экземпляра, иначе None.
/// Мьютекс НЕ закрывается до завершения процесса.
pub fn acquire_single_instance() -> Option<HANDLE> {
    let name = wide(MUTEX_NAME);
    unsafe {
        let h = CreateMutexW(None, false, PCWSTR(name.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(h)
    }
}

fn send_via_window(cmd: Command) -> bool {
    unsafe {
        let msg = RegisterWindowMessageW(PCWSTR(wide(WINDOW_MSG_NAME).as_ptr()));
        if msg == 0 {
            return false;
        }
        SendMessageTimeoutW(
            HWND(0xffff_usize as *mut std::ffi::c_void), // HWND_BROADCAST
            msg,
            WPARAM(cmd as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            300,
            None,
        ) != LRESULT(0)
    }
}

/// Отправляет команду первому экземпляру и сразу возвращается (без ожидания ответа).
pub fn send_command(cmd: Command) -> bool {
    let name = wide(PIPE_NAME);
    let code = cmd as u32;
    let payload = code.to_le_bytes();
    unsafe {
        let h = CreateFileW(
            PCWSTR(name.as_ptr()),
            0x4000_0000, // GENERIC_WRITE
            FILE_SHARE_MODE(3),
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        );
        if let Ok(h) = h {
            let mut written = 0u32;
            let ok = WriteFile(h, Some(&payload), Some(&mut written), None).is_ok()
                && written == payload.len() as u32;
            let _ = CloseHandle(h);
            if ok {
                return true;
            }
        }
    }
    send_via_window(cmd)
}

fn build_security_attributes() -> Option<SECURITY_ATTRIBUTES> {
    let sddl = wide(PIPE_SDDL);
    let mut sd = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            1, // SDDL_REVISION_1
            &mut sd,
            None,
        )
        .ok()?;
        Some(SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        })
    }
}

/// Серверная нить: принимает 4-байтовые команды и складывает в очередь.
/// Нить не join'ится — при выходе процесса завершается вместе с ним.
pub fn start_pipe_server(queue: Arc<Mutex<Vec<Command>>>, log: Arc<dyn Fn(&str) + Send + Sync>) {
    thread::spawn(move || {
        let name = wide(PIPE_NAME);
        let sa = build_security_attributes();
        loop {
            unsafe {
                let server = CreateNamedPipeW(
                    PCWSTR(name.as_ptr()),
                    FILE_FLAGS_AND_ATTRIBUTES(1), // PIPE_ACCESS_INBOUND
                    NAMED_PIPE_MODE(PIPE_TYPE_BYTE.0 | PIPE_WAIT.0 | PIPE_REJECT_REMOTE_CLIENTS.0),
                    4,
                    1024,
                    1024,
                    1000,
                    sa.as_ref().map(|s| s as *const SECURITY_ATTRIBUTES),
                );
                if server.is_invalid() || server.0.is_null() {
                    log("WARN: CreateNamedPipeW failed");
                    thread::sleep(std::time::Duration::from_secs(2));
                    continue;
                }
                let _ = ConnectNamedPipe(server, None);
                let mut buf = [0u8; 4];
                let mut got = 0u32;
                if ReadFile(server, Some(&mut buf), Some(&mut got), None).is_ok() && got == 4 {
                    let code = u32::from_le_bytes(buf);
                    if let Some(cmd) = Command::from_u32(code) {
                        log(&format!("IPC command: {:?}", cmd));
                        if let Ok(mut q) = queue.lock() {
                            q.push(cmd);
                        }
                    }
                }
                let _ = DisconnectNamedPipe(server);
                let _ = CloseHandle(server);
            }
        }
    });
}
