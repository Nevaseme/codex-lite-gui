# Offline Windows test. All window messages are scoped to this test's own GUI.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build,[Parameter(Mandatory)][string]$Fixture,[switch]$Inspect,[switch]$CheckWsl,[ValidateSet("","Chat","MoveChat","Peer","Rapid","Mentions","PluginModes","Settings","Usage","Profile","Controls","Speed","Models","Provider","SignedOut","Resources")][string]$Navigation="",[string]$MetricFile,[string]$AgentFixture,[switch]$AgentOnly,[switch]$SinglePrompt,[switch]$ResumeTest,[switch]$AutoHistory,[switch]$LocalTranscript,[switch]$MeasureLocal,[ValidateRange(0,30000)][int]$SendDelayMs,[switch]$CheckIdle,[switch]$CompactHandoff,[switch]$SampleHandoff,[switch]$SharedRoots)
$ErrorActionPreference='Stop'
$running=Get-Process -Name codex-lite-gui,codex-gpui -ErrorAction SilentlyContinue
if ($running | Where-Object {$_.Path -eq (Get-Item -LiteralPath "$Build/codex-lite-gui.exe").FullName}) {throw 'Test build already open'}
$agent=(Get-Item -LiteralPath "$Build/codex-session.exe").FullName
$bin=(Get-Item -LiteralPath "$Build/codex-lite-gui.exe").FullName
$env:CODEX_BIN=(Get-Item -LiteralPath $Fixture).FullName
. "$PSScriptRoot/WindowSmoke.ps1"
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ProjectPoint {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr w, ref Point p);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    public static int FromScreen(IntPtr w, int x, int y) {
        var original=SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            var p=new Point { X=x, Y=y };
            if(!ScreenToClient(w,ref p) || p.X<0 || p.Y<0 || p.X>32767 || p.Y>32767)
                throw new InvalidOperationException("Not a client point");
            return (p.Y<<16)|p.X;
        } finally { SetThreadDpiAwarenessContext(original); }
    }
}
'@
$root=New-Item -Type Directory -Path (Join-Path $env:TEMP ('lite-layout-'+[guid]::NewGuid().ToString('N').Substring(0,8)))
# Keep both the socket and the profile separate even if the user's backend is running.
$env:USERPROFILE=$root.FullName
$env:LOCALAPPDATA="$root/local"
$env:APPDATA="$root/app"
$env:CODEX_HOME="$root/home"
$env:CODEX_GPUI_CWD=$root.FullName
$env:CODEX_LITE_TRACE_METHODS='1'
if($Navigation -in 'PluginModes','Mentions'){$env:LITE_QA_SLOW_APPS="$root/apps.wait"}
if($SampleHandoff -or $CompactHandoff){
    $env:LITE_HANDOFF_PROBE=if(!$SampleHandoff){'overflow'}elseif($CompactHandoff){'compact'}else{'full'}
}
if($Navigation -eq 'SignedOut'){$env:LITE_LOGIN_REQUIRED='1'}
if($Navigation -in 'Models','Provider','SignedOut'){
    $env:LITE_MODELS="$root/models"
    $env:LITE_ACP_LOG="$root/events"
    $null=New-Item -ItemType Directory -Path "$env:LOCALAPPDATA/agy/bin"
    Copy-Item -LiteralPath $AgentFixture -Destination "$env:LOCALAPPDATA/agy/bin/agy.exe"
}
if($LocalTranscript){
    $AutoHistory=$true
    $env:LITE_LOCAL_TRANSCRIPT='1'
}
if($AutoHistory){
    if($Navigation -ne 'Models' -or $ResumeTest){throw 'Use -AutoHistory with -Navigation Models only'}
    @'
from pathlib import Path
import json,os,sqlite3
folder=Path(os.environ["USERPROFILE"])
base=folder/".gemini/antigravity-cli"
(base/"conversations").mkdir(parents=True)
sid="12345678-abcd-4000-8000-123456789abc"
transcript=base/"conversations"/(sid+".db")
if os.getenv("LITE_LOCAL_TRANSCRIPT"):
    with sqlite3.connect(transcript) as db:
        db.execute("create table steps(idx integer primary key,step_type,step_format,step_payload)")
        for i,(kind,text) in enumerate([(14,b"Reply with LITE_ACP_OK only. No tools."),(15,b"LITE_ACP_OK")]):
            body=bytes([18 if kind==14 else 10,len(text)])+text
            blob=bytes([154 if kind==14 else 162,1,len(body)])+body
            db.execute("insert into steps values(?,?,0,?)",(i,kind,blob))
else:
    transcript.write_bytes(b"unrecognized format")
with sqlite3.connect(base/"conversation_summaries.db") as db:
    db.execute("""create table conversation_summaries(conversation_id,workspace_uris,title,preview,
        last_modified_time,app_data_dir,step_count,nesting_depth,parent_conversation_id)""")
    db.execute("insert into conversation_summaries values (?,?,?,?,?,?,?,?,?)",
        (sid,json.dumps([folder.as_uri()]),"Gemini 履歴テスト","", "2026-12-21 07:52:15+00:00",
         "antigravity-cli",2,0,""))
'@ | python -B -X utf8 -
    if($LASTEXITCODE){throw 'Could not create synthetic conversation index'}
    $summary="$root/.gemini/antigravity-cli/conversation_summaries.db"
    $summaryHash=(Get-FileHash -LiteralPath $summary).Hash
}
if($Navigation -eq 'Controls'){$env:LITE_PERMISSION_PROBE=Join-Path $root 'permission'}
if($Navigation -eq 'Speed'){$env:LITE_SPEED_PROBE=Join-Path $root 'speed'}
$d=New-Item -ItemType Directory -Path "$env:APPDATA/codex-gpui"
[void](New-Item -ItemType Directory -Path $env:CODEX_HOME)
@{'lite-close'='backend';'open-in-target-preferences'=@{perPath=@{'C:/QA folder'='notepad'}}}|ConvertTo-Json -Depth 6|Set-Content -LiteralPath "$d/host-settings.json" -Encoding utf8NoBOM
@{width=1250;height=840;theme='dark'}|ConvertTo-Json|Set-Content -LiteralPath "$d/state.json" -Encoding utf8NoBOM
$projects=@{}
foreach ($key in 'Alpha','Beta','Gamma') {
    $folder=New-Item -Type Directory -Path "$root/$key"
    $projects[$key]=@{id=$key;name="QA-$key";createdAt=1000;updatedAt=2000;rootPaths=@($folder.FullName)}
}
$shared="$env:CODEX_HOME/.codex-global-state.json"
$overlay="$env:CODEX_HOME/.codex-lite-state.json"
@{'local-projects'=$projects;'project-order'=@('Alpha','Beta','Gamma')} |ConvertTo-Json -Depth 8 |Set-Content -LiteralPath $shared -Encoding utf8NoBOM
if($Navigation -in @('MoveChat','Peer')){
    $env:CODEX_SQLITE_HOME=$env:CODEX_HOME
    $env:OPENAI_API_KEY=$null
    $env:CODEX_API_KEY=$null
    python -B -X utf8 "$PSScriptRoot/project_moves.py" seed
    if($LASTEXITCODE){throw 'Synthetic project initialization failed'}
}
if($SharedRoots){
    if($Navigation -ne 'Controls'){throw 'Use -SharedRoots with -Navigation Controls only'}
    $env:LITE_PROJECT_PROBE='Beta'
    $env:CODEX_SQLITE_HOME=$env:CODEX_HOME
    @'
import os, sqlite3
from pathlib import Path
p=Path(os.environ["CODEX_HOME"])
assert p.parent.name.startswith("lite-layout-")
with sqlite3.connect(p/"state_5.sqlite") as db:
    db.executescript("""
      CREATE TABLE projects(id TEXT PRIMARY KEY,name TEXT,position INTEGER,created_at_ms INTEGER,updated_at_ms INTEGER);
      CREATE TABLE project_roots(project_id TEXT,position INTEGER,path TEXT);
    """)
    for pos,name in enumerate(("Alpha","Beta","Gamma")):
        db.execute("INSERT INTO projects VALUES(?,?,?,1,1)",(name,"QA-"+name,pos))
        db.execute("INSERT INTO project_roots VALUES(?,0,?)",(name,str(p.parent/("Alpha" if name=="Beta" else name))))
'@|python -B -X utf8 -
    if($LASTEXITCODE){throw 'Could not create shared roots'}
}
$hash=(Get-FileHash -LiteralPath $shared).Hash
$ui=$null
$hwnd=0
$service=$null
function Read-Status {& $agent status |ConvertFrom-Json}
function Get-TestElements {
    if(!$hwnd -or $ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd){throw 'Window changed'}
    $owner=[System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    if($owner.Current.ProcessId -ne $ui.Id){throw 'Wrong process'}
    $owner.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
}
function Get-TestRect([string]$pattern) {
    for($attempt=0;$attempt -lt $(if($pattern -match "Gemini"){70}else{15});$attempt++){
        foreach($e in (Get-TestElements)) {
            if($e.Current.Name -match $pattern -and !$e.Current.IsOffscreen -and $e.Current.BoundingRectangle.Width -gt 4){
                return $e.Current.BoundingRectangle
            }
        }
        Start-Sleep -Milliseconds 200
    }
    throw "Control not visible $pattern"
}
function Send-TestMouse([int]$msg,[int]$pressed,[int]$x,[int]$y) {
    $point=[ProjectPoint]::FromScreen($hwnd,$x,$y)
    if($ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd -or ![WindowSmoke]::PostMessage($hwnd,$msg,$pressed,$point)){throw 'Window changed'}
    Start-Sleep -Milliseconds 95
}
function Invoke-TestClick([string]$pattern,[switch]$Right) {
    $r=Get-TestRect $pattern
    $x=$r.X+$r.Width/2
    $y=$r.Y+$r.Height/2
    Send-TestMouse 0x200 0 $x $y
    if ($Right) {
        Send-TestMouse 0x204 2 $x $y
        Send-TestMouse 0x205 0 $x $y
    }else{
        Send-TestMouse 0x201 1 $x $y
        Send-TestMouse 0x202 0 $x $y
    }
    Start-Sleep -Milliseconds 400
}
function Move-TestProject([string]$from,[string]$to,[switch]$FromPaused) {
    # UIA exposes a paused project through its named Restore button.
    # Start the drag on the label area to the left of that button.
    $a=Get-TestRect $from
    $x=if($FromPaused){$a.X-62}else{$a.X+[math]::Min($a.Width/2,80)}
    $y=$a.Y+$a.Height/2
    Send-TestMouse 0x200 0 $x $y
    Send-TestMouse 0x201 1 $x $y
    try {
        Send-TestMouse 0x200 1 ($x+18) $y
        Send-TestMouse 0x200 1 ($x+24) $y
        $b=Get-TestRect $to
        $x=$b.X+[math]::Min($b.Width/2,80)
        $y=$b.Y+$b.Height/2
        Send-TestMouse 0x200 1 $x ($y-3)
        Send-TestMouse 0x200 1 $x $y
        # A drop destination may move when an empty section appears during drag.
        $now=Get-TestRect $to
        Write-Verbose "Drag $from at $a to $to at $b. Target before release $now"
        if(!$now.Contains([double]$x,[double]$y)){
            $x=$now.X+[math]::Min($now.Width/2,80)
            $y=$now.Y+$now.Height/2
            Send-TestMouse 0x200 1 $x $y
        }
    }finally{Send-TestMouse 0x202 0 $x $y}
    Start-Sleep -Milliseconds 600
}
function Confirm-Layout([string]$order,[string]$paused) {
    $expected=($order.Split(',') | Where-Object {$_ -notin $paused.Split(',')}) -join ','
    $visible=$null
    for($i=0;$i -lt 18;$i++){
        if(Test-Path -LiteralPath $overlay){
            $s=Get-Content -LiteralPath $overlay -Raw|ConvertFrom-Json -AsHashtable
            if($s.ContainsKey('local-projects') -or $s.ContainsKey('thread-project-assignments')){throw 'Unexpected data mutation'}
            if(($s['lite-project-order'] -join ',') -eq $order -and ($s['lite-paused-project-ids'] -join ',') -eq $paused){
                # The background save precedes the GPUI frame. Don't point the
                # next gesture at the old row. Check the visible order too.
                $active=foreach($e in Get-TestElements){
                    $row=$e.Current
                    if(!$row.IsOffscreen -and $row.Name -match '^QA-(Alpha|Beta|Gamma)$'){
                        [pscustomobject]@{Name=$Matches[1];Y=$row.BoundingRectangle.Y}
                    }
                }
                $visible=($active | Sort-Object Y | ForEach-Object {$_.Name}) -join ','
                if($visible -eq $expected){
                    Write-Host "Verified order [$order] paused [$paused] visible [$visible]"
                    return
                }
            }
        }
        Start-Sleep -Milliseconds 150
    }
    $actual=if(Test-Path -LiteralPath $overlay){Get-Content -LiteralPath $overlay -Raw|ConvertFrom-Json -AsHashtable}else{@{}}
    throw "Unexpected layout, expected [$order] and [$paused], found [$($actual['lite-project-order'] -join ',')] and [$($actual['lite-paused-project-ids'] -join ',')], visible [$visible]"
}
function Open-LayoutWindow {
    $params=@{}
    if($AgentOnly){$params.ArgumentList='--gemini'}
    if($CheckWsl){$params.ArgumentList='codex://settings/connections/ssh'}
    $script:ui=Start-Process -FilePath $bin @params -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardError "$root/gui-$cycle.log"
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 100
        if($ui.HasExited -or $clock.Elapsed.TotalSeconds -gt 35){throw 'No test GUI'}
        $script:hwnd=[WindowSmoke]::Find($ui.Id)
    } until ($hwnd -ne 0)
    $script:windowMs=$clock.ElapsedMilliseconds
    if(![WindowSmoke]::ShowBehind($hwnd)){throw 'Could not show test window'}
    Start-Sleep -Seconds 3
}
function Close-LayoutWindow {
    if($ui -and !$ui.HasExited -and $hwnd -and [WindowSmoke]::Find($ui.Id) -eq $hwnd){
        [void][WindowSmoke]::PostMessage($hwnd,0x10,0,0)
        if(!$ui.WaitForExit(12000)){throw 'GUI did not close'}
    }
}
Write-Host $root.Name
if($PSBoundParameters.ContainsKey("SendDelayMs")){

# Measure from actual window messages to the real CLI's loopback request.
# Always run one sample per isolated process. Never read the user's auth or prompts.
if($AgentOnly -or $Navigation -or $AgentFixture -or $AutoHistory){throw 'Use a separate latency run'}
$env:CODEX_LITE_IDLE_SECONDS="8"
Remove-Item Env:CODEX_LITE_TRACE_METHODS -ErrorAction SilentlyContinue
$null=New-Item -ItemType Directory -Force -Path $env:LOCALAPPDATA
$env:CODEX_API_KEY=$null
$env:OPENAI_API_KEY=$null
$env:CODEX_LITE_NO_KIRO_AOT="1"
$env:CODEX_LITE_NO_PREWARM=$null
$env:CODEX_LITE_STANDALONE="1"
Add-Type -Path "$PSScriptRoot/Footprint.cs"
$port=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
$port.Start()
$localPort=$port.LocalEndpoint.Port
@"
model="gpt-6.2-sol"
model_reasoning_effort="low"
model_provider="localqa"
[model_providers.localqa]
name="Local QA"
base_url="http://127.0.0.1:$localPort/v1"
wire_api="responses"
"@|Set-Content -Encoding utf8NoBOM -LiteralPath "$env:CODEX_HOME/config.toml"
$cycle=0
function Get-LiteMemory {
  $children=@(Get-CimInstance Win32_Process -Filter "Name='codex-session.exe' or Name='codex.exe' or Name='agy.exe'")
  $pids=@($ui.Id)
  foreach($step in 1,2,3){foreach($item in $children){if($item.ParentProcessId -in $pids -and $item.ProcessId -notin $pids){$pids+=$item.ProcessId}}}
  $stat=@{}
  foreach($p in Get-Process -Id $pids -ErrorAction SilentlyContinue){
    $stat[$p.ProcessName]=@([LiteFootprint]::Sample($p,0)[0],[math]::Round($p.PrivateMemorySize64/1mb,2))
  }
  return $stat
}
function Send-QA {

 $sw=[Diagnostics.Stopwatch]::StartNew()
 foreach($ch in 'OK'.ToCharArray()){[void][WindowSmoke]::PostMessage($hwnd,0x102,[int]$ch,1)}
 if($delay -gt 0){Start-Sleep -Milliseconds $delay}
 $send=$sw.Elapsed.TotalMilliseconds
 [void][WindowSmoke]::PostMessage($hwnd,0x100,13,0x1c0001)
 [void][WindowSmoke]::PostMessage($hwnd,0x101,13,0xc01c0001)
 $limit=[DateTime]::Now.AddSeconds(10)
 do{
  while(!$port.Pending() -and [DateTime]::Now -lt $limit){[Threading.Thread]::Sleep(2)}
  if(!$port.Pending()){

    throw "No local request"
  }
  $client=$port.AcceptTcpClient()
  $ms=$sw.Elapsed.TotalMilliseconds
  $stream=$client.GetStream()
  $stream.ReadTimeout=2000
  $head=''
  while(!$head.EndsWith("`r`n`r`n")){
   $b=$stream.ReadByte(); if($b -lt 0 -or $head.Length -gt 65535){throw "Malformed local request"}
   $head+=[char]$b
  }
  $header=$head.Split("`r`n")[0]
  if($head -match 'Content-Length:\s*(\d+)'){
   $length=[int]$Matches[1]
   if($length -gt 16000000){throw 'Unexpected test payload'}
   $body=[byte[]]::new($length)
   $stream.ReadExactly($body,0,$length)
  }
  $payload=@'
data: {"type":"response.created","response":{"id":"resp_lite_test","status":"in_progress","object":"response"}}

data: {"type":"response.output_item.done","output_index":0,"item":{"type":"message","id":"msg_qa","role":"assistant","content":[{"type":"output_text","text":"OK","annotations":[]}],"status":"completed"}}

data: {"type":"response.completed","response":{"id":"resp_lite_test","status":"completed","object":"response","usage":{"input_tokens":1,"output_tokens":1,"total_tokens":2},"output":[]}}

'@
  $payload+="`n`n"
  $answer="HTTP/1.1 200 OK`r`nContent-Length: $($payload.Length)`r`nContent-Type: text/event-stream`r`nConnection: close`r`n`r`n$payload"
  $bytes=[Text.Encoding]::ASCII.GetBytes($answer)
  $stream.Write($bytes,0,$bytes.Length)
  $client.Dispose()
 } until($header -match '^POST /v1/responses ')
 return [ordered]@{ms=[math]::Round($ms,1);send=[math]::Round($send,1);post=[math]::Round($ms-$send,1)}
}
try{
 foreach($delay in @($SendDelayMs)){
  $cycle++
  Open-LayoutWindow
  $mem=Get-LiteMemory
  Write-Host "view $cycle $windowMs $($mem|ConvertTo-Json -Compress)"
  $result=Send-QA
  Start-Sleep -Milliseconds 1400
  $active=Get-LiteMemory
  $state=python -B -c "import os,sqlite3; db=sqlite3.connect('file:'+os.environ['CODEX_HOME']+'/thread_history_1.sqlite?mode=ro',uri=True); print(db.execute('select status from thread_turns order by rollout_ordinal desc limit 1').fetchone()[0])"
  $report=[ordered]@{state=$state;build=$Build;delay=$delay;window=$windowMs;view=$mem;active=$active;time=$result}
  if($CheckIdle){
    Start-Sleep -Seconds 18
    $report.idle=Get-LiteMemory
    if($ResumeTest){
      if($report.idle.Count -ne 1 -or !$report.idle.ContainsKey('codex-lite-gui')){
        throw 'Expected the GUI alone after the idle deadline'
      }
      $report.next=Send-QA
      Start-Sleep -Seconds 2
      $completed=python -B -c "import os,sqlite3; db=sqlite3.connect('file:'+os.environ['CODEX_HOME']+'/thread_history_1.sqlite?mode=ro',uri=True); print(db.execute('select count(distinct thread_id),count(*) from thread_turns where status=?',('completed',)).fetchone())"
      if($LASTEXITCODE -or $completed -ne '(1, 2)'){throw 'Expected two completed turns in the same thread'}
      $report.sameThread=$true
    }
  }
  $report|ConvertTo-Json -Depth 6 -Compress
  if($state -ne 'completed'){throw 'Expected a completed local response'}
 }
}finally{
 $port.Stop()
 Close-LayoutWindow
 if(Test-Path "$env:LOCALAPPDATA/CodexLite/*.sock"){& $agent quit |Out-Null}
}
 return
}
try{
    if(!$AgentOnly){
    $service=Start-Process -FilePath $agent -ArgumentList '--serve' -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardError "$root/methods.log"
    for($i=0;$i -lt 45;$i++){
        Start-Sleep -Milliseconds 250
        if($service.HasExited){throw 'Broker unavailable'}
        $s=Read-Status
        if($s.ready){break}
    }
    if(!$s.ready -or $s.pid -ne $service.Id -or $s.clients -or $s.busy){throw 'Not a clean test session'}
    }
    $cycle=1
    Open-LayoutWindow
    if ($MetricFile) {
        $null=Get-TestRect '^QA-Alpha$'
        Add-Type -Path "$PSScriptRoot/Footprint.cs"
        Start-Sleep -Seconds 6
        $procs=@($ui,$service)
        $start=@($procs|ForEach-Object {$_.Refresh();$_.TotalProcessorTime.TotalMilliseconds})
        Start-Sleep -Seconds 5
        $end=@($procs|ForEach-Object {$_.Refresh();$_.TotalProcessorTime.TotalMilliseconds})
        $sample=[LiteFootprint]::Sample($ui,$hwnd)
        $broker=[LiteFootprint]::Sample($service,[IntPtr]::Zero)
        $row=[pscustomobject]@{Build=Split-Path $Build -Leaf;Keep=[bool]$env:CODEX_LITE_KEEP_HEAP_CACHE;WindowMs=$script:windowMs;Gui=$sample[0];Broker=$broker[0];GuiCommit=[math]::Round($ui.PrivateMemorySize64/1MB,2);GuiCpuMs=$end[0]-$start[0];BrokerCpuMs=$end[1]-$start[1];GuiLarge=$sample[3];GuiSmall=$sample[4]}
        $row|Export-Csv -NoTypeInformation -Append -LiteralPath $MetricFile
        Write-Host "GUI $($row.Gui) MiB, session $($row.Broker) MiB"
        return
    }
    if ($Inspect){
        Get-TestElements|Where-Object {$_.Current.Name}|Select-Object -First 32 | ForEach-Object {Write-Host $_.Current.ControlType.ProgrammaticName $_.Current.Name.Substring(0,[Math]::Min(42,$_.Current.Name.Length)) $_.Current.BoundingRectangle}
        return
    }
    if ($Navigation) {
        switch ($Navigation) {
            Rapid {
                # Both gestures must reach the GUI before we allow the first write to commit.
                $null=Get-TestRect '^プロジェクトを更新$'
                $lock=[IO.File]::Open("$env:CODEX_HOME/.codex-lite-state.lock",'OpenOrCreate','ReadWrite','ReadWrite')
                try{
                    $lock.Lock(0,1)
                    Move-TestProject '^QA-Alpha$' '^QA-Beta$'
                    Move-TestProject '^QA-Gamma$' '^QA-Alpha$'
                    if(Test-Path -LiteralPath $overlay){throw 'A gesture escaped the profile lock'}
                }finally{$lock.Dispose()}
                Confirm-Layout 'Beta,Gamma,Alpha' ''
                Invoke-TestClick '^QA-Gamma$' -Right
                Invoke-TestClick '^下へ移動$'
                Confirm-Layout 'Beta,Alpha,Gamma' ''
                Invoke-TestClick '^QA-Alpha$' -Right
                Invoke-TestClick '^上へ移動$'
                Confirm-Layout 'Alpha,Beta,Gamma' ''
                # A separate edit on the disposable profile must be visible on refresh.
                $new=Get-Content -LiteralPath $overlay -Raw|ConvertFrom-Json -AsHashtable
                $new['lite-paused-project-ids']=@('Beta')
                $new|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $overlay -Encoding utf8NoBOM
                Invoke-TestClick '^プロジェクトを更新$'
                Confirm-Layout 'Alpha,Beta,Gamma' 'Beta'
                Close-LayoutWindow
                $cycle=2
                Open-LayoutWindow
                Confirm-Layout 'Alpha,Beta,Gamma' 'Beta'
                if((Get-Content "$root/methods.log" -Raw) -match 'turn/start|thread/resume|project/delete|project/move|thread/archive'){throw 'Unexpected server request'}
                Write-Host 'Verified queued gestures, both menu directions, refresh and restart'
                return
            }
            Peer {
                $null=Get-TestRect '^QA-MoveChat$'
                if(Get-TestElements |Where-Object {$_.Current.Name -eq 'QA-OtherProject'}){throw 'Peer profile not empty'}
                python -B -X utf8 "$PSScriptRoot/project_moves.py" peer-add
                if($LASTEXITCODE){throw 'Peer create failed'}
                Invoke-TestClick '^プロジェクトを更新$'
                $null=Get-TestRect '^QA-OtherProject$'
                Move-TestProject '^QA-MoveChat$' '^QA-OtherProject$'
                Start-Sleep -Milliseconds 1400
                Close-LayoutWindow
                $cycle=2
                Open-LayoutWindow
                $row=Get-TestRect '^QA-OtherProject$'
                $chat=Get-TestRect '^QA-MoveChat$'
                if($chat.Y -le $row.Y -or $chat.Y -ge (Get-TestRect '^QA-Alpha$').Y){throw 'Moved chat did not stay in the new project after restart'}
                python -B -X utf8 "$PSScriptRoot/project_moves.py" peer-check
                if($LASTEXITCODE){throw 'Peer readback failed'}
                return
            }
            MoveChat {
                $null=Get-TestRect '^QA-MoveChat$'
                $rows=@(Get-TestElements|Where-Object {$_.Current.Name -match '^QA-(Alpha|Beta|Gamma)$'})
                if($rows.Count -ne 3){throw "Duplicate or missing projects: $($rows.Count)"}
                $before=Get-TestRect '^QA-MoveChat$'
                if($before.Y -gt (Get-TestRect '^QA-Beta$').Y){throw 'Wrong initial membership'}
                $other=Get-TestRect '^QA-OtherChat$'
                if($other.Y -le $before.Y){
                    Get-TestElements |Where-Object {$_.Current.Name -like 'QA-*'} |ForEach-Object {Write-Host $_.Current.Name $_.Current.BoundingRectangle}
                    throw "Initial chat order is wrong: $before / $other"
                }
                Move-TestProject '^QA-MoveChat$' '^QA-OtherChat$'
                if((Get-TestRect '^QA-OtherChat$').Y -ge (Get-TestRect '^QA-MoveChat$').Y){throw 'Move down failed'}
                Invoke-TestClick '^折りたたむ QA-Alpha$'
                $null=Get-TestRect '^展開 QA-Alpha$'
                Close-LayoutWindow
                $cycle=10
                Open-LayoutWindow
                Invoke-TestClick '^展開 QA-Alpha$'
                $null=Get-TestRect '^折りたたむ QA-Alpha$'
                if((Get-TestRect '^QA-OtherChat$').Y -ge (Get-TestRect '^QA-MoveChat$').Y){throw 'Manual order changed after restart'}
                Invoke-TestClick '^QA-Alpha$' -Right
                Invoke-TestClick '^会話を更新順に戻す$'
                if((Get-TestRect '^QA-OtherChat$').Y -le (Get-TestRect '^QA-MoveChat$').Y){throw 'Reset manual order failed'}
                Write-Host 'Verified manual chat order and collapse after restart, then reset to recent order'
                Move-TestProject '^QA-MoveChat$' '^QA-Beta$'
                Start-Sleep -Seconds 3
                python -B -X utf8 "$PSScriptRoot/project_moves.py" check
                if($LASTEXITCODE){throw 'Drop did not persist'}
                $batch=Get-Content -LiteralPath "$env:CODEX_HOME/.codex-lite-project-queue.json" -Raw|ConvertFrom-Json -AsHashtable
                if($batch.Count){
                    $null=Get-TestRect '^プロジェクトを更新（保留中）$'
                    Invoke-TestClick '^プロジェクトを更新（保留中）$'
                    $null=Get-TestRect '^プロジェクトを更新（保留中）$'
                    Write-Host 'Pending change remains visible after explicit refresh'
                }
                Close-LayoutWindow
                $cycle=2
                Open-LayoutWindow
                $after=Get-TestRect '^QA-MoveChat$'
                if($after.Y -le (Get-TestRect '^QA-Beta$').Y -or $after.Y -ge (Get-TestRect '^QA-Gamma$').Y){throw 'Wrong membership after restart'}
                Write-Host 'Verified chat drag to Beta and restart'
                if($batch.Count){
                    $null=Get-TestRect '^プロジェクトを更新（保留中）$'
                    Close-LayoutWindow
                    # Disable only the disposable profile. The pending assignment
                    # must survive a restart without being applied or dropped.
                    $path="$env:CODEX_HOME/.codex-lite-project-queue.json"
                    $digest=(Get-FileHash -LiteralPath $path).Hash
                    $prefs="$d/host-settings.json"
                    $opts=Get-Content -LiteralPath $prefs -Raw|ConvertFrom-Json -AsHashtable
                    $opts['lite-project-desktop-sync']=$false
                    $opts|ConvertTo-Json -Depth 12|Set-Content -LiteralPath $prefs -Encoding utf8NoBOM
                    $cycle=3
                    Open-LayoutWindow
                    Invoke-TestClick '^プロジェクトを更新（停止中）$'
                    $null=Get-TestRect '^プロジェクトを更新（停止中）$'
                    if((Get-FileHash -LiteralPath $path).Hash -ne $digest){throw 'Paused batch changed'}
                    python -B -X utf8 "$PSScriptRoot/project_moves.py" check
                    if($LASTEXITCODE){throw 'Disabled sync lost the assignment'}
                    Write-Host 'Disabled sync preserved the exact pending batch'
                }
                Invoke-TestClick '^QA-MoveChat$' -Right
                Invoke-TestClick '^プロジェクトに移動$'
                Invoke-TestClick '^プロジェクトから外す$'
                Start-Sleep -Milliseconds 800
                Close-LayoutWindow
                $cycle=11
                Open-LayoutWindow
                $detached=Get-TestRect '^QA-MoveChat$'
                if($detached.Y -le (Get-TestRect '^QA-Gamma$').Y){throw 'A detached chat reappeared under a project'}
                Write-Host 'Verified context menu detach and restart without cwd reattachment'
                Invoke-TestClick '^QA-MoveChat$' -Right
                Invoke-TestClick '^プロジェクトに移動$'
                $dest=Get-TestElements |Where-Object {$_.Current.Name -eq 'QA-Beta' -and $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::MenuItem} |Select-Object -First 1
                if(!$dest){throw 'Project menu target missing'}
                $rect=$dest.Current.BoundingRectangle
                $x=$rect.X+$rect.Width/2; $y=$rect.Y+$rect.Height/2
                Send-TestMouse 0x200 0 $x $y
                Send-TestMouse 0x201 1 $x $y
                Send-TestMouse 0x202 0 $x $y
                Start-Sleep -Milliseconds 950
                $moved=Get-TestRect '^QA-MoveChat$'
                if($moved.Y -le (Get-TestRect '^QA-Beta$').Y -or $moved.Y -ge (Get-TestRect '^QA-Gamma$').Y){throw 'Menu reassignment failed'}
                Write-Host 'Verified reassignment from menu'
                return
            }
            SignedOut {
                $null=Get-TestRect '^モデル：Gemini Helium$'
                if((Get-Content $env:LITE_ACP_LOG -Raw) -match 'initialized|answered'){throw 'Model called without sending'}
                Write-Host 'Gemini ready without an OpenAI sign-in'
            }
            Provider {
                Invoke-TestClick '^(設定を開く|Open settings)$'
                Invoke-TestClick '^Gemini$'
                if((Get-Content "$d/host-settings.json" -Raw|ConvertFrom-Json).'lite-start-provider' -ne 'gemini'){throw 'Gemini startup preference not saved'}
                Close-LayoutWindow
                $cycle++
                Open-LayoutWindow
                $null=Get-TestRect '^モデル：Gemini Helium$'
                Invoke-TestClick '^(設定を開く|Open settings)$'
                Invoke-TestClick '^Codex$'
                if((Get-Content "$d/host-settings.json" -Raw|ConvertFrom-Json).'lite-start-provider' -ne 'codex'){throw 'Codex startup preference not saved'}
                Close-LayoutWindow
                $cycle++
                Open-LayoutWindow
                $null=Get-TestRect '^モデル：Test Model$'
                Write-Host 'Both startup preferences survived restart'
            }
            Models {
                function Send-ModelText([string]$message) {
                    foreach($ch in $message.ToCharArray()){
                        if([WindowSmoke]::Find($ui.Id) -ne $hwnd -or ![WindowSmoke]::PostMessage($hwnd,0x102,[int]$ch,1)){throw 'Window changed'}
                    }
                    Start-Sleep -Milliseconds 400
                    Invoke-TestClick '^(Send|送信)$'
                }
                function Select-Model([string]$name) {
                    Invoke-TestClick '^モデル：'
                    Invoke-TestClick '^モデルを選択$'
                    Invoke-TestClick ('^'+$name+'$')
                    Invoke-TestClick '^モデル：'
                    $null=Get-TestRect ('^モデル：'+$name+'$')
                }
                function Complete-Handoff([string]$provider,[string]$selection) {
                    $null=Get-TestRect ("^"+$provider+"（.+）へ切り替えますか")
                    $btn=Get-TestElements |Where-Object {$_.Current.Name -eq $selection -and $_.Current.ProcessId -eq $ui.Id}| Select-Object -First 1
                    if(!$btn){throw 'No transfer button'}
                    if($btn.Current.ClassName -ne 'CCPushButton' -or !$btn.Current.NativeWindowHandle){throw 'Expected a Windows TaskDialog button'}
                    if(![WindowSmoke]::PostMessage([IntPtr]$btn.Current.NativeWindowHandle,0xF5,0,0)){throw 'Could not click the test button'}
                    if($selection -eq 'キャンセル'){
                        Start-Sleep -Milliseconds 1300
                        return
                    }
                    # Under load a cold thread/start can outlast a fixed sleep.
                    # Wait for the destination fixture to verify the actual input.
                    for($i=0;$i -lt 50;$i++){
                        Start-Sleep -Milliseconds 200
                        if($provider -eq 'Gemini'){
                            if((Get-Content $env:LITE_ACP_LOG -Raw) -match 'codex-to-gemini'){return}
                        }elseif(Test-Path -LiteralPath $env:LITE_MODELS){
                            $expected=if($selection -eq '今回の入力だけ'){'draft-only'}else{'gemini-to-codex'}
                            if((Get-Content $env:LITE_MODELS -Raw) -eq $expected){return}
                        }
                    }
                    throw "No verified handoff to $provider"
                }
                if(!$AgentOnly -and (Test-Path $env:LITE_ACP_LOG)){throw 'Antigravity loaded before picker'}
                if($AutoHistory){
                    $idx="$env:LOCALAPPDATA/CodexLite/Gemini/session_index.jsonl"
                    if(Test-Path -LiteralPath $idx){throw 'Unexpected Lite history before selection'}
                    Invoke-TestClick '^Gemini 履歴テスト$'
                    if($LocalTranscript){
                        $null=Get-TestRect '^モデル：Gemini（前回のモデル）$'
                        if($MeasureLocal){
                            Start-Sleep -Milliseconds 800
                            $peak=& "$PSScriptRoot/MeasureConversation.ps1" -GuiPid $ui.Id -Seconds 2
                            Write-Host "Local view" ($peak|ConvertTo-Json -Compress)
                        }
                        if(Test-Path $env:LITE_ACP_LOG){throw 'agy started during local preview'}
                    }else{
                        $null=Get-TestRect '^モデル：Gemini Helium$'
                        $events=Get-Content $env:LITE_ACP_LOG -Raw
                        if($events -notmatch 'loaded' -or $events -match 'workspace|answered|config'){throw 'Unexpected prompt or session'}
                    }
                    if((Test-Path -LiteralPath $idx) -or (Get-FileHash -LiteralPath $summary).Hash -ne $summaryHash){throw 'Opening a conversation changed the index'}
                    Select-Model 'Gemini Hydrogen'
                    Send-ModelText 'Repeat your previous reply only. No tools.'
                    for($i=0;$i -lt 50;$i++){
                        Start-Sleep -Milliseconds 200
                        if((Get-Content $env:LITE_ACP_LOG -Raw) -match '(?s)continued.*answered'){break}
                    }
                    if($i -eq 50){throw 'Could not continue the existing native session'}
                    if($LocalTranscript -and @(Select-String -Path $env:LITE_ACP_LOG -Pattern '^loaded$').Count -ne 1){throw 'Expected one session/load'}
                    $row=Get-Content -LiteralPath $idx -Raw | ConvertFrom-Json
                    if($row.id -ne '12345678-abcd-4000-8000-123456789abc' -or $row.model -ne 'gemini-4-hydrogen'){throw 'Wrong conversation'}
                    Write-Host 'Verified automatic history, lazy open and continuation without explicit import'
                    return
                }
                Select-Model 'Gemini Hydrogen'
                if(!$AgentOnly -and ((Get-Content $env:LITE_ACP_LOG -Raw) -match 'initialized|answered')){throw 'Agent connected before send'}
                Send-ModelText 'Reply with LITE_ACP_OK only. No tools.'
                for($i=0;$i -lt 100 -and ((Get-Content $env:LITE_ACP_LOG -Raw) -notmatch 'answered');$i++){Start-Sleep -Milliseconds 300}
                $events=Get-Content $env:LITE_ACP_LOG -Raw
                if($events -notmatch 'config gemini-4-hydrogen (low|medium)' -or $events -notmatch 'answered'){throw "Missing configuration or response $events"}
                $null=Get-TestRect '^モデル：Gemini Hydrogen$'
                Write-Host 'Verified Gemini Hydrogen and effort with streaming reply'
                if($ResumeTest){
                    Start-Sleep -Milliseconds 600
                    Close-LayoutWindow
                    $index="$env:LOCALAPPDATA/CodexLite/Gemini/session_index.jsonl"
                    $row=Get-Content -LiteralPath $index -Raw|ConvertFrom-Json
                    if($row.model -ne 'gemini-4-hydrogen' -or $row.reasoningEffort -notin 'medium','low' -or $row.turns.Count){throw 'Invalid index'}
                    $cycle++
                    Open-LayoutWindow
                    $before=Get-Content $env:LITE_ACP_LOG -Raw
                    if($before -match 'loaded' -or (!$AgentOnly -and $before -ne $events)){throw 'Session started before selection'}
                    Invoke-TestClick '^Reply with LITE_ACP_OK'
                    $null=Get-TestRect '^モデル：Gemini Hydrogen$'
                    $after=Get-Content $env:LITE_ACP_LOG -Raw
                    if($after -notmatch 'loaded' -or ($after -split 'answered').Length -ne 2){throw "Unexpected replay $after"}
                    Send-ModelText 'Repeat your previous reply only. No tools.'
                    for($i=0;$i -lt 100;$i++){
                        Start-Sleep -Milliseconds 300
                        $after=Get-Content $env:LITE_ACP_LOG -Raw
                        if(($after -split 'answered').Length -ge 3){break}
                    }
                    $level=$row.reasoningEffort
                    if($after -notmatch "(?s)loaded.*config gemini-4-hydrogen $level.*continued.*answered"){throw "Failed to continue $after"}
                    Write-Host "Verified restart, lazy load, same session, restored Hydrogen $level and follow-up reply"
                    return
                }
                if($AgentOnly -or $SinglePrompt){return}
                Select-Model 'Test Model'
                Send-ModelText 'BACK_TO_CODEX'
                Complete-Handoff 'Codex' 'キャンセル'
                if(Test-Path $env:LITE_MODELS){throw 'Unexpected send after cancellation'}
                Invoke-TestClick '^(Send|送信)$'
                $transfer=if($CompactHandoff){'履歴を絞って送信'}else{'履歴も含めて送信'}
                Complete-Handoff 'Codex' $transfer
                if(!(Test-Path $env:LITE_MODELS)){throw 'Missing Gemini history'}
                Write-Host 'Verified cancel, draft and Gemini to Codex'
                Select-Model 'Gemini Helium'
                Send-ModelText 'ROUNDTRIP'
                Complete-Handoff 'Gemini' $transfer
                if((Get-Content $env:LITE_ACP_LOG -Raw) -notmatch 'codex-to-gemini'){throw 'Missing Codex history'}
                if($CompactHandoff -or $SampleHandoff){
                    $match=Select-String -LiteralPath $env:LITE_ACP_LOG -Pattern 'handoff-bytes \d+'
                    if(!$match){throw 'Transfer did not exercise a large source'}
                    Write-Host $match.Line
                }
                Write-Host 'Verified Codex to Gemini'
                Select-Model 'Test Model'
                Send-ModelText 'NEW_ONLY'
                Complete-Handoff 'Codex' '今回の入力だけ'
                if((Get-Content $env:LITE_MODELS -Raw) -ne 'draft-only'){throw 'Draft-only selection failed'}
                Write-Host 'Verified send without history'
            }
            Speed {
                Invoke-TestClick '^(設定を開く|Open settings)$'
                $marker=Get-TestRect '^(一般|General)$'
                $cursor=Get-TestRect '^既定の権限：|^Default permissions:'
                $x=[int]$cursor.X
                $y=[int]$marker.Y
                Send-TestMouse 0x200 0 $x $y
                $pattern='^(速度：標準|Speed: Standard)$'
                for($i=0;$i -lt 24;$i++){
                    $speed=Get-TestRect $pattern
                    if($speed.Y -lt ($y+85)){break}
                    if($ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd -or
                        ![WindowSmoke]::PostMessage($hwnd,0x20A,(-120 -shl 16),(($y -shl 16) -bor $x))){throw 'Wheel message failed'}
                    Start-Sleep -Milliseconds 180
                }
                if([Math]::Abs($speed.Y-$y) -gt 230){throw 'Speed out of range'}
                function Confirm-Speed([string]$expected,[string]$label){
                    for($i=0;$i -lt 30;$i++){
                        if((Test-Path $env:LITE_SPEED_PROBE) -and (Get-Content $env:LITE_SPEED_PROBE -Raw) -eq $expected){
                            $null=Get-TestRect $label
                            Write-Host "Speed request and UI verified $expected"
                            return
                        }
                        Start-Sleep -Milliseconds 120
                    }
                    throw "Speed not recorded $expected"
                }
                Invoke-TestClick $pattern
                Invoke-TestClick '^(高速|Fast)$'
                Confirm-Speed 'rejected' $pattern
                Invoke-TestClick $pattern
                Invoke-TestClick '^(高速|Fast)$'
                Confirm-Speed 'fast' '^(速度：高速|Speed: Fast)$'
                Invoke-TestClick '^(速度：高速|Speed: Fast)$'
                Invoke-TestClick '^(標準|Standard)$'
                Confirm-Speed 'standard' $pattern
            }
            Controls {
                Invoke-TestClick '^(設定を開く|Open settings)$'
                $null=Get-TestRect '^(一般|General)$'
                $prefs=Join-Path $d 'host-settings.json'
                function Assert-Pref($key,$want){
                    for($i=0;$i -lt 20;$i++){
                        $current=Get-Content -LiteralPath $prefs -Raw|ConvertFrom-Json -AsHashtable
                        if($current[$key] -ceq $want){return}
                        Start-Sleep -Milliseconds 100
                    }
                    throw "Not saved: $key expected $want"
                }
                if($env:LITE_INSPECT_CONTROLS){
                    Get-TestElements|Where-Object {!$_.Current.IsOffscreen} |Select-Object -First 82 |ForEach-Object {Write-Host $_.Current.ControlType.ProgrammaticName $_.Current.Name.Substring(0,[Math]::Min(30,$_.Current.Name.Length)) $_.Current.BoundingRectangle}
                }
                foreach($want in @($false,$true,$false)){
                    Invoke-TestClick '^未導入ツールの自動提案$'
                    Assert-Pref 'lite-tool-suggest' $want
                }
                Write-Host 'Saved automatic tool suggestions off, on, off'
                Invoke-TestClick '^トレイ常駐$'
                Assert-Pref 'lite-close' 'tray'
                Invoke-TestClick '^バックエンドのみ$'
                Assert-Pref 'lite-close' 'backend'
                Write-Host 'Close mode saved twice'
                Invoke-TestClick '^既定の権限：|^Default permissions:'
                Invoke-TestClick '^(読み取り専用|Read only)$'
                Assert-Pref 'lite-default-permission' 'read'
                Invoke-TestClick '^ファイルを開く既定のアプリ：|^Default file open destination:'
                Invoke-TestClick '^(エクスプローラー|File Explorer)$'
                $saved=Get-Content -LiteralPath $prefs -Raw|ConvertFrom-Json -AsHashtable
                if($saved['open-in-target-preferences']['global'] -ne 'fileManager'){throw 'Open preference was not saved'}
                if($saved['open-in-target-preferences']['perPath']['C:/QA folder'] -ne 'notepad'){throw 'Per-folder value was lost'}
                # UIA can expose the Office control even if it is clipped below
                # the settings viewport. Bring it into view before clicking.
                $cursor=Get-TestRect '^トレイ常駐$'
                $x=[int]$cursor.X
                $y=[int]$cursor.Y
                Send-TestMouse 0x200 0 $x $y
                for($i=0;$i -lt 8;$i++){
                    $office=Get-TestRect '^初回のみ$'
                    if($office.Y -le $y+12){break}
                    if($ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd -or
                        ![WindowSmoke]::PostMessage($hwnd,0x20A,(-120 -shl 16),(($y -shl 16) -bor $x))){throw 'Wheel message failed'}
                    Start-Sleep -Milliseconds 180
                }
                Write-Host "Office control moved into view" $office.Y $y
                Invoke-TestClick '^初回のみ$'
                Assert-Pref 'lite-office-confirm' 'first'
                Invoke-TestClick '^毎回確認$'
                Assert-Pref 'lite-office-confirm' 'always'
                for($i=0;$i -lt 12;$i++){
                    $sync=Get-TestRect '^公式アプリの終了後にプロジェクトを反映$'
                    if($sync.Y -le $y){break}
                    if($ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd -or
                        ![WindowSmoke]::PostMessage($hwnd,0x20A,(-120 -shl 16),(($y -shl 16) -bor $x))){throw 'Wheel message failed'}
                    Start-Sleep -Milliseconds 180
                }
                foreach($want in @($false,$true)){
                    Invoke-TestClick '^Codex とプロジェクトの並び順を共有$'
                    Assert-Pref 'lite-project-order-sync' $want
                }
                Write-Host 'Saved project order sharing off and on'
                foreach($want in @($true,$false)){
                    Invoke-TestClick '^公式アプリの終了後にプロジェクトを反映$'
                    Assert-Pref 'lite-project-desktop-sync' $want
                }
                Write-Host 'Saved opt-in project reconciliation on and off'
                Invoke-TestClick '^(外観|Appearance)$'
                Invoke-TestClick '^Light$'
                if((Get-Content -LiteralPath "$d/state.json" -Raw|ConvertFrom-Json).theme -ne 'light'){throw 'Appearance not changed'}
                Invoke-TestClick '^Dark$'
                if((Get-Content -LiteralPath "$d/state.json" -Raw|ConvertFrom-Json).theme -ne 'dark'){throw 'Appearance not restored'}
                Write-Host 'Appearance switched twice, per-folder preference preserved'
                Invoke-TestClick '^(構成|Configuration)$'
                $null=Get-TestRect '^Open config.toml$'
                Invoke-TestClick '^(一般|General)$'
                Close-LayoutWindow
                $cycle++
                Open-LayoutWindow
                Invoke-TestClick '^(設定を開く|Open settings)$'
                $null=Get-TestRect '^(既定の権限：読み取り専用|Default permissions: Read only)$'
                $null=Get-TestRect '^(ファイルを開く既定のアプリ：エクスプローラー|Default file open destination: File Explorer)$'
                # Before closing we left the switch off. A click must now enable it.
                Invoke-TestClick '^未導入ツールの自動提案$'
                Assert-Pref 'lite-tool-suggest' $true
                Invoke-TestClick '^未導入ツールの自動提案$'
                Assert-Pref 'lite-tool-suggest' $false
                Write-Host 'Preferences and tool suggestions saved and restored'
                Close-LayoutWindow
                $cycle++
                Open-LayoutWindow
                $null=Get-TestRect '^QA-Alpha$'
                if($SharedRoots){
                    Invoke-TestClick '^QA-Beta$'
                    Close-LayoutWindow
                    $cycle++
                    Open-LayoutWindow
                    $state=Get-Content -LiteralPath "$d/state.json" -Raw|ConvertFrom-Json
                    if($state.selected_project_id -ne 'Beta' -or $state.project_root -ne "$root\Alpha"){throw 'Selection did not retain both project ID and shared folder'}
                }
                function Send-HomeKey($kind,$code,$arg) {
                    if($ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd -or ![WindowSmoke]::PostMessage($hwnd,$kind,$code,$arg)){
                        throw 'Test window changed'
                    }
                }
                foreach($ch in 'QA_READ_ONLY'.ToCharArray()){Send-HomeKey 0x102 ([int]$ch) 1}
                Start-Sleep -Milliseconds 500
                Invoke-TestClick '^(Send|送信)$'
                for($i=0;$i -lt 30 -and !(Test-Path "$root/permission.turn");$i++){Start-Sleep -Milliseconds 200}
                if(!(Test-Path "$root/permission.thread") -or !(Test-Path "$root/permission.turn")){
                    throw 'Expected both thread/start and turn/start with :read-only'
                }
                if($SharedRoots){
                    if((Get-Content -LiteralPath "$root/permission.project" -Raw) -ne 'Beta'){throw 'Wrong project ID on start'}
                    Write-Host 'Selected Beta with shared Alpha folder. Verified Beta in thread/start after restart'
                }
                Write-Host 'New conversation and first turn both sent :read-only'

            }
            Chat {
                Invoke-TestClick '^Switch mode, current mode: Codex$'
                Invoke-TestClick '^ChatGPT$'
                $null=Get-TestRect '^Switch mode, current mode: ChatGPT$'
                if (@(Get-TestElements|Where-Object {$_.Current.Name -match '^(QA-Alpha|Project actions|Location|Dismiss subagent banner|Codex 残り)'}).Count){throw 'Codex-only controls leaked into ChatGPT'}
                Invoke-TestClick '^Switch mode, current mode: ChatGPT$'
                Invoke-TestClick '^Codex$'
                $null=Get-TestRect '^QA-Alpha$'
            }
            Mentions {
                $null=Get-TestRect '^QA-Alpha$'
                foreach($ch in '@QA'.ToCharArray()){
                    if($ui.HasExited -or [WindowSmoke]::Find($ui.Id) -ne $hwnd -or ![WindowSmoke]::PostMessage($hwnd,0x102,[int]$ch,1)){
                        throw 'Test window changed'
                    }
                }
                for($i=0;$i -lt 35;$i++){
                    Start-Sleep -Milliseconds 100
                    $trace=Get-Content "$root/methods.log" -Raw
                    if($trace -match 'response plugin/(list|installed) '){break}
                }
                if($trace -match 'client \d+: "plugin/list"'){throw 'Composer requested the full catalog for a mention'}
                if($trace -notmatch 'response plugin/installed '){throw 'Composer did not read the installed plugins'}
                if($trace -match 'turn/start'){throw 'Unexpected model call'}
                Write-Host 'Composer used the installed list without a full catalog request'
            }
            PluginModes {
                # The installed list and local controls must work even if app/list stalls.
                $timer=[Diagnostics.Stopwatch]::StartNew()
                Invoke-TestClick '^(設定を開く|Open settings)$'
                $null=Get-TestRect '^(一般|General)$'
                Invoke-TestClick '^(プラグイン|Plugins)$'
                $prefs=Join-Path $d 'host-settings.json'
                try{
                    for($i=0;$i -lt 65;$i++){
                        if(Get-TestElements |Where-Object {$_.Current.Name -match '^QA-Sample (必要時のみ起動|On demand)$' -and !$_.Current.IsOffscreen}){break}
                        Start-Sleep -Milliseconds 180
                    }
                    $null=Get-TestRect '^QA-Sample (必要時のみ起動|On demand)$'
                    Write-Host "Plugin controls visible by $($timer.ElapsedMilliseconds) ms from opening Settings"
                    foreach($pair in @(@('demand','必要時のみ起動|On demand'),@('off','無効|Off'),@('always','常時有効|Always'))){
                        Invoke-TestClick ('^QA-Sample ('+$pair[1]+')$')
                        $saved=Get-Content -LiteralPath $prefs -Raw|ConvertFrom-Json -AsHashtable
                        if($saved['lite-plugin-modes']['sample@qa'] -ne $pair[0]){throw "Mode not saved: $($pair[0])"}
                    }
                    if((Test-Path -LiteralPath "$root/apps.wait") -and (Get-Content "$root/apps.wait") -eq 'ready'){throw 'Plugin controls waited for app/list'}
                    Write-Host 'All three modes saved before app/list completed'
                }finally{
                    [IO.File]::WriteAllText("$root/apps.release",'release')
                }
                Start-Sleep -Milliseconds 600
                $saved=Get-Content -LiteralPath $prefs -Raw|ConvertFrom-Json -AsHashtable
                if($saved['lite-plugin-modes']['sample@qa'] -ne 'always'){throw 'Late response overwrote selected mode'}
            }
            Settings {
                Invoke-TestClick '^(設定を開く|Open settings)$'
                $null=Get-TestRect '^(一般|General)$'
                if (@(Get-TestElements|Where-Object {$_.Current.Name -match "未対応|Unavailable in Lite|Show predictions|Plain text composer|Confetti cannon|Audio visualizer"}).Count){throw "Unsupported controls exposed"}
            }
            Resources {
                Add-Type -Path "$PSScriptRoot/Footprint.cs"
                $total='^合計 · 現在 ([0-9.]+) MiB · 最大時 ([0-9.]+) MiB$'
                foreach($round in 1,2) {
                    Invoke-TestClick '^(プロフィール|Profile)$'
                    Invoke-TestClick '^(メモリ使用量|Memory usage)$'
                    $null=Get-TestRect $total
                    $null=Get-TestRect '^Lite 画面 · 現在 [1-9][0-9]*\.'
                    $null=Get-TestRect '^バックエンド · 現在 [0-9]+\.'
                    if($service.HasExited){throw 'Detached session is no longer running'}
                    $private=[LiteFootprint]::Sample($service,[IntPtr]::Zero)[0]
                    $names=@((Get-TestElements)|ForEach-Object {$_.Current.Name})
                    $lines=@($names|Where-Object {$_ -match ' · 現在 .* MiB · 最大時 .* MiB$'})
                    if($lines.Count -ne 6) {throw 'Missing memory rows'}
                    Write-Host ($lines -join ' / ')
                    if(!(($lines -match '^バックエンド')[0] -match '^バックエンド · 現在 ([0-9.]+) MiB') -or [double]$Matches[1] -le 0 -or [Math]::Abs([double]$Matches[1] - $private) -gt 0.3){throw "Incorrect detached session size, observed $private MiB"}
                    Write-Host "Session private pages measured separately: $private MiB"
                    if(!(($lines -match $total)[0] -match $total) -or [double]$Matches[1] -gt [double]$Matches[2]){throw 'Invalid peak'}
                    Invoke-TestClick '^リセット$'
                    Invoke-TestClick '^閉じる$'
                    if((Get-TestElements|Where-Object {$_.Current.Name -match $total})){throw 'Panel still open'}
                }
            }
            Profile {
                Invoke-TestClick '^(プロフィール|Profile)$'
                Invoke-TestClick '^(設定|Settings)$'
                $null=Get-TestRect '^(一般|General)$'
            }
            Usage {
                Invoke-TestClick '^(Codex 残り|Codex remaining).*73%.*42%'
                $null=Get-TestRect '^(使用状況と請求|Usage & billing)$'
            }
        }
        Write-Host "Verified $Navigation"
        return
    }
    if($CheckWsl){
        Invoke-TestClick '^WSL$'
        $null=Get-TestRect '^WSL: .+ actions$'
        $null=Get-TestRect '^(接続|Connect)$'
        Write-Host 'Verified WSL settings tab, distribution and connect button without connecting'
        return
    }
    $paused='^(休止中のプロジェクト|Paused projects)$'
    $pause='^(プロジェクトを休止|Pause project)$'
    if(@(Get-TestElements|Where-Object {$_.Current.Name -match '^WSL: .*Offline'}).Count){throw 'Offline WSL shown in sidebar'}
    Move-TestProject '^QA-Alpha$' '^QA-Beta$'
    Confirm-Layout 'Beta,Alpha,Gamma' ''
    Invoke-TestClick '^QA-Alpha$' -Right
    Invoke-TestClick $pause
    Confirm-Layout 'Beta,Alpha,Gamma' 'Alpha'
    Move-TestProject '^QA-Gamma$' $paused
    Confirm-Layout 'Beta,Alpha,Gamma' 'Alpha,Gamma'
    Close-LayoutWindow
    $cycle=2
    Open-LayoutWindow
    if(@(Get-TestElements|Where-Object {$_.Current.Name -match '^QA-(Alpha|Gamma)$'}).Count){throw 'Paused rows shown after restart'}
    Invoke-TestClick $paused
    if((Get-TestRect '^(プロジェクトを戻す|Restore project) QA-Alpha$').Y -ge (Get-TestRect '^(プロジェクトを戻す|Restore project) QA-Gamma$').Y){throw 'Incorrect paused order'}
    Invoke-TestClick '^(プロジェクトを戻す|Restore project) QA-Alpha$'
    Confirm-Layout 'Beta,Alpha,Gamma' 'Gamma'
    if((Get-TestRect '^QA-Beta$').Y -ge (Get-TestRect '^QA-Alpha$').Y){throw 'Incorrect restored order'}
    Move-TestProject '^(プロジェクトを戻す|Restore project) QA-Gamma$' '^QA-Beta$' -FromPaused
    Confirm-Layout 'Gamma,Beta,Alpha' ''
    # First drop into the empty group, then pause every row and recover one.
    Move-TestProject '^QA-Gamma$' $paused
    Confirm-Layout 'Gamma,Beta,Alpha' 'Gamma'
    Move-TestProject '^QA-Alpha$' $paused
    Confirm-Layout 'Gamma,Beta,Alpha' 'Gamma,Alpha'
    Move-TestProject '^QA-Beta$' $paused
    Confirm-Layout 'Gamma,Beta,Alpha' 'Gamma,Alpha,Beta'
    Invoke-TestClick $paused
    Move-TestProject '^(プロジェクトを戻す|Restore project) QA-Beta$' '^(プロジェクト|Projects)$' -FromPaused
    Confirm-Layout 'Gamma,Beta,Alpha' 'Gamma,Alpha'
    $null=Get-TestRect '^QA-Beta$'
    if((Get-Content "$root/methods.log" -Raw) -match 'turn/start|thread/resume|project/delete|project/move|thread/archive'){throw 'Unexpected server request'}
}finally{
    Close-LayoutWindow
    if($service -and !$service.HasExited){
        Start-Sleep -Milliseconds 800
        $s=Read-Status
        if($s.pid -ne $service.Id -or $s.busy -or $s.clients -or $s.mobile){throw 'Session in use'}
        & $agent quit | Out-Null
        if(!$service.WaitForExit(10000)){throw 'Server did not close'}
    }
    if((Get-FileHash -LiteralPath $shared).Hash -ne $hash){throw 'Shared state changed'}
    Write-Host 'Shared project file unchanged'
}
