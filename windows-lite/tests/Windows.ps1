# Exercises the Windows release in separated app and CLI profiles. No keyboard injection.
[CmdletBinding()]
param([string]$Bin,[ValidateSet('tray','backend','quit','original')][string]$Mode='backend',[int]$Cycles=1,[int]$IdleSeconds=5)
$ErrorActionPreference='Stop'
$Bin=(Resolve-Path $Bin).Path
$dir=Split-Path $Bin
$agent=Join-Path $dir 'codex-session.exe'
$root=Join-Path $env:TEMP ('lite-'+[guid]::NewGuid().ToString('N').Substring(0,8))
$env:APPDATA=Join-Path $root 'app'
$env:CODEX_HOME=Join-Path $root 'codex'
$env:CODEX_BIN=(Get-Command codex.exe).Source
$profileDir=Join-Path $env:APPDATA 'codex-gpui'
New-Item -Path $profileDir,$env:CODEX_HOME -ItemType Directory -Force | Out-Null
@{'lite-close'=$Mode}|ConvertTo-Json | Set-Content -Encoding utf8NoBOM -LiteralPath "$profileDir\host-settings.json"
$env:CODEX_GPUI_CWD=$root
Write-Host "Isolated profile $root"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WindowSmoke {
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w,uint msg,IntPtr key,IntPtr arg);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
}
'@
function Start-TestWindow {
    $time=[Diagnostics.Stopwatch]::StartNew()
    $child=Start-Process -FilePath $Bin -PassThru -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardError "$root\ui-$i.log"
    for($n=0;$n -lt 200;$n++){
        Start-Sleep -Milliseconds 100
        $child.Refresh()
        if($child.HasExited){Get-Content "$root\ui-$i.log" -Tail 6;throw "App exited $($child.ExitCode)"}
        if($child.MainWindowHandle -ne 0){break}
    }
    if($child.MainWindowHandle -eq 0){throw "No primary window ($($child.Id))"}
    Write-Host "Window $i PID $($child.Id), $($time.ElapsedMilliseconds) ms"
    return $child
}
function Get-SessionStatus {& $agent status 2>$null | ConvertFrom-Json}
$first=$null
try{
    for($i=1;$i -le $Cycles;$i++){
        $p=Start-TestWindow
        $hwnd=$p.MainWindowHandle
        Start-Sleep -Seconds $IdleSeconds
        if($Mode -ne 'original'){
            $status=Get-SessionStatus
            if(!$status.ready -or $status.clients -lt 1){throw 'The UI did not initialize the backend'}
            if($first -and $first -ne $status.pid){throw 'Duplicate session detected'}
            $first=$status.pid
            Write-Host "Session $first, clients $($status.clients)"
        }
        [void][WindowSmoke]::PostMessage($hwnd,0x10,0,0)
        if($Mode -eq 'tray'){
            Start-Sleep -Seconds 1
            if($p.HasExited -or [WindowSmoke]::IsWindowVisible($hwnd)){throw 'Tray did not retain a hidden window'}
            # Simulate the notification area's left-click callback on this test window only.
            [void][WindowSmoke]::PostMessage($hwnd,(0x8000+219),0xCEA,0x202)
            Start-Sleep -Seconds 1
            if(![WindowSmoke]::IsWindowVisible($hwnd)){throw 'Tray restore failed'}
            Write-Host 'Hidden and restored the same window'
            break
        }
        if(!$p.WaitForExit(12000)){throw 'Window did not close'}
        Start-Sleep -Milliseconds 700
        if($Mode -eq 'backend'){
            if((Get-SessionStatus).pid -ne $first){throw 'Session was lost'}
        }elseif($Mode -eq 'quit' -and (Get-Process -Id $first -ErrorAction SilentlyContinue)){throw 'Session still running'}
    }
    Write-Host "PASS $Mode"
}finally{
    if($p -and !$p.HasExited -and $p.Path -eq $Bin){$p.Kill($true);$p.WaitForExit()}
    if(($Mode -ne 'original') -and (Test-Path $agent)){& $agent quit 2>$null | Out-Null}
    $global:LASTEXITCODE=0
}
