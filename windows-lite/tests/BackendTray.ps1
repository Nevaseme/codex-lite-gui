# Run in a fresh PowerShell 7 process. The fixture answers locally and never calls a model.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Build,[Parameter(Mandatory)][string]$Fixture,
    [switch]$Baseline,[switch]$Restore,[switch]$Menu,[int]$Seconds=3)
$ErrorActionPreference='Stop'
$dir=(Get-Item -LiteralPath $Build).FullName
$agent=(Get-Item -LiteralPath "$dir/codex-session.exe").FullName
$gui=(Get-Item -LiteralPath "$dir/codex-lite-gui.exe").FullName
if(Get-Process -Name codex-lite-gui -ErrorAction SilentlyContinue | Where-Object Path -eq $gui){throw 'Test build already open'}
$root=(New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('lttray-'+[guid]::NewGuid().ToString('N').Substring(0,8)))).FullName
Write-Host $root
$env:CODEX_HOME=(New-Item -ItemType Directory -Path "$root/home").FullName
$env:APPDATA=(New-Item -ItemType Directory -Path "$root/app").FullName
$env:LOCALAPPDATA=(New-Item -ItemType Directory -Path "$root/local").FullName
$env:CODEX_GPUI_CWD=$root
$env:CODEX_BIN=(Get-Item -LiteralPath $Fixture).FullName
$env:LITE_TRAY_TEST='1'
$env:CODEX_LITE_TRACE_METHODS='1'
. "$PSScriptRoot/WindowSmoke.ps1"
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class BackendIcon {
  [StructLayout(LayoutKind.Sequential)] struct Icon { public uint size; public IntPtr window; public uint id; public Guid guid; }
  [StructLayout(LayoutKind.Sequential)] struct Rect { public int l,t,r,b; }
  [DllImport("shell32.dll")] static extern int Shell_NotifyIconGetRect(ref Icon icon,out Rect area);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern uint RegisterWindowMessage(string label);
  public static bool Exists(IntPtr window) {
    Icon i=new Icon {size=(uint)Marshal.SizeOf(typeof(Icon)),window=window,id=0xCEB};
    Rect r; return window!=IntPtr.Zero && Shell_NotifyIconGetRect(ref i,out r)>=0;
  }
  [StructLayout(LayoutKind.Sequential)] struct Counters {
    public uint cb, faults;
    public UIntPtr peakWS, ws, peakPaged, paged, peakNonPaged, nonPaged, page, peakPage, priv, privateWS;
    public ulong shared;
  }
  [DllImport("psapi.dll")] static extern bool GetProcessMemoryInfo(IntPtr proc,ref Counters data,uint len);
  public static ulong PrivateWS(IntPtr proc) {
    var c=new Counters();c.cb=(uint)Marshal.SizeOf(typeof(Counters));
    return GetProcessMemoryInfo(proc,ref c,c.cb)?c.privateWS.ToUInt64():0;
  }
}
'@
function Read-TraySession {& $agent status 2>$null |ConvertFrom-Json}
function Wait-TrayWindow($process){
    for($i=0;$i -lt 160;$i++){
        if($process.HasExited){throw 'Test window exited early'}
        $h=[WindowSmoke]::Find($process.Id)
        if($h -ne [IntPtr]::Zero -and (Read-TraySession).clients -eq 1){return $h}
        Start-Sleep -Milliseconds 100
    }
    throw 'GUI did not attach'
}
function Close-TrayWindow($process){
    $handle=Wait-TrayWindow $process
    Start-Sleep -Milliseconds 750
    if(![WindowSmoke]::PostMessage($handle,0x10,0,0) -or !$process.WaitForExit(12000)){throw 'GUI did not exit'}
    Start-Sleep -Milliseconds 800
    $s=Read-TraySession
    if(!$s.ok -or !$s.ready -or $s.pid -ne $session.Id -or $s.clients -or $s.busy){throw "Incorrect session after closing GUI $s"}
    if(!$Baseline -and !$s.tray){throw 'Missing tray owner'}
}
$session=$null
$ui=$null
try{
    $session=Start-Process -FilePath $agent -ArgumentList '--serve' -PassThru -WindowStyle Hidden -WorkingDirectory $root -RedirectStandardError "$root/methods.log"
    for($i=0;$i -lt 60;$i++){
        Start-Sleep -Milliseconds 100
        if($session.HasExited){throw 'Backend exited early'}
        $s=Read-TraySession
        if($s.ready -and $s.pid -eq $session.Id){break}
    }
    if(!$s.ready -or $s.pid -ne $session.Id -or $s.tray){throw 'Unexpected initial session'}
    if($session.Modules.ModuleName -contains 'shell32.dll'){throw 'Shell loaded before the GUI closed'}
    $ui=Start-Process -FilePath $gui -PassThru -WindowStyle Hidden -WorkingDirectory $root -RedirectStandardError "$root/ui.log"
    Close-TrayWindow $ui
    $icon=[WindowSmoke]::Find($session.Id)
    if(!$Baseline -and ![BackendIcon]::Exists($icon)){throw "Shell icon not found $icon"}
    $session.Refresh()
    $cpu=$session.TotalProcessorTime
    $rss=[BackendIcon]::PrivateWS($session.Handle)
    $ram=$session.PrivateMemorySize64
    $trace=(Get-Item -LiteralPath "$root/methods.log").Length
    Start-Sleep -Seconds $Seconds
    $session.Refresh()
    $ms=($session.TotalProcessorTime-$cpu).TotalMilliseconds
    $delta=(Get-Item -LiteralPath "$root/methods.log").Length-$trace
    Write-Host "session=$($session.Id) privateWS=$rss privateBytes=$ram idleMs=$ms seconds=$Seconds traceBytes=$delta"
    if(!$Baseline){
        if(![WindowSmoke]::PostMessage($icon,[BackendIcon]::RegisterWindowMessage('TaskbarCreated'),0,0)){throw 'Could not signal taskbar restart'}
        Start-Sleep -Milliseconds 450
        if(![BackendIcon]::Exists($icon)){throw 'No icon after TaskbarCreated'}
        $phone=& $agent remote-status |ConvertFrom-Json
        if($phone.remoteControl -ne 'disabled' -or ![BackendIcon]::Exists($icon)){throw 'Status probe changed tray ownership'}
        Write-Host 'PASS actual shell icon, Explorer restore message, local remote-status'
        if($Restore){
            if(![WindowSmoke]::PostMessage($icon,(0x8000+220),0xCEB,0x202)){throw 'Restore failed'}
            for($i=0;$i -lt 95;$i++){
                Start-Sleep -Milliseconds 110
                $child=Get-Process -Name codex-lite-gui -ErrorAction SilentlyContinue | Where-Object Path -eq $gui
                if($child){break}
            }
            if(@($child).Count -ne 1){throw 'Expected one restored UI'}
            $parent=Get-CimInstance -ClassName Win32_Process -Filter "ProcessId=$($child.Id)"
            if($parent.ParentProcessId -ne $session.Id){throw 'Unexpected parent'}
            $ui=$child
            $null=Wait-TrayWindow $ui
            if([BackendIcon]::Exists($icon) -or (Read-TraySession).tray){throw 'Duplicate tray icon'}
            Close-TrayWindow $ui
            $icon=[WindowSmoke]::Find($session.Id)
            if(![BackendIcon]::Exists($icon)){throw 'Icon missing after second close'}
            Write-Host 'PASS reopen, same backend, no duplicate, second close'
        }
        if($Menu){ & "$PSScriptRoot/TrayMenu.ps1" -Window $icon -Session $session -Build $dir }
    }
    Write-Host 'PASS session tray check'
}finally{
    if($ui -and !$ui.HasExited -and $ui.Path -eq $gui){
        $handle=[WindowSmoke]::Find($ui.Id)
        if($handle -ne [IntPtr]::Zero){$null=[WindowSmoke]::PostMessage($handle,0x10,0,0);$null=$ui.WaitForExit(4000)}
    }
    if($session -and !$session.HasExited){
        # A failed restore test can leave the new window open. Only clean up a
        # verified child of this disposable broker and this exact build.
        foreach($child in (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($session.Id) AND Name='codex-lite-gui.exe'")){
            $proc=Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
            if($proc -and $proc.Path -eq $gui){
                $handle=[WindowSmoke]::Find($proc.Id)
                if($handle -ne [IntPtr]::Zero){$null=[WindowSmoke]::PostMessage($handle,0x10,0,0);$null=$proc.WaitForExit(4500)}
            }
        }
        $s=Read-TraySession
        if($s.pid -eq $session.Id -and !$s.busy -and !$s.clients){
            $null=& $agent quit
            if(!$session.WaitForExit(5000)){throw 'Backend failed to exit'}
        }
    }
}
