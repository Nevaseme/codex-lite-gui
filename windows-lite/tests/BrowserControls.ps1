# Link to the release artifacts already tested by the app, with no headless test feature.
[CmdletBinding()]
param([switch]$BuildOnly, [switch]$TestSave)
$ErrorActionPreference = 'Stop'
$workspace = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$target = Join-Path $workspace 'target\x86_64-pc-windows-msvc\release'
$deps = Join-Path $target deps
$file = Join-Path $workspace 'target\browser-probe.exe'
$flags = @('--edition=2024', '--target', 'x86_64-pc-windows-msvc', '-L', "dependency=$deps", '-L', "dependency=$workspace\target\release\deps")
foreach($library in 'gpui','gpui_platform','theme','ui') {
    $f = Get-ChildItem -LiteralPath $deps -Filter "lib$library-*.rlib" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if(!$f){ throw 'Build the release app first.' }
    $flags += @('--extern', "$library=$($f.FullName)")
}
foreach($dir in (Get-ChildItem -Path "$target\build\*\out" -Directory)) {
    if (Get-ChildItem $dir.FullName -Filter '*.lib') { $flags += @('-L',"native=$($dir.FullName)") }
}
& rustc @flags (Join-Path $PSScriptRoot 'native\browser_probe.rs') -o $file
if ($LASTEXITCODE) {throw 'Cannot build browser probe.'}
if ($BuildOnly) {return}
$test = New-Item -Type Directory -Path (Join-Path $env:TEMP ('lite-probe-'+[guid]::NewGuid().ToString('N').Substring(0,10)))
$old = $env:LOCALAPPDATA
$previousFolder = $env:LITE_PROBE_DOWNLOAD_DIR
try {
    $env:LOCALAPPDATA = $test.FullName
    $env:LITE_PROBE_DOWNLOAD_DIR = $null
    $profile = New-Item -ItemType Directory -Force -Path "$test\CodexLite\WebView2\EBWebView\Default"
    $out = New-Item -ItemType Directory -Path "$test\Downloads"
    if($TestSave){ $env:LITE_PROBE_DOWNLOAD_DIR = $out.FullName }
    @{download=@{default_directory=$out.FullName;prompt_for_download=$false}} | ConvertTo-Json | Set-Content "$profile\Preferences" -Encoding utf8NoBOM
    $proc = Start-Process -FilePath $file -WorkingDirectory $test.FullName -WindowStyle Hidden -PassThru -RedirectStandardOutput "$test\results.log" -RedirectStandardError "$test\browser.log"
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public class BrowserProbeWindow {
    delegate bool Handler(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(Handler fn, IntPtr l);
    [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h,out int pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,System.Text.StringBuilder s,int length);
    [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr h,int how);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect rect);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int x,y,r,b; }
    public static bool Show(int pid){
        bool ok=false;
        EnumWindows((h,l)=>{
            int owner;
            GetWindowThreadProcessId(h,out owner);
            Rect r;
            if(owner!=pid) return true;
            // A console host can be created before the GPUI window. Never show it.
            var cls=new System.Text.StringBuilder(128);
            GetClassName(h,cls,cls.Capacity);
            if(cls.ToString()=="Zed::Window" && GetWindowRect(h,out r) && r.r-r.x>250 && r.b-r.y>200){
                ShowWindowAsync(h,4);
                ok=true;
            }
            return !ok;
        },IntPtr.Zero);
        return ok;
    }
}
'@
    for($i=0;$i -lt 55 -and !$proc.HasExited;$i++){
        if([BrowserProbeWindow]::Show($proc.Id)){break}
        Start-Sleep -Milliseconds 120
    }
    if(!$proc.WaitForExit(70000)) {throw "Browser probe timed out in $test"}
    Get-Content "$test\results.log"
    if($proc.ExitCode -or !(Select-String -Path "$test\results.log" -Pattern 'PASS all WebView2 checks' -Quiet)){
        Get-Content "$test\browser.log" -TotalCount 8
        throw "WebView2 regression in $test"
    }
    if(!$TestSave -and (Get-ChildItem -LiteralPath $out.FullName -Force)){
        throw "A blocked download wrote to the test directory."
    }
}finally{ $env:LOCALAPPDATA = $old; $env:LITE_PROBE_DOWNLOAD_DIR = $previousFolder }
