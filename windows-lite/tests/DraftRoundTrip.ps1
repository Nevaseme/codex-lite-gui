# Run from a fresh pwsh -File with a completed, two-turn test conversation.
# Characters go only to our own test window. Never press Enter or read other windows' contents.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Build,
    [Parameter(Mandatory)][guid]$ThreadId,
    [ValidateRange(0,2)][int]$SuccessfulTurns=1,
    [switch]$MeasureHistory
)
$ErrorActionPreference='Stop'
if(Get-Process -Name codex-session,codex-lite-gui,codex-gpui -ErrorAction SilentlyContinue){throw 'Lite already open'}
$agent=(Get-Item -LiteralPath "$Build/codex-session.exe").FullName
$bin=(Get-Item -LiteralPath "$Build/codex-lite-gui.exe").FullName
. "$PSScriptRoot/WindowSmoke.ps1"
$env:CODEX_GPUI_CWD=(Resolve-Path "$PSScriptRoot/../..").Path
$env:CODEX_HOME=Join-Path $HOME '.codex'
$env:CODEX_BIN=(Get-Command codex.exe).Source
$env:CODEX_LITE_TRACE_METHODS='1'
$env:CODEX_LITE_QA_THREAD=$ThreadId.ToString()
$env:CODEX_LITE_QA_MEASURE='1'
$root=New-Item -ItemType Directory -Path (Join-Path $env:TEMP ("lite-draft-"+[guid]::NewGuid().ToString('N')))
$env:APPDATA=Join-Path $root 'app'
$d=New-Item -ItemType Directory -Path "$env:APPDATA/codex-gpui"
$state=Join-Path $d 'state.json'
$id=$ThreadId.ToString()
@{route=@{Thread=$id};width=1480;height=915;theme='dark'} | ConvertTo-Json | Set-Content -LiteralPath $state -Encoding utf8NoBOM
@{'lite-plugin-modes'=@{'firebase@openai-curated-remote'='demand';'build-ios-apps@openai-curated-remote'='off'};'lite-close'='backend';'seen-model-upgrade-list'=@('gpt-6.3-astra','gpt-6.3','gpt-6.1-sol','gpt-6.1','gpt-6','gpt-5.5','gpt-5.4','gpt-5.3-codex')} |
    ConvertTo-Json | Set-Content -LiteralPath "$d/host-settings.json" -Encoding utf8NoBOM
