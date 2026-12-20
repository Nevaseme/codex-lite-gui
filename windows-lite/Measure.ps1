# Sample without trimming working sets. Run in a separate PowerShell console outside the app.
[CmdletBinding()]
param([string]$Label='idle',[int]$Seconds=300,[int]$Rounds=3,[int]$Interval=10,
      [string]$LiteBinDirectory='',
      [string]$OutputDirectory=(Join-Path $PSScriptRoot 'reports'))
$ErrorActionPreference='Stop'
if($Label -notmatch '^[a-zA-Z0-9_-]+$' -or $Seconds -lt 1 -or $Rounds -lt 1 -or $Interval -lt 1){throw 'Invalid sample parameters'}
if($LiteBinDirectory){$LiteBinDirectory=(Get-Item -LiteralPath $LiteBinDirectory -ErrorAction Stop).FullName}
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$file=Join-Path $OutputDirectory "$Label-$(Get-Date -Format yyyyMMdd-HHmmss).csv"
function Read-ProcessUsage {
    $all=Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,CreationDate,KernelModeTime,UserModeTime,PrivatePageCount,ExecutablePath
    $perf=Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Property IDProcess,WorkingSetPrivate
    $used=@{}
    foreach($p in $perf){$used[[int]$p.IDProcess]=[long]$p.WorkingSetPrivate}
    $roots=@{}
    $stats=@{}
    foreach($p in $all){
        $id=[int]$p.ProcessId
        $stats[$id]=$p
        if($p.Name -eq 'ChatGPT.exe' -and $p.ExecutablePath -like '*\OpenAI.Codex_*\app\ChatGPT.exe'){$roots[$id]='Official'}
        if($p.Name -in @('codex-gpui.exe','codex-lite-gui.exe','codex-session.exe')){
            if(!$LiteBinDirectory -or ($p.ExecutablePath -and [IO.Path]::GetDirectoryName($p.ExecutablePath) -eq $LiteBinDirectory)){$roots[$id]='Lite'}
        }
    }
    # Exclude the build and this monitor. Count Node and other MCP descendants once.
    $exclude=@{[int]$PID=$true}
    $building=$false
    foreach($p in $all){
        if($p.Name -in @('rustc.exe','link.exe','cl.exe','cmake.exe')){$building=$true;break}
    }
    foreach($p in $all){if($p.Name -in @('cargo.exe','rustc.exe','rustup.exe','link.exe','cl.exe','cmake.exe')){$exclude[[int]$p.ProcessId]=$true}}
    do {
        $changed=$false
        foreach($p in $all){
            $id=[int]$p.ProcessId
            $parent=[int]$p.ParentProcessId
            if(!$stats.ContainsKey($parent) -or $p.CreationDate -lt $stats[$parent].CreationDate){continue}
            if($exclude.ContainsKey($parent) -and !$exclude.ContainsKey($id) -and $p.Name -notin @('codex-gpui.exe','codex-lite-gui.exe','codex-session.exe')){
                $exclude[$id]=$true;$changed=$true
            }
            if(!$roots.ContainsKey($id) -and $roots.ContainsKey($parent)){$roots[$id]=$roots[$parent];$changed=$true}
        }
    } while ($changed)
    $os=Get-CimInstance Win32_OperatingSystem -Property FreePhysicalMemory
    $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue
    foreach($name in 'Official','Lite'){
        $ids=@($roots.Keys | Where-Object {$roots[$_] -eq $name -and !$exclude.ContainsKey($_)})
        $private=0L;$commit=0L;$cpu=0L;$gfx=0L;$ui=0L
        foreach($id in $ids){
            $private+=$used[$id]
            if($stats[$id].Name -in @('ChatGPT.exe','codex-gpui.exe','codex-lite-gui.exe')){$ui+=$used[$id]}
            $commit+=[long]$stats[$id].PrivatePageCount
            $cpu+=[long]$stats[$id].KernelModeTime+[long]$stats[$id].UserModeTime
        }
        foreach($g in $gpu){if($g.Name -match '^pid_(\d+)_' -and [int]$Matches[1] -in $ids){$gfx+=[long]$g.SharedUsage}}
        [pscustomobject]@{Time=Get-Date -Format o;Label=$Label;Round=$round;App=$name;Count=$ids.Count;
            PrivateMiB=[math]::Round($private/1MB,1);GuiMiB=[math]::Round($ui/1MB,1);
            CommitMiB=[math]::Round($commit/1MB,1);SharedGpuMiB=if($gpu){[math]::Round($gfx/1MB,1)}else{$null};
            CPUSeconds=[math]::Round($cpu/1e7,1);AvailableMiB=[math]::Round($os.FreePhysicalMemory/1024,1);
            BuildRunning=$building;MissingPrivateSamples=@($ids | Where-Object {!$used.ContainsKey($_)}).Count}
    }
}
for($round=1;$round -le $Rounds;$round++){
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do{
        $sample=Read-ProcessUsage
        $sample | Export-Csv -Path $file -Append -NoTypeInformation
        $delay=[math]::Min($Interval,$Seconds-$timer.Elapsed.TotalSeconds)
        if($delay -gt 0){Start-Sleep -Milliseconds ([int]($delay*1000))}
    }while($timer.Elapsed.TotalSeconds -lt $Seconds)
}
Write-Host "CSV: $file"
Import-Csv $file | Group-Object Round,App | ForEach-Object {
    $values=@($_.Group | ForEach-Object {[double]$_.PrivateMiB} | Sort-Object)
    $n=$values.Count
    [pscustomobject]@{Run=$_.Name;Samples=$n;Min=$values[0];Median=($values[[math]::Floor(($n-1)/2)]+$values[[math]::Floor($n/2)])/2;Peak=$values[-1];
        WithBuild=@($_.Group | Where-Object BuildRunning -eq 'True').Count;
        Incomplete=@($_.Group | Where-Object {[int]$_.MissingPrivateSamples -gt 0}).Count}
}
