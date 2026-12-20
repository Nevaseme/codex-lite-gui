# Exercise the installed user plugins on temporary threads without sending any
# prompts, invoking cloud tools, printing tool definitions, or changing settings.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build)
$ErrorActionPreference='Stop'
$agent=(Get-Item -LiteralPath "$Build/codex-session.exe").FullName
if(Get-Process -Name codex-session,codex-gpui,codex-lite-gui -ErrorAction SilentlyContinue){throw 'Lite already open'}
$env:CODEX_HOME=Join-Path $HOME '.codex'
$env:CODEX_BIN=(Get-Command codex.exe).Source
$initial=(Get-FileHash -LiteralPath "$env:CODEX_HOME/config.toml").Hash
$root=New-Item -Type Directory -Path (Join-Path $env:TEMP ('ltp-'+[guid]::NewGuid().ToString('N').Substring(0,8)))
$env:APPDATA=(New-Item -Type Directory -Path "$root/app").FullName
$folder=New-Item -Type Directory -Path "$env:APPDATA/codex-gpui"
@{'lite-plugin-modes'=@{
    'firebase@openai-curated-remote'='demand'
    'build-ios-apps@openai-curated-remote'='off'
    'plan@openai-bundled'='always'
    'figma@openai-curated-remote'='demand'
}} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$folder/host-settings.json" -Encoding utf8NoBOM
$seq=0
$socket=$null
function Invoke-PluginProbe([string]$method,$params) {
    $script:seq++
    $writer.WriteLine((@{id=$seq;method=$method;params=$params}|ConvertTo-Json -Depth 15 -Compress))
    do {
        $line=$reader.ReadLine()
        if(!$line){throw 'Connection closed'}
        $packet=ConvertFrom-Json -AsHashtable -InputObject $line -Depth 100
        if($packet.method -and $null -ne $packet.id){throw 'Unexpected request'}
        if($packet.method -eq 'turn/started'){throw 'Unexpected model call'}
        if($packet.method -like '*startupStatus*' -and $packet.params.name -in 'firebase','xcodebuildmcp'){
            if($packet.params.status -eq 'starting'){$script:starts+=$packet.params.name}
            Write-Host $packet.params.name $packet.params.status $packet.params.durationMs
            if($packet.params.error) {
                $reason=@('timed out','initialize','response','closed','tool list','connect','transport','not found','npm'|Where-Object {$packet.params.error -like "*$_*"})
                Write-Host "Failure category $reason"
            }
        }
    } until (!$packet.method -and $packet.id -eq $seq)
    if($packet.error){throw "$method failed $($packet.error.code)"}
    return $packet.result
}
function Get-SkillCounts {
    $skills=Invoke-PluginProbe 'skills/list' @{cwds=@($root.FullName);forceReload=$true}
    $names=@($skills.data.skills|Where-Object {$_.enabled -ne $false})
    $fb=@($names|Where-Object {$_.pluginId -eq 'firebase@openai-curated-remote' -or $_.name -like 'firebase:*' -or $_.name -like 'firebase-*'}).Count
    $ios=@($names|Where-Object {$_.pluginId -eq 'build-ios-apps@openai-curated-remote' -or $_.name -like 'build-ios-apps:*' -or $_.name -like 'ios-*'}).Count
    Write-Host "Skills $($names.Count) Firebase $fb iOS $ios"
    if($ios){throw 'Unexpected iOS skills'}
    return $fb
}
$starts=@()
$owned=Start-Process -FilePath $agent -ArgumentList '--serve' -WindowStyle Hidden -WorkingDirectory $root -PassThru -RedirectStandardError "$root/session.log"
try {
    for($i=0;$i -lt 60;$i++){
        Start-Sleep -Milliseconds 250
        if($owned.HasExited){throw 'Broker unavailable'}
        $status=& $agent status|ConvertFrom-Json
        if($status.ready){break}
    }
    if(!$status.ready -or $status.pid -ne $owned.Id -or $status.busy -or $status.clients -or $status.mobile){throw 'Unexpected session'}
    $paths=@(Get-ChildItem -LiteralPath "$env:LOCALAPPDATA/CodexLite" -Filter '*.sock'|Where-Object {$_.LastWriteTime -ge $owned.StartTime.AddSeconds(-1)})
    if($paths.Count -ne 1){throw 'Ambiguous socket'}
    $socket=[Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::Unix,[Net.Sockets.SocketType]::Stream,[Net.Sockets.ProtocolType]::Unspecified)
    $socket.Connect([Net.Sockets.UnixDomainSocketEndPoint]::new($paths[0].FullName))
    $socket.ReceiveTimeout=90000
    $stream=[Net.Sockets.NetworkStream]::new($socket)
    $reader=[IO.StreamReader]::new($stream)
    $writer=[IO.StreamWriter]::new($stream,[Text.UTF8Encoding]::new($false))
    $writer.AutoFlush=$true
    $null=Invoke-PluginProbe 'initialize' @{}
    $writer.WriteLine('{"method":"initialized"}')
    $cfg=(Invoke-PluginProbe 'config/read' @{}).config
    if($cfg.plugins['build-ios-apps@openai-curated-remote'].enabled -ne $false -or $cfg.mcp_servers.firebase.enabled -ne $false){throw 'Missing individual overrides'}
    if($cfg.plugins['plan@openai-bundled'].enabled -ne $true -or $cfg.plugins['figma@openai-curated-remote'].enabled -ne $false){
        throw 'Incorrect generic plugin overrides'
    }
    Write-Host 'Independent plugin overrides verified'
    $first=Get-SkillCounts
    foreach($on in $false,$true,$false) {
        $starts=@()
        $request=@{ephemeral=$true;cwd=$root.FullName}
        if($on){$request.litePlugins=@('firebase@openai-curated-remote')}
        $id=(Invoke-PluginProbe 'thread/start' $request).thread.id
        if(!$id){throw 'Missing temporary thread'}
        $status=Invoke-PluginProbe 'mcpServerStatus/list' @{threadId=$id;serverName='firebase';detail='toolsAndAuthOnly';limit=120}
        if($status.nextCursor){throw 'Incomplete server list'}
        $count=0
        foreach($server in $status.data) {
            if($server.name -eq 'firebase'){$count=$server.tools.Count}
            if($server.name -eq 'xcodebuildmcp'){throw 'Unexpected Xcode'}
        }
        Write-Host "Firebase requested $on tools $count"
        if(('xcodebuildmcp' -in $starts) -or (!$on -and $starts.Count) -or (($count -gt 0) -ne $on)){throw 'Incorrect plugin scope'}
        $null=Invoke-PluginProbe 'thread/unsubscribe' @{threadId=$id}
    }
    if((Get-SkillCounts) -lt 1){throw 'Firebase skills missing'}
    if(!$first){Write-Warning 'Skills temporarily missing on cold start'}
} finally {
    if($socket){$socket.Dispose()}
    Start-Sleep -Milliseconds 500
    if(!$owned.HasExited){
        $status=& $agent status|ConvertFrom-Json
        if($status.pid -ne $owned.Id -or $status.busy -or $status.clients -or $status.mobile){throw 'Session in use'}
        & $agent quit|Out-Null
        if(!$owned.WaitForExit(10000)){throw 'Session still open'}
    }
    if($initial -ne (Get-FileHash -LiteralPath "$env:CODEX_HOME/config.toml").Hash){throw 'Configuration changed'}
    Write-Host 'Shared config unchanged'
}
