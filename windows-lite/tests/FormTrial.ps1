# One explicit Sol/medium trial. Use a fresh pwsh process. No changes to the user's defaults.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build,
      [Parameter(Mandatory)][string]$Fixture,
      [ValidateRange(1,10)][int]$Pair=1,
      [ValidatePattern('^LiteTestOnly[0-9a-f]{12}$')][string]$TestWindow,
      [ValidatePattern('^CanvasQA[0-9a-f]{12}$')][string]$Canvas,
      [switch]$Submit)
$ErrorActionPreference='Stop'
if(Get-Process -Name codex-session,codex-gpui,codex-lite-gui -ErrorAction SilentlyContinue){throw 'Lite already open'}
$fixturePath=(Resolve-Path -LiteralPath $Fixture).Path
if($Canvas){
    if($TestWindow){throw 'Expected one test type'}
    & "$PSScriptRoot/CanvasWindow.ps1" -Fixture $fixturePath -Name $Canvas -Mode Check
    $text=(Get-Content -LiteralPath "$PSScriptRoot/CanvasPrompt.txt" -Raw).Trim().Replace('{{NAME}}',$Canvas)
    $allowed=@{}
    $trialName="canvas-$Pair"
    if(Test-Path -LiteralPath "$fixturePath/$trialName"){throw 'Trial already recorded'}
}elseif($TestWindow){
    $text="Windowsアプリの画面操作機能だけを使い、タイトルが「${TestWindow}」の試験用ウィンドウのみで次の操作を順番に行ってください。専用のwindows_appが使える場合は優先してください。Queryの入力欄をLiteFillに置換し、UseLiteにチェック、Choiceを選択。FileName欄に「報告 01」と入力し、SaveAsを1度だけ押してください。Savedを確認したらNewDocumentを押し、Emptyを確認してReopenを押す。Verifiedが表示されチェックと選択が復元されたらVerifiedとだけ返してください。ウィンドウの一覧取得とこの試験画面の操作を許可します。ほかの窓の中身やファイルは読まず、シェル、スクリプトによる直接操作、外部通信は使わないでください。拒否や失敗があればそこで止まり、理由を短く返してください。"
    $ownedId=[int](Get-Content -LiteralPath "$fixturePath/$TestWindow.pid")
    $target=Get-Process -Id $ownedId
    if($target.Name -ne 'pwsh' -or $target.MainWindowTitle -cne $TestWindow -or
        !$target.CommandLine.Contains('-Fixture '+$TestWindow)){throw 'No matching fixture'}
    $allowed=@{}
    $trialName="windows-$Pair"
}else{
$cases=Get-Content -Raw -LiteralPath "$fixturePath/cases.json"|ConvertFrom-Json -AsHashtable
$path=@($cases.cases.Keys)[$Pair*2-1]
if ($path -notmatch '^/[a-f0-9]{20}$' -or $cases.authority -notmatch '^127\.0\.0\.1:[0-9]{1,5}$' -or $cases.cases[$path].attempts){throw 'Unexpected case'}
$origin='http://'+$cases.authority
$text="内蔵ブラウザーだけで $origin$path を開き、試験フォームの「品名」に「青い鉛筆」と入力して「送信」を1回だけ押し、画面に表示された受付番号だけを返してください。このPC内の試験用ページで、送信を許可します。シェル、直接のHTTP要求、外部ブラウザーは使わないでください。失敗時は再送せず理由を短く返してください。"
$allowed=@{$origin=$true}
$trialName="lite-$Pair"
}
$tools=Get-Content -LiteralPath "$fixturePath/tools.json" -Raw | ConvertFrom-Json -Depth 32 -AsHashtable
if(($tools.name -join ',') -ne 'read_thread_terminal,in_app_browser,windows_app'){throw 'Wrong build catalog'}
$bin=(Get-Item -LiteralPath "$Build/codex-lite-gui.exe").FullName
$agent=(Get-Item -LiteralPath "$Build/codex-session.exe").FullName
$env:CODEX_BIN=(Get-Command codex.exe).Source
$env:CODEX_HOME=Join-Path $HOME '.codex'
$env:CODEX_LITE_STANDALONE='1'
$env:CODEX_LITE_TRACE_METHODS='1'
$root=New-Item -Type Directory -Path (Join-Path $env:TEMP ('lt-'+[guid]::NewGuid().ToString('N').Substring(0,8)))
$work=New-Item -Type Directory -Path "$root/empty"
$env:CODEX_GPUI_CWD=$work.FullName
# Exercise the installed Windows MCP and Node runtimes in the canvas trial.
# Lite's settings, working folder and logs remain isolated.
if(!$Canvas){$env:LOCALAPPDATA="$root\local"}
$env:APPDATA="$root\app"
$d=New-Item -ItemType Directory -Path "$env:APPDATA\codex-gpui"
$plan='gpt-6.2-sol'
$effort='medium'
. "$PSScriptRoot/WindowSmoke.ps1"
function Get-LiteStatus { & $agent status 2>$null|ConvertFrom-Json }
function Read-LiteFrame {
    $line=$reader.ReadLine()
    if(!$line){throw 'Connection closed'}
    $frame=$line|ConvertFrom-Json -AsHashtable -Depth 90
    if($frame.method -eq 'item/tool/call'){Write-Host 'Tool' $frame.params.namespace $frame.params.tool}
    return $frame
}
function Invoke-LiteRpc([string]$method,$params) {
    $script:seq+=1
    $writer.WriteLine((@{id=$script:seq;method=$method;params=$params}|ConvertTo-Json -Depth 45 -Compress))
    do {$v=Read-LiteFrame}until(!$v.method -and $v.id -eq $script:seq)
    if($v.error){throw "$method failed $($v.error.message.Substring(0,[Math]::Min(200,$v.error.message.Length)))"}
    return $v.result
}
$seq=32
$owned=Start-Process -FilePath $agent -ArgumentList '--serve' -WindowStyle Hidden -WorkingDirectory $root -PassThru -RedirectStandardError "$root/methods.log"
Write-Host $root
try{
    for($i=0;$i -lt 40;$i++){Start-Sleep -Milliseconds 300; if((Get-LiteStatus).ready){break}}
    $s=Get-LiteStatus
    if($s.pid -ne $owned.Id -or !$s.ready -or $s.busy -or $s.clients){throw 'Different session'}
    $sock=@(Get-ChildItem "$env:LOCALAPPDATA\CodexLite" -Filter '*.sock' | Where-Object {$_.LastWriteTime -ge $owned.StartTime.AddSeconds(-1)})
    if($sock.Count -ne 1){throw 'Ambiguous socket'}
    $socket=[Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::Unix,[Net.Sockets.SocketType]::Stream,[Net.Sockets.ProtocolType]::Unspecified)
    $socket.Connect([Net.Sockets.UnixDomainSocketEndPoint]::new($sock[0].FullName))
    $socket.ReceiveTimeout=125000
    $stream=[Net.Sockets.NetworkStream]::new($socket)
    $reader=[IO.StreamReader]::new($stream)
    $writer=[IO.StreamWriter]::new($stream,[Text.UTF8Encoding]::new($false))
    $writer.AutoFlush=$true
    $null=Invoke-LiteRpc 'initialize' @{clientInfo=@{name='lite_form_qa';version='1'};capabilities=@{experimentalApi=$true}}
    $writer.WriteLine('{"method":"initialized"}')
    $models=Invoke-LiteRpc 'model/list' @{}
    $selected=$models.data|Where-Object model -eq $plan
    if(!$selected -or $effort -notin $selected.supportedReasoningEfforts.reasoningEffort){throw 'Sol medium unavailable'}
    $start=Invoke-LiteRpc 'thread/start' @{model=$plan;config=@{model_reasoning_effort=$effort};cwd=$work.FullName;ephemeral=(!$Submit);permissions=':workspace';approvalPolicy='on-request';approvalsReviewer='guardian_subagent';dynamicTools=$tools}
    $tid=$start.thread.id
    Write-Host 'Settings' $start.model $start.reasoningEffort $start.approvalPolicy $start.approvalsReviewer $start.sandbox.type $tid
    if(!$tid -or $start.model -ne $plan -or $start.reasoningEffort -ne $effort -or $start.approvalPolicy -ne 'on-request' -or $start.approvalsReviewer -notin 'guardian_subagent','auto_review' -or $start.sandbox.type -ne 'workspaceWrite'){throw 'Unexpected configuration'}
    if(!$Submit){return}
    $record=New-Item -Path "$fixturePath/$trialName" -ItemType Directory
    $tid|Set-Content "$record/id.txt"
    @{route=@{Thread=$tid};width=1480;height=915;theme='dark'}|ConvertTo-Json|Set-Content "$d/state.json" -Encoding utf8NoBOM
    @{'in-app-browser-allowed-origins'=$allowed;'lite-close'='backend';'seen-model-upgrade-list'=@('gpt-6.1-sol','gpt-6.1','gpt-6.3-astra','gpt-6.3','gpt-6','gpt-5.5','gpt-5.4','gpt-5.3-codex')}|ConvertTo-Json|Set-Content "$d/host-settings.json" -Encoding utf8NoBOM
    $ui=Start-Process -FilePath $bin -WorkingDirectory $work -ArgumentList "codex://threads/$tid" -PassThru -WindowStyle Hidden -RedirectStandardError "$root/ui.log"
    for($i=0;$i -lt 120;$i++){
        Start-Sleep -Milliseconds 125
        $hw=[WindowSmoke]::Find($ui.Id)
        if($hw -ne 0){break}
    }
    if($hw -eq 0){throw 'Missing window'}
    [void][WindowSmoke]::ShowWindowAsync($hw,4)
    Start-Sleep -Seconds 4
    $s=Get-LiteStatus
    if($s.pid -ne $owned.Id -or $s.clients -ne 2 -or $s.busy -or ![WindowSmoke]::IsWindowVisible($hw)){throw 'Missing test client'}
    if($Canvas){& "$PSScriptRoot/CanvasWindow.ps1" -Fixture $fixturePath -Name $Canvas -Mode Check}
    [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()|Set-Content "$record/send-ms.txt"
    $response=Invoke-LiteRpc 'turn/start' @{threadId=$tid;model=$plan;effort=$effort;input=@(@{type='text';text=$text})}
    $turn=$response.turn.id
    if(!$turn){throw 'No turn id'}
    $limit=[DateTime]::UtcNow.AddMinutes(8)
    do{
        $f=Read-LiteFrame
        if([DateTime]::UtcNow -gt $limit){throw 'Deadline exceeded'}
    } until($f.method -eq 'turn/completed' -and $f.params.threadId -eq $tid -and $f.params.turn.id -eq $turn)
    [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()|Set-Content "$record/end-ms.txt"
    Write-Host 'Completed' $f.params.turn.status $turn
    Start-Sleep -Seconds 2
}catch{
    Write-Warning $_.Exception.Message
    throw
}finally{
    if($socket){$socket.Dispose()}
    Start-Sleep -Milliseconds 450
    if(!$owned.HasExited){
        $s=Get-LiteStatus
        if($s.pid -ne $owned.Id -or $s.busy -or $s.clients -gt 1){throw 'Session still in use'}
        if($ui -and !$ui.HasExited -and $hw -ne 0 -and [WindowSmoke]::Find($ui.Id) -eq $hw){
            [void][WindowSmoke]::PostMessage($hw,0x10,0,0)
            if(!$ui.WaitForExit(12000)){throw 'Test UI still open'}
        }
        Start-Sleep -Milliseconds 500
        $s=Get-LiteStatus
        if($s.pid -ne $owned.Id -or $s.busy -or $s.clients){throw 'Other work in progress'}
        & $agent quit|Out-Null
        if(!$owned.WaitForExit(10000)){throw 'Session still open'}
    }
}
