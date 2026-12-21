# Offline Windows test. All window messages are scoped to this test's own GUI.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build,[Parameter(Mandatory)][string]$Fixture,[switch]$Inspect,[switch]$CheckWsl,[ValidateSet("","Chat","Settings","Usage","Profile")][string]$Navigation="",[string]$MetricFile)
$ErrorActionPreference='Stop'
if (Get-Process -Name codex-lite-gui,codex-gpui -ErrorAction SilentlyContinue) {throw 'Lite already open'}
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
$env:LOCALAPPDATA="$root/local"
$env:APPDATA="$root/app"
$env:CODEX_HOME="$root/home"
$env:CODEX_GPUI_CWD=$root.FullName
$env:CODEX_LITE_TRACE_METHODS='1'
$d=New-Item -ItemType Directory -Path "$env:APPDATA/codex-gpui"
[void](New-Item -ItemType Directory -Path $env:CODEX_HOME)
@{'lite-close'='backend'}|ConvertTo-Json|Set-Content -LiteralPath "$d/host-settings.json" -Encoding utf8NoBOM
@{width=1250;height=840;theme='dark'}|ConvertTo-Json|Set-Content -LiteralPath "$d/state.json" -Encoding utf8NoBOM
$projects=@{}
foreach ($key in 'Alpha','Beta','Gamma') {
    $folder=New-Item -Type Directory -Path "$root/$key"
    $projects[$key]=@{id=$key;name="QA-$key";createdAt=1000;updatedAt=2000;rootPaths=@($folder.FullName)}
}
$shared="$env:CODEX_HOME/.codex-global-state.json"
$overlay="$env:CODEX_HOME/.codex-lite-state.json"
@{'local-projects'=$projects;'project-order'=@('Alpha','Beta','Gamma')} |ConvertTo-Json -Depth 8 |Set-Content -LiteralPath $shared -Encoding utf8NoBOM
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
    for($attempt=0;$attempt -lt 15;$attempt++){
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
    }finally{Send-TestMouse 0x202 0 $x $y}
    Start-Sleep -Milliseconds 600
}
function Confirm-Layout([string]$order,[string]$paused) {
    for($i=0;$i -lt 18;$i++){
        if(Test-Path -LiteralPath $overlay){
            $s=Get-Content -LiteralPath $overlay -Raw|ConvertFrom-Json -AsHashtable
            if($s.ContainsKey('local-projects') -or $s.ContainsKey('thread-project-assignments')){throw 'Unexpected data mutation'}
            if(($s['project-order'] -join ',') -eq $order -and ($s['lite-paused-project-ids'] -join ',') -eq $paused){
                Write-Host "Verified order [$order] paused [$paused]"
                return
            }
        }
        Start-Sleep -Milliseconds 150
    }
    throw "Unexpected layout, expected [$order] and [$paused]"
}
function Open-LayoutWindow {
    $params=@{}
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
try{
    $service=Start-Process -FilePath $agent -ArgumentList '--serve' -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardError "$root/methods.log"
    for($i=0;$i -lt 45;$i++){
        Start-Sleep -Milliseconds 250
        if($service.HasExited){throw 'Broker unavailable'}
        $s=Read-Status
        if($s.ready){break}
    }
    if(!$s.ready -or $s.pid -ne $service.Id -or $s.clients -or $s.busy){throw 'Not a clean test session'}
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
            Chat {
                Invoke-TestClick '^Switch mode, current mode: Codex$'
                Invoke-TestClick '^ChatGPT$'
                $null=Get-TestRect '^Switch mode, current mode: ChatGPT$'
                if (@(Get-TestElements|Where-Object {$_.Current.Name -match '^(QA-Alpha|Project actions|Location|Dismiss subagent banner|Codex 残り)'}).Count){throw 'Codex-only controls leaked into ChatGPT'}
                Invoke-TestClick '^Switch mode, current mode: ChatGPT$'
                Invoke-TestClick '^Codex$'
                $null=Get-TestRect '^QA-Alpha$'
            }
            Settings {
                Invoke-TestClick '^(設定を開く|Open settings)$'
                $null=Get-TestRect '^(一般|General)$'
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
