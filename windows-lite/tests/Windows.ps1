# Exercises the Windows release in separated app and CLI profiles. No keyboard injection.
[CmdletBinding()]
param([string]$Bin,[ValidateSet('tray','backend','quit','original')][string]$Mode='backend',[int]$Cycles=1,[int]$IdleSeconds=5,[switch]$TraceMethods,[switch]$CheckTerminals,[string]$Fixture)
$ErrorActionPreference='Stop'
$originalEnvironment=@{}
foreach($name in 'APPDATA','LOCALAPPDATA','CODEX_HOME','CODEX_BIN','CODEX_GPUI_CWD','CODEX_LITE_TRACE_METHODS'){
    $originalEnvironment[$name]=[Environment]::GetEnvironmentVariable($name,'Process')
}
$Bin=(Resolve-Path $Bin).Path
$dir=Split-Path $Bin
$agent=Join-Path $dir 'codex-session.exe'
$root=Join-Path $env:TEMP ('lite-'+[guid]::NewGuid().ToString('N').Substring(0,8))
$env:APPDATA=Join-Path $root 'app'
$env:CODEX_HOME=Join-Path $root 'codex'
if($Fixture){
    $env:LOCALAPPDATA=Join-Path $root 'local'
    $env:CODEX_BIN=(Get-Item -LiteralPath $Fixture).FullName
}else{
    $env:CODEX_BIN=(Get-Command codex.exe).Source
}
$profileDir=Join-Path $env:APPDATA 'codex-gpui'
New-Item -Path $profileDir,$env:CODEX_HOME -ItemType Directory -Force | Out-Null
@{'lite-close'=$Mode}|ConvertTo-Json | Set-Content -Encoding utf8NoBOM -LiteralPath "$profileDir\host-settings.json"
$env:CODEX_GPUI_CWD=$root
Write-Host "Isolated profile $root"
. "$PSScriptRoot\WindowSmoke.ps1"
function Start-TestWindow {
    $time=[Diagnostics.Stopwatch]::StartNew()
    $child=Start-Process -FilePath $Bin -PassThru -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardError "$root\ui-$i.log"
    for($n=0;$n -lt 450;$n++){
        Start-Sleep -Milliseconds 100
        $child.Refresh()
        if($child.HasExited){Get-Content "$root\ui-$i.log" -Tail 4 | ForEach-Object {$_.Substring(0,[Math]::Min(180,$_.Length))};throw "App exited $($child.ExitCode)"}
        $handle=[WindowSmoke]::Find($child.Id)
        if($handle -ne 0){break}
    }
    if($handle -eq 0){$child.Kill($true);throw "No primary window ($($child.Id))"}
    $script:hwnd=$handle
    [void][WindowSmoke]::ShowWindowAsync($handle,4)
    Write-Host "Window $i PID $($child.Id), $($time.ElapsedMilliseconds) ms"
    return $child
}
function Get-SessionStatus {& $agent status 2>$null | ConvertFrom-Json}
$first=$null
$p=$null
$session=$null
$watch=$null
try{
    if($CheckTerminals){
        $stop=[Threading.CancellationTokenSource]::new()
        $watch=[WindowSmoke]::WatchTerminals($stop.Token)
    }
    if($TraceMethods -and $Mode -ne 'original'){
        $env:CODEX_LITE_TRACE_METHODS='1'
        $session=Start-Process -FilePath $agent -ArgumentList '--serve' -WindowStyle Hidden -WorkingDirectory $root -PassThru -RedirectStandardError "$root\methods.log"
        Start-Sleep -Milliseconds 800
    }
    for($i=1;$i -le $Cycles;$i++){
        $p=Start-TestWindow
        Start-Sleep -Seconds $IdleSeconds
        if($Mode -ne 'original'){
            $status=Get-SessionStatus
            if(!$status.ready -or $status.clients -ne 1){throw "Expected one connected UI ($status)"}
            if($first -and $first -ne $status.pid){throw 'Duplicate session detected'}
            $first=$status.pid
            Write-Host "Session $first, clients $($status.clients)"
        }
        [void][WindowSmoke]::PostMessage($hwnd,0x10,0,0)
        if($Mode -eq 'tray'){
            Start-Sleep -Seconds 1
            if($p.HasExited -or [WindowSmoke]::IsWindowVisible($hwnd)){throw 'Tray did not retain a hidden window'}
            if((Get-SessionStatus).tray){throw 'Duplicate background icon while GUI is in the tray'}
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
            $status=Get-SessionStatus
            if($status.pid -ne $first -or $status.clients -ne 0){throw 'Session was lost or UI remained connected'}
        }elseif($Mode -eq 'quit' -and (Get-Process -Id $first -ErrorAction SilentlyContinue)){throw 'Session still running'}
    }
    if($watch){
        $stop.Cancel()
        if($watch.GetAwaiter().GetResult()){throw 'Unexpected terminal opened during the GUI test.'}
        Write-Host 'PASS no new terminal windows'
    }
    Write-Host "PASS $Mode"
}finally{
    try {
        if($p -and !$p.HasExited -and $p.Path -eq $Bin){$p.Kill($Mode -eq 'original');$p.WaitForExit()}
        if(($Mode -ne 'original') -and (Test-Path $agent)){& $agent quit 2>$null | Out-Null}
        if($TraceMethods -and $session){$null=$session.WaitForExit(3000);Get-Content -LiteralPath "$root\methods.log" -Tail 25}
    }finally{
        if($watch){
            $stop.Cancel()
            [void]$watch.GetAwaiter().GetResult()
            $stop.Dispose()
        }
        foreach($name in $originalEnvironment.Keys){
            # PowerShell binds a null string argument as an empty string.
            # An empty CODEX_GPUI_CWD is an invalid CreateProcess directory.
            if($null -eq $originalEnvironment[$name]){
                Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
            }else{
                [Environment]::SetEnvironmentVariable($name,$originalEnvironment[$name],'Process')
            }
        }
    }
}