function Get-DraftTestStatus { & $agent status 2>$null | ConvertFrom-Json }
function Test-DraftWindow {
    return $ui -and !$ui.HasExited -and $hwnd -ne 0 -and [WindowSmoke]::Find($ui.Id) -eq $hwnd
}
function Close-DraftWindow {
    $s=Get-DraftTestStatus
    if($s.pid -ne $service.Id -or $s.clients -ne 1 -or $s.busy -or !(Test-DraftWindow)){throw 'Unexpected session or window'}
    if(![WindowSmoke]::PostMessage($hwnd,0x10,0,0) -or !$ui.WaitForExit(15000)){throw 'Window did not close'}
    Start-Sleep -Milliseconds 700
}
$marker=Join-Path $d "qa-history-frame-2-success-$SuccessfulTurns"
$watch=[Threading.CancellationTokenSource]::new()
$terminal=[WindowSmoke]::WatchTerminals($watch.Token)
$service=$null
$ui=$null
$hwnd=0
$expected=''
try {
    $service=Start-Process -FilePath $agent -ArgumentList '--serve' -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardError "$root/methods.log"
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 200
        if($service.HasExited -or $clock.Elapsed.TotalSeconds -gt 30){throw 'Startup failed'}
        $s=Get-DraftTestStatus
    } until ($s.ready)
    foreach($part in '下書き確認','続き') {
        $s=Get-DraftTestStatus
        if($s.pid -ne $service.Id -or $s.clients -or $s.busy){throw 'Unexpected broker'}
        if(Test-Path -LiteralPath $marker){
            Rename-Item -LiteralPath $marker -NewName 'first-frame-verified'
        }
        $hwnd=0
        $clock.Restart()
        $ui=Start-Process -FilePath $bin -ArgumentList "codex://threads/$id" -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardError "$root/ui-$($expected.Length).log"
        do {
            Start-Sleep -Milliseconds 80
            if($ui.HasExited -or $clock.Elapsed.TotalSeconds -gt 35){throw 'No GUI'}
            $hwnd=[WindowSmoke]::Find($ui.Id)
        } until ($hwnd -ne 0)
        [void][WindowSmoke]::ShowWindowAsync($hwnd,4)
        while(!(Test-Path -LiteralPath $marker)){
            if($ui.HasExited -or $clock.Elapsed.TotalSeconds -gt 60){throw 'No history frame'}
            Start-Sleep -Milliseconds 80
        }
        if($MeasureHistory -and !$expected.Length){
            Start-Sleep -Seconds 15
            $s=Get-DraftTestStatus
            $log=Get-Content -Raw -LiteralPath "$root/methods.log"
            if($s.busy -or $s.pid -ne $service.Id -or $s.clients -ne 1 -or $log -notmatch 'thread/turns/list' -or $log -match 'thread/resume|turn/start'){throw 'Expected read-only history'}
            $folder=Split-Path -Parent $bin
            $output=Join-Path $root 'measure'
            & "$PSScriptRoot/../Measure.ps1" -LiteBinDirectory $folder -Label history -Seconds 60 -Rounds 1 -Interval 5 -OutputDirectory $output | Out-Null
            $rows=@(Get-ChildItem -LiteralPath $output -Filter 'history-*.csv'|Import-Csv|Where-Object App -eq 'Lite')
            if(!$rows.Count -or ($rows | Where-Object {$_.MissingPrivateSamples -ne '0' -or $_.BuildRunning -eq 'True' -or [int]$_.Count -lt 3})){throw 'Missing counters or build running'}
            foreach($field in 'PrivateMiB','GuiMiB'){
                $v=@($rows|ForEach-Object {[double]$_.$field}|Sort-Object)
                $n=$v.Count
                $median=($v[[math]::Floor(($n-1)/2)]+$v[[math]::Floor($n/2)])/2
                Write-Host "$field median $median samples $n min $($v[0]) max $($v[-1])"
            }
        }
        Start-Sleep -Milliseconds 800
        if(!(Test-DraftWindow) -or ![WindowSmoke]::IsWindowVisible($hwnd)){throw 'Window changed'}
        foreach($ch in $part.ToCharArray()){
            if(!(Test-DraftWindow) -or ![WindowSmoke]::PostMessage($hwnd,0x102,[int]$ch,1)){throw 'Character input failed'}
        }
        $expected+=$part
        Start-Sleep -Seconds 4
        Close-DraftWindow
        $saved=Get-Content -LiteralPath $state -Raw |ConvertFrom-Json -AsHashtable
        if($saved.drafts[$id] -cne $expected){throw "Draft mismatch after $($expected.Length) test characters"}
        Write-Host "History rendered, draft verified after normal close ($($expected.Length) characters)"
    }
    if((Get-Content -Raw -LiteralPath "$root/methods.log") -match 'turn/start|turn/steer|thread/queue/add'){throw 'Unexpected submission'}
} finally {
    try {
        if($service -and !$service.HasExited){
            if(Test-DraftWindow){Close-DraftWindow}
            $s=Get-DraftTestStatus
            if ($s.pid -ne $service.Id -or $s.busy -or $s.clients){throw 'Unexpected backend state'}
            & $agent quit | Out-Null
            if(!$service.WaitForExit(15000)){throw 'Backend did not exit'}
        }
    } finally {
        $watch.Cancel()
        $newTerminal=$terminal.GetAwaiter().GetResult()
        $watch.Dispose()
    }
}
if($newTerminal){throw 'Terminal window appeared'}
Write-Host 'Verified GUI restart, no submission, no new terminal, normal backend exit.'
