# Run in a fresh pwsh. Launch only trusted builds with the same installed Codex.
[CmdletBinding()]
param([Parameter(Mandatory)][guid]$ThreadId,
      [Parameter(Mandatory)][string]$Builds,
      [ValidateRange(1,10)][int]$Rounds=1,
      [ValidateRange(10,120)][int]$Seconds=60,
      [switch]$RequireHistoryFrame,
      [switch]$HomeView,
      [switch]$SmallWindow,
      [switch]$DemandProfile,
      [switch]$ShowBehind,
      [switch]$NoHeapOptimization)
$ErrorActionPreference='Stop'
if(Get-Process -Name codex-session,codex-gpui,codex-lite-gui -ErrorAction SilentlyContinue){throw 'Lite in use'}
$versions=@($Builds.Split(',')|ForEach-Object {Get-Item -LiteralPath $_})
$env:CODEX_HOME=Join-Path $HOME '.codex'
$env:CODEX_BIN=(Get-Command codex.exe).Source
$env:CODEX_LITE_TRACE_METHODS='1'
$env:CODEX_GPUI_CWD=(Resolve-Path "$PSScriptRoot\..\..").Path
$env:CODEX_LITE_QA_THREAD=$ThreadId.ToString()
$env:CODEX_LITE_QA_MEASURE='1'
if ($NoHeapOptimization){$env:CODEX_LITE_KEEP_HEAP_CACHE='1'}
$tag=[guid]::NewGuid().ToString('N').Substring(0,8)
$dest=New-Item -ItemType Directory -Path "$env:CODEX_GPUI_CWD\target\measurements\diag-$tag"
. "$PSScriptRoot\WindowSmoke.ps1"
Add-Type -Path "$PSScriptRoot\Footprint.cs"
function Get-TestStatus {& $agent status 2>$null |ConvertFrom-Json}
function Get-Snapshot {
    $all=Get-CimInstance Win32_Process -Property Name,ProcessId,ParentProcessId,CreationDate,PrivatePageCount,ThreadCount
    $ids=@{($ui.Id)=$ui.StartTime;($service.Id)=$service.StartTime}
    do {
        $changed=$false
        foreach($item in $all) {
            $owner=[int]$item.ParentProcessId
            $child=[int]$item.ProcessId
            if($ids.ContainsKey($owner) -and !$ids.ContainsKey($child) -and $item.CreationDate -ge $ids[$owner]){
                $ids[$child]=$item.CreationDate
                $changed=$true
            }
        }
    } while($changed)
    $perf=@{}
    foreach($p in (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Property IDProcess,WorkingSetPrivate)){$perf[[int]$p.IDProcess]=[long]$p.WorkingSetPrivate}
    # UMA allocations can overlap other counters and are never added to private RAM.
    $shared=$null
    $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Property Name,SharedUsage -ErrorAction SilentlyContinue
    foreach($g in $gpu){
        if($g.Name -match '^pid_(\d+)_' -and $ids.ContainsKey([int]$Matches[1])){
            $shared=[long]$shared+[long]$g.SharedUsage
        }
    }
    $total=0L;$private=0L;$miss=0;$engine=0L;$cliThreads=0
    foreach($item in $all){
        $id=[int]$item.ProcessId
        if(!$ids.ContainsKey($id)){continue}
        if(!$perf.ContainsKey($id)){$miss++}
        $total+=$perf[$id]
        $private+=[long]$item.PrivatePageCount
        if($item.Name -eq 'codex.exe'){
            $engine+=$perf[$id]
            $cliThreads+=[int]$item.ThreadCount
        }
    }
    if([WindowSmoke]::Find($ui.Id) -ne $hw -or ![WindowSmoke]::IsWindowVisible($hw)){throw 'Not shown'}
    $m=[LiteFootprint]::Sample($ui,$hw)
    [pscustomobject]@{
        Run=$i; Build=$name; FromFrameSec=[math]::Round($clock.Elapsed.TotalSeconds,2); ReadyMs=$ready
        HistoryFrame=[bool]$RequireHistoryFrame
        Processes=$ids.Count; Missing=$miss; BuildRunning=([bool]($all.Name -match '^(rustc|link|cl|cmake)\.exe$'))
        Dedicated=[math]::Round($total/1MB,2);Commit=[math]::Round($private/1MB,2)
        SharedGpu=if($null -ne $shared){[math]::Round($shared/1MB,2)}
        Cli=[math]::Round($engine/1MB,2);Gui=[math]::Round($perf[$ui.Id]/1MB,2)
        Session=[math]::Round($perf[$service.Id]/1MB,2)
        Other=[math]::Round(($total-$engine-$perf[$ui.Id]-$perf[$service.Id])/1MB,2)
        DemandProfile=[bool]$DemandProfile;CliThreads=$cliThreads;Behind=[bool]$ShowBehind
        FreeMiB=[math]::Round((Get-CimInstance Win32_OperatingSystem -Property FreePhysicalMemory).FreePhysicalMemory/1024,2)
        GuiPrivate=$m[0];GuiImages=$m[1];GuiMapped=$m[2];GuiLarge=$m[3];GuiSmall=$m[4];GuiShareable=$m[5]
        Home=[bool]$HomeView;Small=[bool]$SmallWindow;KeepHeap=[bool]$NoHeapOptimization
        RegionKiB=[LiteFootprint]::LargeRegions
    }
}
Write-Host "$dest"
for($i=1;$i -le $Rounds;$i++){
    for($pos=0;$pos -lt $versions.Count;$pos++){
        $v=$versions[($i-1+$pos)%$versions.Count]
        $name=$v.Name
        $agent=(Get-Item -LiteralPath "$v\codex-session.exe").FullName
        $bin=(Get-Item -LiteralPath "$v\codex-lite-gui.exe").FullName
        $root=Join-Path $env:TEMP "lr-$tag-$i-$pos"
        $env:APPDATA=Join-Path $root 'app'
        $d=New-Item -ItemType Directory -Path "$env:APPDATA\codex-gpui"
        $settings=@{route=@{Thread=$ThreadId.ToString()};width=1480;height=915;theme='dark'}
        if($HomeView){$settings.route='Home'}
        if($SmallWindow){$settings.width=940;$settings.height=640}
        $settings |ConvertTo-Json|Set-Content -LiteralPath "$d\state.json" -Encoding utf8NoBOM
        $preferences=@{'lite-close'='backend';'seen-model-upgrade-list'=@('gpt-6.1-sol','gpt-6.1','gpt-6.3-astra','gpt-6.3','gpt-6','gpt-5.5','gpt-5.4','gpt-5.3-codex')}
        if($DemandProfile){
            $preferences['lite-plugin-modes']=@{'firebase@openai-curated-remote'='demand';'build-ios-apps@openai-curated-remote'='off'}
        }
        $preferences|ConvertTo-Json -Depth 4|Set-Content -Encoding utf8NoBOM -LiteralPath "$d\host-settings.json"
        $ui=$null;$hw=0;$service=$null
        $clock=[Diagnostics.Stopwatch]::StartNew()
        try {
            $service=Start-Process -FilePath $agent -WorkingDirectory $root -ArgumentList '--serve' -WindowStyle Hidden -PassThru -RedirectStandardError "$root\methods.log"
            do {
                Start-Sleep -Milliseconds 200
                if($service.HasExited -or $clock.Elapsed.TotalSeconds -gt 25){throw 'No service'}
                $s=Get-TestStatus
            } until ($s.ready)
            if($s.pid -ne $service.Id -or $s.busy -or $s.clients){throw 'Unexpected broker'}
            $args1=@{FilePath=$bin;WorkingDirectory=$root;WindowStyle='Hidden';PassThru=$true;RedirectStandardError="$root\ui.log"}
            if(!$HomeView){$args1.ArgumentList="codex://threads/$ThreadId"}
            $ui=Start-Process @args1
            do{
                Start-Sleep -Milliseconds 75
                $hw=[WindowSmoke]::Find($ui.Id)
                if($ui.HasExited -or $clock.Elapsed.TotalSeconds -gt 40){throw 'No GUI'}
            }until($hw -ne 0)
            if($ShowBehind){
                if(![WindowSmoke]::ShowBehind($hw)){throw 'Could not show test window behind other windows'}
            }else{
                [void][WindowSmoke]::ShowWindowAsync($hw,4)
            }
            do{
                Start-Sleep -Milliseconds 80
                $log=Get-Content -LiteralPath "$root\methods.log" -Raw
                if($log -match 'turn/start|thread/resume' -or $clock.Elapsed.TotalSeconds -gt 50){throw 'Not a cold view'}
            }until(($HomeView -and $log -match 'collaborationMode/list') -or
                (!$HomeView -and $log -match 'thread/turns/list' -and $log -match 'thread/goal/get'))
            if ($RequireHistoryFrame) {
                while(!(Test-Path -LiteralPath "$d\qa-history-frame-2-success-1")){
                    if($ui.HasExited -or $clock.Elapsed.TotalSeconds -gt 60){throw 'History frame missing'}
                    Start-Sleep -Milliseconds 30
                }
            }
            $ready=$clock.ElapsedMilliseconds
            $clock.Restart()
            Write-Host "$name cycle $i ready marker $ready ms (frame required $RequireHistoryFrame)"
            $samples=[Collections.Generic.List[object]]::new()
            Start-Sleep -Seconds 15
            do {
                $m=Get-Snapshot
                $samples.Add($m)
                Write-Host "$name private $($m.Dedicated) GUI $($m.Gui) CLI $($m.Cli) image/map/large/small $($m.GuiImages) $($m.GuiMapped) $($m.GuiLarge) $($m.GuiSmall)"
                $pause=[math]::Min(5,$Seconds+15-$clock.Elapsed.TotalSeconds)
                if($pause -gt 0){Start-Sleep -Milliseconds ([int]($pause*1000))}
            }while($clock.Elapsed.TotalSeconds -lt $Seconds+15)
            if((Get-Content -Raw -LiteralPath "$root\methods.log") -match 'turn/start|thread/resume|lite/draftActivity'){
                $samples |Export-Csv -LiteralPath "$dest\excluded-$i-$pos.csv" -NoTypeInformation
                throw 'Executor started. This launch was isolated from the idle dataset.'
            }
            $samples |Export-Csv -LiteralPath "$dest\data.csv" -Append -NoTypeInformation
        }finally{
            if (Test-Path -LiteralPath "$root\ui.log") {
                Get-Content -LiteralPath "$root\ui.log" | Where-Object { $_ -like 'PROFILE *' } |
                    Set-Content -LiteralPath "$dest\profile-$i-$pos.txt" -Encoding utf8NoBOM
            }
            if($service -and !$service.HasExited){
                $s=Get-TestStatus
                if ($s.pid -ne $service.Id -or $s.busy -or $s.clients -gt 1){throw 'Session in use'}
                if ($ui -and !$ui.HasExited -and $hw -ne 0 -and [WindowSmoke]::Find($ui.Id) -eq $hw) {
                    [void][WindowSmoke]::PostMessage($hw,0x10,0,0)
                    if (!$ui.WaitForExit(10000)){throw 'UI still open'}
                }
                Start-Sleep -Milliseconds 700
                $s=Get-TestStatus
                if($s.pid -ne $service.Id -or $s.busy -or $s.clients){throw 'Session changed'}
                & $agent quit|Out-Null
                if(!$service.WaitForExit(10000)){throw 'Broker still running'}
            }
        }
    }
}
