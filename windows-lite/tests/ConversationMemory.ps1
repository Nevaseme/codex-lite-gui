# Run from pwsh -File, one process per build. Requires two ended, nonempty turns.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][guid]$ThreadId,
    [ValidateRange(0,2)][int]$SuccessfulTurns=2,
    [ValidateRange(1,5)][int]$Launches=5,
    [string]$OutputDirectory=(Join-Path $PSScriptRoot '../../target/measurements')
)
$ErrorActionPreference='Stop'
$Bin=(Get-Item -LiteralPath $Bin).FullName
$binDirectory=Split-Path -Parent $Bin
$agent=(Get-Item -LiteralPath (Join-Path $binDirectory 'codex-session.exe')).FullName
if (Get-Process -Name codex-session,codex-lite-gui,codex-gpui -ErrorAction SilentlyContinue) { throw 'Lite already in use' }
if (!(Test-Path Env:CODEX_HOME)) {$env:CODEX_HOME=Join-Path $HOME '.codex'}
if (!(Test-Path Env:CODEX_BIN)) {$env:CODEX_BIN=(Get-Command codex.exe).Source}
$env:CODEX_GPUI_CWD=(Resolve-Path "$PSScriptRoot\..\..").Path
$env:CODEX_LITE_TRACE_METHODS='1'
$env:CODEX_LITE_QA_THREAD=$ThreadId.ToString()
$runId=[guid]::NewGuid().ToString('N').Substring(0,8)
$dest=New-Item -ItemType Directory -Path (Join-Path $OutputDirectory $runId)
. "$PSScriptRoot\WindowSmoke.ps1"
function Get-TestStatus {& $agent status 2>$null | ConvertFrom-Json}
for ($i=1;$i -le $Launches;$i++) {
    $root=Join-Path $env:TEMP "lt-$runId-$i"
    $env:APPDATA=Join-Path $root 'app'
    $profileDir=New-Item -ItemType Directory -Path "$env:APPDATA\codex-gpui"
    @{route=@{Thread=$ThreadId.ToString()};width=1480;height=915;theme='dark'} | ConvertTo-Json |
        Set-Content -Encoding utf8NoBOM -LiteralPath "$profileDir\state.json"
    @{'lite-close'='backend';'seen-model-upgrade-list'=@('gpt-6.1-sol','gpt-6.1','gpt-6.3-astra','gpt-6.3','gpt-6','gpt-5.5','gpt-5.4','gpt-5.3-codex')} |
        ConvertTo-Json | Set-Content -Encoding utf8NoBOM -LiteralPath "$profileDir\host-settings.json"
    $watch=[Threading.CancellationTokenSource]::new()
    $windows=[WindowSmoke]::WatchTerminals($watch.Token)
    $service=$null; $ui=$null; $hwnd=0
    try {
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $service=Start-Process -FilePath $agent -ArgumentList '--serve' -WindowStyle Hidden -PassThru -WorkingDirectory $root -RedirectStandardError "$root\methods.log"
        for ($n=0;$n -lt 60;$n++) {
            Start-Sleep -Milliseconds 200
            if ($service.HasExited) {throw 'Broker unavailable'}
            $status=Get-TestStatus
            if ($status.ready) {break}
        }
        if (!$status.ready -or $status.pid -ne $service.Id -or $status.clients -or $status.busy){throw 'Unexpected session'}
        $broker=$clock.ElapsedMilliseconds
        $ui=Start-Process -FilePath $Bin -WindowStyle Hidden -PassThru -WorkingDirectory $root -ArgumentList "codex://threads/$ThreadId" -RedirectStandardError "$root\ui.log"
        for ($n=0;$n -lt 200;$n++) {
            Start-Sleep -Milliseconds 80
            if ($ui.HasExited) {throw 'Window exited'}
            $hwnd=[WindowSmoke]::Find($ui.Id)
            if ($hwnd -ne 0) {break}
        }
        if ($hwnd -eq 0){throw 'No window'}
        [void][WindowSmoke]::ShowWindowAsync($hwnd,4)
        $window=$clock.ElapsedMilliseconds-$broker
        $marker="$profileDir\qa-history-frame-2-success-$SuccessfulTurns"
        while(!(Test-Path -LiteralPath $marker)){
            if($ui.HasExited -or $clock.Elapsed.TotalSeconds -gt 60){throw 'No usable history frame'}
            Start-Sleep -Milliseconds 30
        }
        $history=$clock.ElapsedMilliseconds
        Write-Host "Launch $i, broker $broker ms, GUI handle $window ms, history $history ms, $dest"
        Start-Sleep -Seconds 15
        $status=Get-TestStatus
        if ($status.pid -ne $service.Id -or $status.clients -ne 1 -or $status.busy -or ![WindowSmoke]::IsWindowVisible($hwnd)){throw 'Not idle or not visible'}
        $log=Get-Content -Raw "$root\methods.log"
        if ($log -notmatch 'thread/turns/list' -or $log -match 'turn/start|thread/resume') {throw 'Expected read-only history'}
        if (!(Test-Path -LiteralPath "$profileDir\qa-history-frame-2-success-$SuccessfulTurns")) {
            throw 'Expected history and successful turn count did not reach the next UI frame'
        }
        if (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($ui.Id) AND Name='msedgewebview2.exe'"){throw 'Unexpected browser at idle'}
        & "$PSScriptRoot\..\Measure.ps1" -LiteBinDirectory $binDirectory -Label "history$i" -Seconds 60 -Rounds 1 -Interval 5 -OutputDirectory $dest.FullName | Where-Object Run -Match 'Lite' | Format-Table
        $watch.Cancel()
        $newTerminal=$windows.GetAwaiter().GetResult()
        [pscustomobject]@{Launch=$i;BrokerReadyMs=$broker;GuiHandleMs=$window;HistoryFrameMs=$history;SuccessfulTurns=$SuccessfulTurns;NewTerminal=$newTerminal} |
            Export-Csv -Append -NoTypeInformation -LiteralPath "$dest\starts.csv"
        if ($newTerminal){throw 'A new terminal was seen'}
    } finally {
        $watch.Cancel()
        [void]$windows.GetAwaiter().GetResult()
        $watch.Dispose()
        if ($service -and !$service.HasExited) {
            $status=Get-TestStatus
            if ($status.pid -eq $service.Id -and !$status.busy -and $status.clients -le 1) {
                if ($ui -and !$ui.HasExited -and $hwnd -ne 0 -and [WindowSmoke]::Find($ui.Id) -eq $hwnd) {
                    [void][WindowSmoke]::PostMessage($hwnd,0x10,0,0)
                    if (!$ui.WaitForExit(10000)) {throw 'Window still open'}
                }
                Start-Sleep -Milliseconds 650
                $status=Get-TestStatus
                if ($status.pid -eq $service.Id -and !$status.busy -and !$status.clients) {
                    & $agent quit | Out-Null
                    if (!$service.WaitForExit(12000)){throw 'Broker still running'}
                } else {throw 'Session in use'}
            } else {throw 'Session changed'}
        }
    }
}
