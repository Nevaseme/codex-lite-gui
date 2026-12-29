# Invoked by BackendTray.ps1 only. No global keyboard or mouse input.
param([Parameter(Mandatory)][IntPtr]$Window,[Parameter(Mandatory)][Diagnostics.Process]$Session,[Parameter(Mandatory)][string]$Build)
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class TrayMenuProbe {
 delegate bool Walk(IntPtr h, IntPtr data);
 [DllImport("user32.dll")] static extern bool EnumThreadWindows(uint t,Walk w,IntPtr ctx);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out int pid);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder c,int size);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetMenuString(IntPtr h,int item,StringBuilder c,int max,uint flags);
 [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint flags,uint timeout,out IntPtr result);
 public static IntPtr Find(IntPtr owner,int pid,string cls){
   int id; uint t=GetWindowThreadProcessId(owner,out id);
   if(id!=pid || t==0)throw new InvalidOperationException("Wrong owner");
   IntPtr found=IntPtr.Zero;
   EnumThreadWindows(t,(h,d)=>{
     var name=new StringBuilder(64);GetClassName(h,name,64);
     if(name.ToString()==cls){found=h;return false;}
     return true;
   },IntPtr.Zero);
   return found;
 }
 public static string Label(IntPtr popup,int item) {
   IntPtr menu;
   if(SendMessageTimeout(popup,0x1e1,IntPtr.Zero,IntPtr.Zero,2,300,out menu)==IntPtr.Zero)return "";
   var text=new StringBuilder(128);GetMenuString(menu,item,text,128,0);return text.ToString();
 }
}
'@
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
function Find-TrayPopup([string]$Class){
    for($i=0;$i -lt 50;$i++){
        $h=[TrayMenuProbe]::Find($Window,$Session.Id,$Class)
        if($h -ne [IntPtr]::Zero){return $h}
        Start-Sleep -Milliseconds 80
    }
    throw "No $Class window on tray's own thread"
}
function Invoke-TrayChoice([int]$Id,[string]$Label){
    if(![WindowSmoke]::PostMessage($Window,(0x8000+220),0xCEB,0x205)){throw 'Menu callback failed'}
    $popup=Find-TrayPopup '#32768'
    Start-Sleep -Milliseconds 120
    $title=[TrayMenuProbe]::Label($popup,$Id)
    if($title -notmatch $Label -or $title -notmatch '&([A-Z])'){throw "Missing menu item $Id $title"}
    # Use the popup's own accelerator without touching the system cursor.
    $key=[int][char]$Matches[1].ToLowerInvariant()
    if(![WindowSmoke]::PostMessage($popup,0x102,$key,1)){throw "Popup accelerator failed"}
    Start-Sleep -Milliseconds 100
}
function Test-TrayDialog([string]$Pattern){
    $dialog=Find-TrayPopup '#32770'
    try{
        $ui=[Windows.Automation.AutomationElement]::FromHandle($dialog)
        $text=($ui.FindAll([Windows.Automation.TreeScope]::Children,[Windows.Automation.Condition]::TrueCondition)|ForEach-Object {$_.Current.Name}) -join ' '
        if($text -notmatch $Pattern){throw "Unexpected dialog $text"}
        Write-Host "PASS $Pattern"
    }finally{
        $null=[WindowSmoke]::PostMessage($dialog,0x10,0,0)
        Start-Sleep -Milliseconds 180
    }
}
$packaged=Test-Path -LiteralPath "$Build/LiteMaintenance.exe"
Invoke-TrayChoice 2 '実行中 0件'
Test-TrayDialog '待機中'
Invoke-TrayChoice 3 'スマートフォン'
Test-TrayDialog 'オフ'
$marker=Join-Path $env:CODEX_HOME 'tray-state'
$agent=Join-Path $Build 'codex-session.exe'
try{
    [IO.File]::WriteAllText($marker,'busy')
    $null=& $agent remote-status
    $s=& $agent status|ConvertFrom-Json
    if(!$s.busy -or $s.running -ne 1 -or $s.pending -ne 1){throw 'Missing simulated turn and approval'}
    Invoke-TrayChoice 2 '実行中 1件　確認待ち 1件'
    Test-TrayDialog '12345678'
    Invoke-TrayChoice 5 '完全終了'
    Test-TrayDialog '確認待ち'
    if($Session.HasExited){throw 'Busy session was stopped'}
}finally{
    [IO.File]::WriteAllText($marker,'done')
    $null=& $agent remote-status
}
[IO.File]::WriteAllText($marker,'remote')
Invoke-TrayChoice 3 'スマートフォン'
Test-TrayDialog '接続中'
Invoke-TrayChoice 5 '完全終了'
$dialog=Find-TrayPopup '#32770'
if(![WindowSmoke]::PostMessage($dialog,0x111,7,0)){throw 'Could not refuse remote disconnect'}
Start-Sleep -Milliseconds 250
if($Session.HasExited){throw 'Remote session was stopped after No'}
Write-Host 'PASS protected busy session and remote cancellation'
[IO.File]::WriteAllText($marker,'disabled')
if($packaged){
    Invoke-TrayChoice 4 '更新を確認'
    try{
        for($i=0;$i -lt 80;$i++){
            $mgr=Get-Process -Name LiteMaintenance -ErrorAction SilentlyContinue|Where-Object Path -eq "$Build\LiteMaintenance.exe"
            if($mgr -and $mgr.MainWindowHandle -ne [IntPtr]::Zero){break}
            Start-Sleep -Milliseconds 100
        }
        if(!$mgr -or $mgr.MainWindowHandle -eq [IntPtr]::Zero){throw 'No update window'}
        $child=Get-CimInstance Win32_Process -Filter "ProcessId=$($mgr.Id)"
        if($child.ParentProcessId -ne $Session.Id -or $child.CommandLine -notmatch '--tray-update'){throw 'Not launched from tray'}
        for($i=0;$i -lt 100;$i++){
            $ui=[Windows.Automation.AutomationElement]::FromHandle($mgr.MainWindowHandle)
            $text=($ui.FindAll([Windows.Automation.TreeScope]::Children,[Windows.Automation.Condition]::TrueCondition)|ForEach-Object {$_.Current.Name}) -join ' '
            if($text -match '新しい安定版はありません|新しい安定版があります'){break}
            Start-Sleep -Milliseconds 150
        }
        if($text -notmatch '新しい安定版はありません|新しい安定版があります'){throw "Update lookup did not complete $text"}
        Write-Host 'PASS update manager and read-only release lookup'
    }finally{
        if($child -and $child.ParentProcessId -eq $Session.Id -and !$mgr.HasExited){
            $null=$mgr.CloseMainWindow()
            $null=$mgr.WaitForExit(3000)
        }
    }
}
Invoke-TrayChoice 5 '完全終了'
if(!$Session.WaitForExit(5000)){throw 'Tray quit did not stop the idle session'}
Write-Host 'PASS normal quit from notification area'
