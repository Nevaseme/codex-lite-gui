# Offline from the model by default. -LiveModel alone requests ONE real,
# read-only Sol turn and consumes quota. No prompts are sent without that flag.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build,[switch]$CheckAi,[switch]$CheckRelease,[switch]$CheckSkills,[switch]$LiveModel)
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
    'superpowers@openai-curated-remote'='demand'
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
    $socket.ReceiveTimeout=165000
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
    if($LiveModel){
        $model='gpt-6.2-sol'
        $effort='low'
        $test=New-Item -Type Directory -Path "$root/empty"
        $config=@{model_reasoning_effort=$effort}
        foreach($server in $cfg.mcp_servers.Keys){
            if($server -match '^[a-zA-Z0-9_-]+$' -and $server -ne 'firebase'){
                $config["mcp_servers.$server.enabled"]=$false
            }
        }
        $installed=Invoke-PluginProbe 'plugin/installed' @{cwds=@($test.FullName)}
        foreach($plug in $installed.marketplaces.plugins){
            if($plug.enabled -and $plug.id -match '^[a-zA-Z0-9_-]+@[a-zA-Z0-9_-]+$' -and $plug.id -ne 'firebase@openai-curated-remote'){$config["plugins.$($plug.id).enabled"]=$false}
        }
        $start=Invoke-PluginProbe 'thread/start' @{cwd=$test.FullName;ephemeral=$true;model=$model;config=$config;approvalPolicy='on-request';sandbox='read-only'}
        $id=$start.thread.id
        if(!$id -or $start.sandbox.type -ne 'readOnly' -or $start.model -ne $model -or $start.reasoningEffort -ne $effort){throw 'Unexpected model or sandbox'}
        $bridge=Invoke-PluginProbe 'mcpServerStatus/list' @{threadId=$id;serverName='lite_plugins';detail='toolsAndAuthOnly';limit=120}
        if($bridge.data[0].tools.Count -ne 2 -or $starts.Count){throw 'Unexpected initial state'}
        $prompt='この環境のFirebaseプラグインで、内蔵ドキュメント一覧を取得する機能の正確なツール名を、プラグインの現在のツール一覧を取得して確認してください。推測せず、ツール名だけを答えてください。プラグインの機能一覧の取得のみ許可します。個々のFirebaseツール実行、シェル、ファイル、ブラウザ、ネット検索、プロジェクトへのアクセスは禁止です。'
        $seq++
        $writer.WriteLine((@{id=$seq;method='turn/start';params=@{threadId=$id;model=$model;effort=$effort;input=@(@{type='text';text=$prompt})}}|ConvertTo-Json -Depth 12 -Compress))
        $startTime=[Diagnostics.Stopwatch]::StartNew()
        $found=$false
        $matched=$false
        $ran=$false
        $ready=$false
        $denied=0
        $turn=$null
        do{
            $line=$reader.ReadLine()
            if(!$line){throw 'Disconnected'}
            $msg=$line|ConvertFrom-Json -AsHashtable -Depth 100
            if(!$msg.method -and $msg.id -eq $seq){
                if($msg.error){throw "Model request failed $($msg.error.code)"}
                $turn=$msg.result.turn.id
            }
            if($msg.method -and $null -ne $msg.id){
                $denied++
                $writer.WriteLine((@{id=$msg.id;error=@{code=-32603;message='Test client does not grant permissions'}}|ConvertTo-Json -Compress -Depth 6))
            }
            if($msg.method -like '*startupStatus*' -and $msg.params.name -eq 'firebase' -and $msg.params.status -eq 'ready'){$ready=$true}
            if($msg.method -eq 'item/completed' -and $msg.params.threadId -eq $id){
                $item=$msg.params.item
                if($item.type -eq 'mcpToolCall' -and $item.server -eq 'lite_plugins'){
                    if($item.tool -eq 'load_plugin'){$found=$true}
                    if($item.tool -eq 'call_plugin'){$ran=$true}
                }
                if($item.type -eq 'agentMessage' -and $item.text -match 'firebase_read_resources'){$matched=$true}
                Write-Host 'Step' $item.type $item.status
            }
            if($msg.method -eq 'turn/completed' -and $msg.params.threadId -eq $id){
                $statusTurn=$msg.params.turn.status
                break
            }
            if($startTime.Elapsed.TotalSeconds -gt 150 -and $turn){
                $writer.WriteLine((@{id=905;method='turn/interrupt';params=@{threadId=$id;turnId=$turn}}|ConvertTo-Json -Depth 6 -Compress))
                $turn=$null
            }
        }while($true)
        Write-Host "Model=$model effort=$effort status=$statusTurn loaded=$found ready=$ready correct=$matched individualAction=$ran denied=$denied"
        $null=Invoke-PluginProbe 'thread/unsubscribe' @{threadId=$id}
        if(!$found -or !$matched -or !$ready -or $ran -or $statusTurn -ne 'completed'){throw 'AI auto-start not verified'}
        return
    }
    $first=Get-SkillCounts
    if($CheckAi){
        $starts=@()
        $id=(Invoke-PluginProbe 'thread/start' @{ephemeral=$true;cwd=$root.FullName}).thread.id
        if(!$id){throw 'Missing AI test scope'}
        $bridge=Invoke-PluginProbe 'mcpServerStatus/list' @{threadId=$id;serverName='lite_plugins';detail='toolsAndAuthOnly';limit=120}
        $catalog=@($bridge.data |Where-Object name -eq 'lite_plugins')
        if($catalog.Count -ne 1 -or $catalog[0].tools.Count -ne 2 -or $starts.Count){throw 'Startup was not lazy or missing plugin tools'}
        $available=$catalog[0].tools.load_plugin.inputSchema.properties.plugin.enum
        if('firebase@openai-curated-remote' -notin $available -or 'build-ios-apps@openai-curated-remote' -in $available){throw 'Incorrect AI choices'}
        Write-Host 'Two model tools available, no Firebase or Xcode startup'
        function Invoke-LitePluginTool($name,$arguments){
            Invoke-PluginProbe 'mcpServer/tool/call' @{threadId=$id;server='lite_plugins';tool=$name;arguments=$arguments}
        }
        $denied=Invoke-LitePluginTool 'load_plugin' @{plugin='build-ios-apps@openai-curated-remote'}
        if(!$denied.isError -or $starts.Count){throw 'Disabled plugin was not blocked'}
        Write-Host 'Disabled plugin blocked'
        if($CheckSkills){
            $skills=Invoke-LitePluginTool 'load_plugin' @{plugin='superpowers@openai-curated-remote'}
            if($skills.isError){
                $class=@('not installed','unavailable','restricted','initialization','inventory','no usable','timeout','connection','failed' | Where-Object {$skills.content[0].text -like "*$_*"})
                throw "Skill plugin unavailable ($class)"
            }
            $n=($skills.content[0].text |ConvertFrom-Json -Depth 100 -AsHashtable).skills.Count
            if(!$n -or $starts.Count){throw 'Incomplete skill discovery'}
            Write-Host "Skills on demand $n"
        }
        $preIds=@((Invoke-PluginProbe 'thread/loaded/list' @{}).data)
        $before=$preIds.Count
        $argsLoad=@{plugin='firebase@openai-curated-remote'}
        $loaded=Invoke-LitePluginTool 'load_plugin' $argsLoad
        if($loaded.isError){
            $class=@('not installed','unavailable','missing','restricted','initialization','inventory','no usable','timeout','timed out','connection','failed','socket','session','profile' | Where-Object {$loaded.content[0].text -like "*$_*"})
            throw "Load failed ($class)"
        }
        $tools=($loaded.content[0].text|ConvertFrom-Json -AsHashtable -Depth 100).tools
        if(!$tools.Count -or @($tools |Where-Object server -ne 'firebase').Count){throw 'Incorrect loaded tool set'}
        Write-Host "Firebase tools loaded $($tools.Count)"
        $again=Invoke-LitePluginTool 'load_plugin' @{plugin=$argsLoad.plugin;filter=$tools[0].tool}
        if($again.isError -or ($again.content[0].text|ConvertFrom-Json -AsHashtable -Depth 100).tools.Count -lt 1){throw 'Discovery failed'}
        $docs=@($tools|Where-Object tool -eq 'firebase_read_resources')
        if($docs.Count -ne 1){throw 'Missing read-only Firebase documentation tool'}
        $read=Invoke-LitePluginTool 'call_plugin' @{plugin=$argsLoad.plugin;server='firebase';tool='firebase_read_resources';arguments=@{}}
        if($read.isError -or $read.content[0].text -notmatch 'firebase://'){throw 'Could not list built-in Firebase documentation'}
        Write-Host 'Read-only Firebase documentation tool returned resources'
        if($CheckRelease){
            $activeIds=@((Invoke-PluginProbe 'thread/loaded/list' @{}).data)
            $seen=$activeIds.Count
            if($seen -ne 2 -or $id -notin $activeIds){throw 'Unexpected extra plugin scope after switching'}
            $watch=[Diagnostics.Stopwatch]::StartNew()
            do {
                Start-Sleep -Seconds 5
                $now=@((Invoke-PluginProbe 'thread/loaded/list' @{}).data)
                $after=$now.Count
                $old=@($now|Where-Object {$_ -ne $id -and $_ -in $preIds}).Count
                $new=@($now|Where-Object {$_ -ne $id -and $_ -notin $preIds}).Count
                Write-Host "Idle $([int]$watch.Elapsed.TotalSeconds) s, total $after, earlier scope $old, new scope $new"
            }while($after -gt 1 -and $watch.Elapsed.TotalSeconds -lt 75)
            if($watch.Elapsed.TotalSeconds -lt 55 -or $id -notin $now -or $after -ne 1 -or $seen -le $after){throw 'Temporary plugin session not released'}
            $reopened=Invoke-LitePluginTool 'load_plugin' $argsLoad
            if($reopened.isError){throw 'Could not reopen after idle'}
            Write-Host 'Activation after idle verified'
        }
        $denied=Invoke-LitePluginTool 'call_plugin' @{plugin=$argsLoad.plugin;server='not_requested';tool='not_requested';arguments=@{}}
        if(!$denied.isError){throw 'Tool outside this scope accepted'}
        Write-Host 'Repeated discovery passed and outside tool blocked'
        if($CheckRelease){
            Start-Sleep -Seconds 2
            $remaining=@((Invoke-PluginProbe 'thread/loaded/list' @{}).data)
            if($remaining.Count -ne 1 -or $id -notin $remaining){throw 'Stale plugin scope after failed action'}
            Write-Host 'Failed request left only the original session loaded'
        }
        $null=Invoke-PluginProbe 'thread/unsubscribe' @{threadId=$id}
        return
    }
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
