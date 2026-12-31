# Тихий автозапуск GameMode от имени администратора без окна консоли.
$ErrorActionPreference = 'Stop'
$logPath = Join-Path $env:TEMP 'configure_autostart.log'
try {
  "START $(Get-Date -Format o) admin=$([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)" | Out-File -Encoding utf8 $logPath
} catch {}

$exe = Join-Path $PSScriptRoot 'gamemode.exe'
$taskName = 'GameAutoWatch_AutoStart'

try {
$userId = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$xml = @"
<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><URI>\$taskName</URI><Description>Silent GameMode tray and game watcher</Description></RegistrationInfo>
  <Principals><Principal id="Author">
    <UserId>$userId</UserId>
    <LogonType>InteractiveToken</LogonType>
    <RunLevel>HighestAvailable</RunLevel>
  </Principal></Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>P3650D</ExecutionTimeLimit>
    <Hidden>true</Hidden>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <StartWhenAvailable>true</StartWhenAvailable>
    <IdleSettings>
      <Duration>PT10M</Duration><WaitTimeout>PT1H</WaitTimeout>
      <StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <UseUnifiedSchedulingEngine>true</UseUnifiedSchedulingEngine>
  </Settings>
  <Triggers><LogonTrigger><UserId>$env:USERDOMAIN\$env:USERNAME</UserId></LogonTrigger></Triggers>
  <Actions Context="Author"><Exec>
    <Command>"$exe"</Command><Arguments>--watch</Arguments>
  </Exec></Actions>
</Task>
"@
Register-ScheduledTask -TaskName $taskName -Xml $xml -Force | Out-Null
Enable-ScheduledTask -TaskName $taskName | Out-Null

$nvidiaTask = 'NVIDIA App SelfUpdate_{B2FE1952-0186-46C3-BAEC-A80AA35AC5B8}'
if (Get-ScheduledTask -TaskName $nvidiaTask -TaskPath '\' -ErrorAction SilentlyContinue) {
    Disable-ScheduledTask -TaskName $nvidiaTask -TaskPath '\' | Out-Null
    Write-Output "Disabled: $nvidiaTask"
}
"DONE $(Get-Date -Format o) configured $taskName" | Out-File -Encoding utf8 -Append $logPath
Write-Output "Configured: $taskName (Hidden, Highest, --watch, StopOnIdleEnd=false)"
} catch {
  "ERROR $($_.Exception.Message)" | Out-File -Encoding utf8 -Append $logPath
  throw
}
