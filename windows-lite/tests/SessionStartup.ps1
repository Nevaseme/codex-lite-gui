# Explicit, locally built codex-session executables only. No accounts or model turns.
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$Builds,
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
for($i=0;$i -le $Rounds;$i++){
    for($j=0;$j -lt $bins.Count;$j++){
        $item=$bins[($j+$i)%$bins.Count]
        $bin=$item.Group[0].FullName
        $versions=($item.Group | ForEach-Object {$_.Directory.Name}) -join '+'
        $root=New-Item -ItemType Directory -Path "$base\$i-$j"
        $env:LOCALAPPDATA="$root\local"
        $env:APPDATA="$root\app"
        $env:CODEX_HOME="$root\home"
        $dir="$env:LOCALAPPDATA\CodexLite"
        New-Item -ItemType Directory -Path $dir,$env:APPDATA,$env:CODEX_HOME |Out-Null
        $socket=$null
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $child=Start-Process -FilePath $bin -WindowStyle Hidden -PassThru -WorkingDirectory $root.FullName -ArgumentList '--serve' -RedirectStandardError "$root\errors.log"
        try {
            do {
                if($child.HasExited -or $clock.ElapsedMilliseconds -gt 12000){throw "Unable to start $versions"}
                $paths=[IO.Directory]::GetFiles($dir,'*.sock')
                if(!$paths.Count){[Threading.Thread]::Sleep(4)}
            } until ($paths.Count)
            if ($paths.Count -ne 1){throw 'Socket collision'}
            $socket=[Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::Unix,[Net.Sockets.SocketType]::Stream,[Net.Sockets.ProtocolType]::Unspecified)
            $socket.ReceiveTimeout=15000
            $socket.Connect([Net.Sockets.UnixDomainSocketEndPoint]::new($paths[0]))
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
