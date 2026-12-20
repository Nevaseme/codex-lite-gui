# Real release window, isolated host settings and no prompt. Limit all UIA calls
# to this process. Never send global input or change any user's preferences.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build)
$ErrorActionPreference='Stop'
if(Get-Process -Name codex-session,codex-lite-gui,codex-gpui -ErrorAction SilentlyContinue){throw 'Lite already open'}
$agent=(Get-Item -LiteralPath "$Build/codex-session.exe").FullName
$bin=(Get-Item -LiteralPath "$Build/codex-lite-gui.exe").FullName
. "$PSScriptRoot/WindowSmoke.ps1"
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class LitePoint {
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
$env:CODEX_HOME=Join-Path $HOME '.codex'
$env:CODEX_BIN=(Get-Command codex.exe).Source
$initial=(Get-FileHash -LiteralPath "$env:CODEX_HOME/config.toml").Hash
$root=New-Item -Type Directory -Path (Join-Path $env:TEMP ('lite-prefs-'+[guid]::NewGuid().ToString('N')))
$env:APPDATA=Join-Path $root 'app'
$env:CODEX_GPUI_CWD=$root.FullName
$env:CODEX_LITE_TRACE_METHODS='1'
$d=New-Item -ItemType Directory -Path "$env:APPDATA/codex-gpui"
$prefs=Join-Path $d 'host-settings.json'
$seed=@{'firebase@openai-curated-remote'='demand';'build-ios-apps@openai-curated-remote'='off'}
@{'lite-close'='backend';'lite-plugin-modes'=$seed} |ConvertTo-Json -Depth 4|Set-Content -LiteralPath $prefs -Encoding utf8NoBOM
@{width=1480;height=935;theme='dark'} |ConvertTo-Json|Set-Content -LiteralPath "$d/state.json" -Encoding utf8NoBOM
$condition=[System.Windows.Automation.PropertyCondition]::new(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Button)
function Get-LiteButtons {
    if($ui.HasExited -or !$hwnd -or [WindowSmoke]::Find($ui.Id) -ne $hwnd){throw 'Test window changed'}
    $element=[System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    if($element.Current.ProcessId -ne $ui.Id){throw 'Window owner changed'}
    $element.FindAll([System.Windows.Automation.TreeScope]::Descendants,$condition)
}
function Read-TestModes {
    $saved=Get-Content -LiteralPath $prefs -Raw|ConvertFrom-Json -AsHashtable
    if($saved['lite-close'] -ne 'backend'){throw 'Unrelated preference changed'}
    return $saved['lite-plugin-modes']
}
function Get-LiteTestStatus { & $agent status 2>$null |ConvertFrom-Json }
$service=$null
$ui=$null
$hwnd=0
try {
    $service=Start-Process -FilePath $agent -ArgumentList '--serve' -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardError "$root/methods.log"
    $watch=[Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 400
        if($service.HasExited -or $watch.Elapsed.TotalSeconds -gt 40){throw 'Session failed to start'}
        $s=Get-LiteTestStatus
    } until ($s.ready)
    if($s.pid -ne $service.Id -or $s.busy -or $s.mobile -or $s.clients){throw 'Unexpected backend'}
    $ui=Start-Process -FilePath $bin -ArgumentList "codex://settings/plugins-settings" -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardError "$root/gui.log"
    $watch.Restart()
    do {
        Start-Sleep -Milliseconds 180
        if($ui.HasExited -or $watch.Elapsed.TotalSeconds -gt 40){throw 'No GUI'}
        $hwnd=[WindowSmoke]::Find($ui.Id)
    } until ($hwnd -ne 0)
    [void][WindowSmoke]::ShowWindowAsync($hwnd,4)
    do {
        Start-Sleep -Milliseconds 850
        $buttons=@(Get-LiteButtons)
        $choices=@($buttons |Where-Object {$_.Current.Name -match ' (必要時のみ起動|On demand)$' -and !$_.Current.IsOffscreen})
        if($watch.Elapsed.TotalSeconds -gt 100){throw "No visible mode picker among $($buttons.Count) buttons"}
    } until ($choices.Count)
    $first=$choices[0].Current.Name
    $title=$first -replace ' (必要時のみ起動|On demand)$',''
    $labels=if($first.EndsWith('必要時のみ起動')){@('必要時のみ起動','無効','常時有効')}else{@('On demand','Off','Always')}
    $key=$null
    $i=0
    foreach($mode in 'demand','off','always'){
        $button=@(Get-LiteButtons | Where-Object {$_.Current.Name -ceq "$title $($labels[$i])" -and !$_.Current.IsOffscreen})
        if($button.Count -ne 1 -or $button[0].Current.ProcessId -ne $ui.Id){throw 'Ambiguous control'}
        # GPUI exposes the buttons and their bounds, but not a UIA Invoke pattern.
        $r=$button[0].Current.BoundingRectangle
        if($r.IsEmpty -or $r.Width -lt 8 -or $r.Height -lt 8){throw 'Invalid button bounds'}
        $pt=[LitePoint]::FromScreen($hwnd,($r.X+$r.Width/2),($r.Y+$r.Height/2))
        foreach($msg in 0x200,0x201,0x202){
            if([WindowSmoke]::Find($ui.Id) -ne $hwnd -or ![WindowSmoke]::PostMessage($hwnd,$msg,[int]($msg -eq 0x201),$pt)){throw 'Button click failed'}
        }
        $watch.Restart()
        do {
            Start-Sleep -Milliseconds 250
            $values=Read-TestModes
            if(!$key){
                $changed=@($values.Keys|Where-Object {$values[$_] -ne $seed[$_]})
                if($changed.Count -eq 1){$key=$changed[0]}
            }
            if($watch.Elapsed.TotalSeconds -gt 6){throw "Did not persist $mode"}
        } until ($key -and $values[$key] -eq $mode)
        if($values.Count -ne 3 -or $values['firebase@openai-curated-remote'] -ne 'demand' -or $values['build-ios-apps@openai-curated-remote'] -ne 'off'){throw 'Other plugin changed'}
        Write-Host "Verified $mode, unrelated settings unchanged"
        $i++
    }
    if((Get-Content -Raw -LiteralPath "$root/methods.log") -match 'turn/start|turn/steer|config/value/write|config/batchWrite|plugin/install\b|plugin/uninstall'){throw 'Unexpected server mutation'}
} finally {
    if($ui -and !$ui.HasExited -and $hwnd -and [WindowSmoke]::Find($ui.Id) -eq $hwnd){
        [void][WindowSmoke]::PostMessage($hwnd,0x10,0,0)
        if(!$ui.WaitForExit(15000)){throw 'GUI did not close'}
    }
    if($service -and !$service.HasExited){
        Start-Sleep -Seconds 1
        $s=Get-LiteTestStatus
        if($s.pid -ne $service.Id -or $s.busy -or $s.clients -or $s.mobile){throw 'Unexpected session'}
        & $agent quit | Out-Null
        if(!$service.WaitForExit(15000)){throw 'Session did not close'}
    }
    if($initial -ne (Get-FileHash -LiteralPath "$env:CODEX_HOME/config.toml").Hash){throw 'Shared config changed'}
    Write-Host 'Shared config unchanged'
}
