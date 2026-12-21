# Explicit, locally built codex-session executables only. No accounts or model turns.
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$Builds,
 [switch]$WithKiro,
 [ValidateRange(1,20)][int]$Rounds=5
)
$ErrorActionPreference='Stop'
$buildPath=(Get-Item -LiteralPath $Builds).FullName
$exe=@(Get-ChildItem -Path "$buildPath\*\codex-session.exe" -File | Sort-Object FullName)
if (!$exe.Count){throw 'No builds'}
$bins=$exe | Group-Object {(Get-FileHash -LiteralPath $_.FullName).Hash}
$bins=@($bins)
$base=New-Item -Type Directory -Path (Join-Path $env:TEMP ('lts-'+[guid]::NewGuid().ToString('N').Substring(0,8)))
$env:CODEX_BIN=(Get-Command codex.exe).Source
$csv=Join-Path $buildPath ('startup-'+(Get-Date -Format 'yyyyMMdd-HHmmss')+'.csv')
Write-Host "$csv ($($bins.Count) unique binaries)"
function Read-LiteResult($reader,[int]$number) {
    do {
        $line=$reader.ReadLine()
        if ($null -eq $line){throw 'Premature EOF'}
        $answer=ConvertFrom-Json -InputObject $line -AsHashtable
    } while ($answer.id -ne $number -or $answer.method)
    if ($answer.error){throw 'RPC error'}
    return $answer.result
}
if($WithKiro) {
    Add-Type -TypeDefinition @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
public static class StageMemory {
    [DllImport("kernel32", SetLastError=true)] static extern bool K32GetProcessMemoryInfo(
        IntPtr handle, [In,Out] ulong[] counters, int size);
    public static ulong PrivateBytes(int pid){
        using(var p = Process.GetProcessById(pid)){
            var counters = new ulong[12];
            counters[0]=96;
            if(!K32GetProcessMemoryInfo(p.Handle,counters,96) || counters[10]==0)
                throw new InvalidOperationException("No private working set data");
            return counters[10];
        }
    }
}
"@
}
function Get-StageSnapshot($proc){
    # Let transient launcher processes exit. Never count a vanished process as zero.
    $previous=''
    for($attempt=0;$attempt -lt 8;$attempt++){
        try {
            $sample=Read-StageSnapshot $proc
            if ($sample.Pids -eq $previous){return $sample}
            $previous=$sample.Pids
        }catch [System.Management.Automation.MethodInvocationException]{
            if($proc.HasExited){throw}
            $previous=''
        }
        Start-Sleep -Milliseconds 400
    }
    throw 'No stable child process tree'
}
function Read-StageSnapshot($proc){
    $items=Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,CreationDate,KernelModeTime,UserModeTime,PrivatePageCount
    $tree=@{($proc.Id)=$proc.StartTime}
    do {
        $count=$tree.Count
        foreach($p in $items) {
            $parent=[int]$p.ParentProcessId
            if($tree.ContainsKey($parent) -and $p.CreationDate -ge $tree[$parent]){
                $tree[[int]$p.ProcessId]=$p.CreationDate
            }
        }
    }while($count -ne $tree.Count)
    $perf=@{}

    $cli=0L;$total=0L;$commit=0L;$cpu=0L
    foreach($p in $items){
        $id=[int]$p.ProcessId
        if(!$tree.ContainsKey($id)){continue}
        $perf[$id]=[long][StageMemory]::PrivateBytes($id)
        if($p.Name -eq 'codex.exe'){$cli+=$perf[$id]}
        $cpu+=$p.KernelModeTime+$p.UserModeTime
        $total+=$perf[$id];$commit+=[long]$p.PrivatePageCount
    }
    $broker=$perf[$proc.Id]
    return @{Pids=(($tree.Keys|Sort-Object) -join ",");Total=[math]::Round($total/1MB,2);Cli=[math]::Round($cli/1MB,2);Broker=[math]::Round($broker/1MB,2);Other=[math]::Round(($total-$cli-$broker)/1MB,2);Commit=[math]::Round($commit/1MB,2);CpuMs=[math]::Round($cpu/10000,1)}
}
for($i=0;$i -le $Rounds;$i++){
    for($j=0;$j -lt $bins.Count;$j++){
        $item=$bins[($j+$i)%$bins.Count]
        $bin=$item.Group[0].FullName
        $versions=($item.Group | ForEach-Object {$_.Directory.Name}) -join '+'
        $root=New-Item -ItemType Directory -Path "$base\$i-$j"
        if(!$WithKiro){$env:LOCALAPPDATA="$root\local"}
        $env:APPDATA="$root\app"
        $env:CODEX_HOME="$root\home"
        $dir="$env:LOCALAPPDATA\CodexLite"
        New-Item -ItemType Directory -Path $dir,$env:APPDATA,$env:CODEX_HOME -Force |Out-Null
        if($WithKiro){
            $npx=(Get-Command npx.exe).Source
            $pkg=Get-ChildItem -Path "$env:LOCALAPPDATA/npm-cache/_npx/*/node_modules/@sohampatwardhan/kiro-mcp-server/package.json"
            if(@($pkg).Count -ne 1 -or (Get-Content -Raw -LiteralPath $pkg.FullName|ConvertFrom-Json).version -ne '0.1.1'){throw 'Requires the cached 0.1.1 server'}
            @"
[mcp_servers.kiro]
command='$npx'
args=['-y','@sohampatwardhan/kiro-mcp-server@0.1.1']
"@ | Set-Content -LiteralPath "$env:CODEX_HOME/config.toml" -Encoding utf8NoBOM
            $env:npm_config_offline='true'
        }
        $existing=[IO.Directory]::GetFiles($dir,'*.sock')
        $socket=$null
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $child=Start-Process -FilePath $bin -WindowStyle Hidden -PassThru -WorkingDirectory $root.FullName -ArgumentList '--serve' -RedirectStandardError "$root\errors.log"
        try {
            do {
                if($child.HasExited -or $clock.ElapsedMilliseconds -gt 12000){throw "Unable to start $versions"}
                $paths=@([IO.Directory]::GetFiles($dir,'*.sock')|Where-Object {$_ -notin $existing})
                if(!$paths.Count){[Threading.Thread]::Sleep(4)}
            } until ($paths.Count)
            if ($paths.Count -ne 1){throw 'Socket collision'}
            $socket=[Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::Unix,[Net.Sockets.SocketType]::Stream,[Net.Sockets.ProtocolType]::Unspecified)
            if($WithKiro -and (& $bin status|ConvertFrom-Json).pid -ne $child.Id){throw 'Unexpected socket owner'}
            $socket.Connect([Net.Sockets.UnixDomainSocketEndPoint]::new($paths[0]))
            $socket.ReceiveTimeout=25000
            $stream=[Net.Sockets.NetworkStream]::new($socket)
            $w=[IO.StreamWriter]::new($stream,[Text.UTF8Encoding]::new($false))
            $r=[IO.StreamReader]::new($stream)
            $w.WriteLine('{"id":1,"method":"initialize","params":{}}')
            $w.Flush()
            $hello=Read-LiteResult $r 1
            $ready=$clock.Elapsed.TotalMilliseconds
            if(!$hello.userAgent){throw 'Handshake missing'}
            $w.WriteLine('{"method":"initialized"}')
            $w.WriteLine('{"id":2,"method":"thread/list","params":{"limit":10}}')
            $w.Flush()
            $first=Read-LiteResult $r 2
            $elapsed=$clock.Elapsed.TotalMilliseconds
            if ($null -eq $first.data -or $first.data.Count){throw 'Expected empty history'}
            if ($WithKiro) {
                if((& $bin status|ConvertFrom-Json).pid -ne $child.Id){throw 'Isolated socket missing'}
                Start-Sleep -Milliseconds 800
                $before=Get-StageSnapshot $child
                $clock.Restart()
                $w.WriteLine((@{id=3;method='thread/start';params=@{ephemeral=$true;cwd=$root.FullName}}|ConvertTo-Json -Compress))
                $w.Flush()
                $open=Read-LiteResult $r 3
                if(!$open.thread.ephemeral){throw 'Expected ephemeral thread'}
                $threadMs=$clock.ElapsedMilliseconds
                Start-Sleep -Seconds 9
                $during=Get-StageSnapshot $child
                $w.WriteLine('{"id":4,"method":"mcpServerStatus/list","params":{"limit":50}}')
                $w.Flush()
                $catalog=Read-LiteResult $r 4
                $kiro=@($catalog.data|Where-Object {$_.name -eq 'kiro'})
                if($kiro.Count -ne 1 -or $kiro[0].tools.Count -ne 32){throw 'Kiro tools missing'}
                [pscustomobject]@{Round=$i;Build=$versions;ListMs=[math]::Round($elapsed,1);ThreadMs=$threadMs;Base=$before.Total;BaseCli=$before.Cli;Total=$during.Total;Cli=$during.Cli;Broker=$during.Broker;Other=$during.Other;Commit=$during.Commit;CpuMs=$during.CpuMs;Tools=$kiro[0].tools.Count} | Export-Csv -NoTypeInformation -Append -LiteralPath "$csv.stages.csv"
                Write-Host "$versions $threadMs ms $($during.Total) MiB"
            }
            $socket.Dispose()
            if($i){
                [pscustomobject]@{Round=$i;Versions=$versions;HandshakeMs=[math]::Round($ready,1);ListMs=[math]::Round($elapsed,1)} |
                    Export-Csv -NoTypeInformation -Append -LiteralPath $csv
            }
        } finally {
            if ($socket){$socket.Dispose()}
            if (!$child.HasExited) {
                $status=& $bin status |ConvertFrom-Json
                if($status.pid -eq $child.Id -and !$status.busy -and !$status.clients){
                    & $bin quit |Out-Null
                    if(!$child.WaitForExit(8000)){throw 'Test session did not exit'}
                }else{throw 'Unexpected test session state'}
            }
        }
    }
    Write-Host "Round $i completed"
}
