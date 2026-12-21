# Run in a fresh pwsh. Only use a dedicated, inactive, finished benchmark thread.
# No GUI, model requests, persistent setting changes, message contents or process arguments in the report.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build,
      [Parameter(Mandatory)][guid]$ThreadId,
      [Parameter(Mandatory)][string]$Catalog,
      [ValidateRange(1,3)][int]$Cycles=1,
      [switch]$DraftOnly,
      [switch]$CheckLaunchers,
      [switch]$TraceCli,
      [switch]$DiagnosticNoPlugins,
      [switch]$CheckDormantPlugins,
      [switch]$ConcurrentIdle,
      [switch]$WithoutCompatibilityTools,
      [ValidateRange(8,180)][int]$IdleSeconds=20,
      [ValidateRange(10,600)][int]$ObserveSeconds=90)
$ErrorActionPreference='Stop'
if($ConcurrentIdle -and ($Cycles -ne 1 -or $DraftOnly -or $IdleSeconds -gt 20)){throw 'Use one short idle cycle for concurrency'}
$agent=(Get-Item -LiteralPath "$Build/codex-session.exe").FullName
if(Get-Process -Name codex-session,codex-gpui,codex-lite-gui -ErrorAction SilentlyContinue){throw 'Lite already open'}
$tools=Get-Content -LiteralPath $Catalog -Raw|ConvertFrom-Json -AsHashtable -Depth 40
if(($tools.name -join ',') -ne 'read_thread_terminal,in_app_browser,windows_app'){throw 'Unexpected catalog'}
$env:CODEX_HOME=Join-Path $HOME '.codex'
$env:CODEX_BIN=(Get-Command codex.exe).Source
$env:CODEX_LITE_TRACE_METHODS='1'
$env:CODEX_LITE_STANDALONE='1'
$env:CODEX_LITE_IDLE_SECONDS="$IdleSeconds"
$id=$ThreadId.ToString()
$root=New-Item -Type Directory -Path (Join-Path $env:TEMP ('ltd-'+[guid]::NewGuid().ToString('N').Substring(0,8)))
$dest=New-Item -Type Directory -Path (Join-Path "$PSScriptRoot/../../target/measurements" $root.Name)
$env:APPDATA="$root/app"
[void](New-Item -Type Directory -Path $env:APPDATA)
if($CheckDormantPlugins){
    $folder=New-Item -Type Directory -Path "$env:APPDATA/codex-gpui"
    @{'lite-plugin-modes'=@{'firebase@openai-curated-remote'='demand';'build-ios-apps@openai-curated-remote'='off'}} |
        ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$folder/host-settings.json" -Encoding utf8NoBOM
}
if($DiagnosticNoPlugins){
    if(!$CheckDormantPlugins -or !$DraftOnly){throw 'This control requires the isolated draft-only profile'}
    $ids=python -B -X utf8 -c "import tomllib,pathlib,os; print(*tomllib.loads((pathlib.Path(os.environ['CODEX_HOME'])/'config.toml').read_text('utf-8-sig'))['plugins'],sep=chr(10))"
    if($LASTEXITCODE -or !$ids){throw 'No plugin profile'}
    # Include the two launcher overrides even if they come from a separate config layer.
    $modes=@{'firebase@openai-curated-remote'='off';'build-ios-apps@openai-curated-remote'='off'}
    foreach($plugin in $ids){$modes[$plugin]='off'}
    @{'lite-plugin-modes'=$modes}|ConvertTo-Json -Depth 4|Set-Content -LiteralPath "$folder/host-settings.json" -Encoding utf8NoBOM
}
if($TraceCli){
    Add-Type -TypeDefinition @"
using System;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;
using System.Runtime.InteropServices;
using System.IO;
using System.Globalization;
public static class SampleCli {
    [DllImport("kernel32", SetLastError=true)] static extern bool K32GetProcessMemoryInfo(
        IntPtr handle,[In,Out] ulong[] counters, int size);
    public static Task Start(int pid, string dest) {
        return Task.Run(() => {
            using (var p=Process.GetProcessById(pid))
            using (var w=new StreamWriter(dest)) {
                w.WriteLine("ElapsedMs,PrivateKiB,CommitKiB,CpuMs");
                var clock=Stopwatch.StartNew();
                var data=new ulong[12];
                data[0]=96;
                while(clock.ElapsedMilliseconds<9500 && !p.HasExited) {
                    if(!K32GetProcessMemoryInfo(p.Handle,data,96) || data[10]==0)
                        throw new InvalidOperationException("Process measurement failed");
                    w.WriteLine(String.Format(CultureInfo.InvariantCulture,"{0},{1},{2},{3:F1}",clock.ElapsedMilliseconds,data[10]/1024,data[9]/1024,p.TotalProcessorTime.TotalMilliseconds));
                    Thread.Sleep(40);
                }
            }
        });
    }
}
"@
}
$seq=0
$worker=$null
$workerStarted=$false
$pluginStarts=@()
$socket=$null
function Get-OwnerState {& $agent status 2>$null|ConvertFrom-Json -AsHashtable}
function Send-Frame([string]$method,$values) {
    $writer.WriteLine((@{method=$method;params=$values}|ConvertTo-Json -Compress -Depth 50))
}
function Invoke-MeasureRpc([string]$method,$values) {
    $script:seq++
    $writer.WriteLine((@{id=$script:seq;method=$method;params=$values}|ConvertTo-Json -Compress -Depth 50))
    do{
        $line=$reader.ReadLine()
        if(!$line){throw 'Connection closed'}
        $packet=$line|ConvertFrom-Json -AsHashtable -Depth 100
        if($packet.method -and $null -ne $packet.id){throw 'Unexpected request'}
        if($packet.method -eq 'turn/started'){
            if(!$worker -or $workerStarted -or $packet.params.threadId -ne $worker){throw 'Unexpected work'}
            $script:workerStarted=$true
        }
        if($CheckDormantPlugins -and $packet.method -like '*startupStatus*' -and
            $packet.params.status -eq 'starting' -and $packet.params.name -in 'firebase','xcodebuildmcp'){
            $script:pluginStarts+=$packet.params.name
        }
        if($packet.method -eq 'lite/threadReleased' -and $packet.params.threadId -eq $id){$script:released=$true}
    }until(!$packet.method -and $packet.id -eq $script:seq)
    if($packet.error){throw "$method error $($packet.error.code)"}
    return $packet.result
}
function Save-Tree([string]$stage){
    if($owned.HasExited){throw 'Broker closed'}
    $all=Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,CreationDate,PrivatePageCount,KernelModeTime,UserModeTime
    $tree=@{($owned.Id)=$owned.StartTime}
    do {
        $changed=$false
        foreach($p in $all){
            $parent=[int]$p.ParentProcessId
            $child=[int]$p.ProcessId
            if($tree.ContainsKey($parent) -and !$tree.ContainsKey($child) -and $p.CreationDate -ge $tree[$parent]){
                $tree[$child]=$p.CreationDate
                $changed=$true
            }
        }
    }while($changed)
    $counters=@{}
    foreach($m in (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Property IDProcess,WorkingSetPrivate)){
        $counters[[int]$m.IDProcess]=[long]$m.WorkingSetPrivate
    }
    # Classify only our Node processes. Neither arguments nor paths are recorded.
    $labels=@{}
    $ownNodes=@($all|Where-Object {$tree.ContainsKey([int]$_.ProcessId) -and $_.Name -match '^(node|npx|npm)\.exe$'})
    if($ownNodes.Count){
        $where=($ownNodes|ForEach-Object {"ProcessId=$([int]$_.ProcessId)"}) -join ' OR '
        foreach($n in (Get-CimInstance Win32_Process -Property ProcessId,CommandLine,CreationDate -Filter $where)){
            $k=[int]$n.ProcessId
            if($tree[$k] -ne $n.CreationDate){continue}
            $labels[$k]=switch -Regex ($n.CommandLine){
                'xcodebuildmcp' {'XcodeBuildMCP';break}
                'firebase-tools' {'Firebase MCP';break}
                'node_repl' {'Node REPL JS';break}
                'npm-cli|npx-cli|\\npm\\bin' {'npm launcher';break}
                'kiro-mcp-server' {'Kiro MCP';break}
                'context7' {'Context7';break}
                'mcp' {'Other MCP';break}
                default {'Node.js'}
            }
        }
    }
    $elapsed=[math]::Round($timer.Elapsed.TotalSeconds,2)
    $byId=@{}
    foreach($p in $all){if($tree.ContainsKey([int]$p.ProcessId)){$byId[[int]$p.ProcessId]=$p.Name}}
    $entries=@(foreach($p in $all){
        $child=[int]$p.ProcessId
        if(!$tree.ContainsKey($child)){continue}
        $name=$p.Name.ToLowerInvariant()
        $family=switch -Regex ($name){
            '^codex-session\.exe$' {if($child -eq $owned.Id){'broker'}else{'lite-tools'};break}
            '^codex\.exe$' {'CLI';break}
            '^windows-background-lite\.exe$' {'Windows Background Rust';break}
            '^backgrounduse(\.dpi)?\.exe$' {'Windows Background';break}
            '^node_repl\.exe$' {'Node REPL';break}
            '^node\.exe$|^npx\.exe$|^npm\.exe$' {if($labels[$child]){$labels[$child]}else{'Node.js'};break}
            'kiro' {'Kiro';break}
            'webview' {'WebView';break}
            'conhost|openconsole' {'console';break}
            '^cmd\.exe$|^pwsh\.exe$|^powershell\.exe$' {'shell';break}
            default {$name}
        }
        [pscustomobject]@{Cycle=$cycle;Stage=$stage;AtSec=$elapsed;Parent=$byId[[int]$p.ParentProcessId];Family=$family;Missing=(!$counters.ContainsKey($child));PrivateKiB=[long]($counters[$child]/1KB);CommitKiB=[long]($p.PrivatePageCount/1KB);CpuMs=[long](($p.KernelModeTime+$p.UserModeTime)/10000)}
    })
    $entries|Export-Csv "$dest/tree.csv" -NoTypeInformation -Append
    $summary=($entries|Group-Object Family|ForEach-Object {"$($_.Name)=$($_.Count)/$([math]::Round(($_.Group|Measure-Object PrivateKiB -Sum).Sum/1024,1))"}) -join ' '
    Write-Host "$cycle $stage $elapsed s $summary"
}
Write-Host $dest.Name
$owned=Start-Process -FilePath $agent -ArgumentList '--serve' -WindowStyle Hidden -WorkingDirectory $root -PassThru -RedirectStandardError "$root/methods.log"
try {
    for($i=0;$i -lt 50;$i++){
        Start-Sleep -Milliseconds 250
        if($owned.HasExited){throw 'Broker unavailable'}
        $s=Get-OwnerState
        if($s.ready){break}
    }
    if(!$s.ready -or $s.pid -ne $owned.Id -or $s.busy -or $s.clients -or $s.mobile){throw 'Not an isolated broker'}
    $socks=@(Get-ChildItem -LiteralPath "$env:LOCALAPPDATA/CodexLite" -Filter '*.sock'|Where-Object {$_.LastWriteTime -ge $owned.StartTime.AddSeconds(-1)})
    if($socks.Count -ne 1){throw 'Could not identify the newly created local socket'}
    $socket=[Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::Unix,[Net.Sockets.SocketType]::Stream,[Net.Sockets.ProtocolType]::Unspecified)
    $socket.Connect([Net.Sockets.UnixDomainSocketEndPoint]::new($socks[0].FullName))
    $socket.ReceiveTimeout=30000
    $stream=[Net.Sockets.NetworkStream]::new($socket)
    $reader=[IO.StreamReader]::new($stream)
    $writer=[IO.StreamWriter]::new($stream,[Text.UTF8Encoding]::new($false))
    $writer.AutoFlush=$true
    $null=Invoke-MeasureRpc 'initialize' @{}
    Send-Frame 'initialized' @{}
    $meta=(Invoke-MeasureRpc 'thread/read' @{threadId=$id;includeTurns=$false}).thread
    if($meta.id -ne $id -or $meta.status.type -ne 'notLoaded' -or $meta.ephemeral -or $meta.threadSource){throw 'Not a passive test thread'}
    $turns=Invoke-MeasureRpc 'thread/turns/list' @{threadId=$id;limit=3}
    if($turns.data.Count -ne 2 -or $turns.nextCursor -or ($turns.data.status|Sort-Object) -join ',' -ne 'completed,failed'){throw 'Unexpected test fixture'}
    if($ConcurrentIdle){
        # Only an acknowledgement is needed. No model turn, workspace commands
        # or user files. This test deliberately overlaps a fixed, bounded sleep.
        $temp=(Invoke-MeasureRpc 'thread/start' @{ephemeral=$true;cwd=$root.FullName}).thread
        if(!$temp.ephemeral -or !$temp.id -or $temp.id -eq $id){throw 'Expected a separate temporary thread'}
        $worker=$temp.id
        $null=Invoke-MeasureRpc 'thread/shellCommand' @{threadId=$worker;command='Start-Sleep -Seconds 115';timeoutMs=125000}
        Start-Sleep -Seconds 3
        $null=Invoke-MeasureRpc 'thread/loaded/list' @{}
        if(!$workerStarted -or (Get-OwnerState).running -ne 1){throw 'No independent active turn'}
    }
    for($cycle=1;$cycle -le $Cycles;$cycle++){
        $released=$false
        $timer=[Diagnostics.Stopwatch]::StartNew()
        Save-Tree 'passive'
        if($TraceCli){
            $cli=@(Get-CimInstance Win32_Process -Property Name,ProcessId -Filter "ParentProcessId=$($owned.Id) AND Name='codex.exe'")
            if($cli.Count -ne 1){throw 'No unique test CLI'}
            $task=[SampleCli]::Start($cli[0].ProcessId,"$dest/cli-$cycle.csv")
        }
        $timer.Restart()
        $request=@{threadId=$id;excludeTurns=$true}
        if(!$WithoutCompatibilityTools){$request.liteToolCatalog=$tools}
        $open=Invoke-MeasureRpc 'thread/resume' $request
        $ms=$timer.ElapsedMilliseconds
        if($open.thread.id -ne $id){throw 'Unexpected thread'}
        Send-Frame 'lite/draftActivity' @{threadId=$id}
        $timer.Restart()
        Save-Tree 'resumed'
        if($CheckLaunchers){Save-Tree 'launchers'}
        Start-Sleep -Seconds 4
        Save-Tree 'draft'
        if($CheckLaunchers){Start-Sleep -Seconds 8; Save-Tree 'steady'}
        if($CheckDormantPlugins){
            # Drain queued notifications without triggering an MCP inventory refresh.
            $null=Invoke-MeasureRpc 'thread/loaded/list' @{}
            $unexpected=@(Import-Csv "$dest/tree.csv" | Where-Object {$_.Family -in 'Firebase MCP','XcodeBuildMCP'})
            if($pluginStarts.Count -or $unexpected.Count){throw 'Unexpected plugin activity during prewarm'}
            Write-Host 'No Firebase or Xcode startup events or sampled launchers'
        }
        if($TraceCli){
            $task.GetAwaiter().GetResult()|Out-Null
            [pscustomobject]@{Cycle=$cycle;ResumeMs=$ms;Control=[bool]$DiagnosticNoPlugins}|Export-Csv -NoTypeInformation -Append -LiteralPath "$dest/trace-summary.csv"
        }
        if($DraftOnly){Write-Host "Resume $ms ms. Draft-only test."; break}
        while($timer.Elapsed.TotalSeconds -lt $IdleSeconds+4){Start-Sleep -Milliseconds 300}
        # An individual thread/read may reattach to the conversation. Only
        # query the list of loaded IDs and check for the target locally.
        $stage='expired'
        do {
            Save-Tree $stage
            $loaded=Invoke-MeasureRpc 'thread/loaded/list' @{}
            if($loaded.nextCursor -or $null -eq $loaded.data){throw 'Incomplete loaded list'}
            $present=($loaded.data -contains $id)
            if($ConcurrentIdle -and ($worker -notin $loaded.data -or (Get-OwnerState).running -ne 1)){throw 'Independent operation ended before observation'}
            $at=[math]::Round($timer.Elapsed.TotalSeconds,2)
            Write-Host "Resume $ms ms. Released $released. Still loaded $present at $at"
            [pscustomobject]@{Cycle=$cycle;ResumeMs=$ms;Released=$released;Loaded=$present;AtSec=$at;IdleSeconds=$IdleSeconds}|Export-Csv "$dest/timing.csv" -NoTypeInformation -Append
            if(!$present -or $at -ge $IdleSeconds+$ObserveSeconds){break}
            Start-Sleep -Seconds 9
            $stage='waiting'
        }while($true)
        Start-Sleep -Seconds 6
        Save-Tree 'settled'
        if($ConcurrentIdle){
            $s=Get-OwnerState
            Write-Host 'Running at final sample' $s.running 'pending' $s.pending
            if($s.running -ne 1 -or $s.pending){throw 'Concurrent task was interrupted'}
        }
        if(!$released -or $present){throw 'No unload. Do not resume a second time.'}
    }
}finally{
    if($socket){$socket.Dispose()}
    Start-Sleep -Milliseconds 500
    if(!$owned.HasExited){
        if($worker){
            $deadline=[DateTime]::UtcNow.AddSeconds(136)
            while([DateTime]::UtcNow -lt $deadline -and (Get-OwnerState).running){Start-Sleep -Seconds 3}
        }
        $s=Get-OwnerState
        if($s.pid -ne $owned.Id -or $s.busy -or $s.clients -or $s.mobile){throw 'Session in use'}
        & $agent quit|Out-Null
        if(!$owned.WaitForExit(10000)){throw 'Session still open'}
    }
    if((Get-Content -LiteralPath "$root/methods.log" -Raw) -match 'turn/start'){throw 'Unexpected send'}
}
