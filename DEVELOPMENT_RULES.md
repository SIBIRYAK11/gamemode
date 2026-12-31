# GameMode — правила стабильной и безопасной разработки (Windows 11)

## Стек
- **Только PowerShell 7.7.1 (`pwsh.exe`) и чистый Rust.** Никогда не использовать `powershell.exe` (5.1) и `.bat`/`.cmd`-костыли для сборки, обновления или автоматизации.
- Windows API — исключительно через официальный крейт `windows`; низкоуровневые NT-вызовы (`NtSetSystemInformation`, `NtQuery/SetInformationProcess`) — динамически из `ntdll.dll` через `GetProcAddress`, без WDK-сборок.
- Сборка: `cargo build --release` с `CARGO_HOME`/`RUSTUP_HOME`/`TEMP`/`TMP` на диске `F:`.

## Обратимость и State Recovery
- Перед любым изменением приоритетов, EcoQoS, I/O- и memory-приоритетов, служб — сохранить исходное состояние в `State\gamemode_active.state`.
- Обязательный 100% откат при: выключении GameMode, закрытии окна/выходе из трея, завершении сессии Windows, аварийной перезагрузке (при следующем старте обнаружен незавершённый state → откат выполняется первым делом).
- Разрешены только обратимые действия: приоритеты процессов, EcoQoS, приоритеты памяти/I/O, остановка строго оговорённого списка некритичных служб (`SysMain`, `WSearch`) с сохранением типа старта, сброс рабочих наборов и системного кэша.

## Категорические запреты (не ломать Windows)
- Не менять системные файлы, Защитник Windows, Memory Compression, файл подкачки, питание, сеть/DNS/маршрутизацию, службу `zapret`, звуковые службы и службы обновлений.
- Не трогать реестр интерфейса: `MinAnimate`, проводник, панель задач, обои, горячие клавиши.
- Не завершать и не замораживать (Suspend) процессы из WhiteList.

## Жёсткий WhiteList
Fences/MyFences, Wallpaper Engine, Discord, Snapix, Ножницы (`SnippingTool.exe`, `ScreenClippingHost.exe`), `WpnService`, `rustyfiles.exe`, `argus.exe`, `gameboost.exe`, `zapret`, `explorer.exe`, `dwm.exe`, `svchost.exe`, `csrss.exe`, `System`, `Memory Compression`, `audiodg.exe` и игровые процессы.
Проверка WhiteList выполняется **до любого** вызова WinAPI, меняющего состояние процесса.

## Защита от падений
- **Запрещено `unwrap()` и `expect()` в рабочем коде `src/`** — только безопасная обработка `Result`/`Option` и мягкое логирование.
- Перед привилегированными вызовами — явная проверка прав администратора (`IsUserAnAdmin`) и запрос привилегий (`SeProfileSingleProcessPrivilege`, `SeDebugPrivilege`, `SeIncreaseQuotaPrivilege`) без `unwrap()`.
- Все фоновые операции выполняются в отдельном воркере; поток UI не блокируется.
