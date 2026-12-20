# Browser integration smoke test. Uses only an explicit, completed fixture thread.
# The Codex installation and CODEX_HOME should be set to a signed-in test profile.
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Bin,
    [Parameter(Mandatory=$true)][guid]$ThreadId,
    [switch]$VerifyPixels
)
$ErrorActionPreference='Stop'
if(Get-Process -Name codex-lite-gui,codex-session,codex-gpui -ErrorAction SilentlyContinue){throw 'A session is already running.'}
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$agent=Join-Path (Split-Path $Bin) 'codex-session.exe'
$oldApp=$env:APPDATA
$root=Join-Path $env:TEMP ('lite-browser-test-'+[guid]::NewGuid().ToString('N').Substring(0,10))
$profileDir=Join-Path $root 'codex-gpui'
New-Item -ItemType Directory -Path $profileDir | Out-Null
@{route='Home';width=1280;height=820;theme='dark'}|ConvertTo-Json | Set-Content -LiteralPath "$profileDir\state.json" -Encoding utf8NoBOM
@{'lite-close'='backend'}|ConvertTo-Json | Set-Content -LiteralPath "$profileDir\host-settings.json" -Encoding utf8NoBOM

Add-Type -TypeDefinition @'
using System;
using System.Net;
using System.Net.Sockets;
using System.IO;
using System.Text;
using System.Threading;
using System.Runtime.InteropServices;
public static class TestPage {
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr key,IntPtr arg);
  [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int state);
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window, IntPtr dc);
  [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x,int y);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(long xy);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, int flags);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr z,int x,int y,int width,int height,int flags);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
  public static int PageSamples(IntPtr h) {
    int matched=0;
    EnumChildWindows(h,(w,p)=>{if(IsWindowVisible(w)) {
      var cls=new StringBuilder(256);GetClassName(w,cls,256);Rect r;GetWindowRect(w,out r);
      if (cls.ToString()=="WRY_WEBVIEW") {
        var dc=GetDC(IntPtr.Zero);
        try{for(int x=1;x<5;x++) for(int y=1;y<5;y++){
          int xx=r.x+x*(r.r-r.x)/5, yy=r.y+y*(r.b-r.y)/5;
          if(GetAncestor(WindowFromPoint(((long)yy<<32)|(uint)xx),2)!=h)continue;
          uint c=GetPixel(dc, xx,yy);
          if (Math.Abs((int)(c&255)-16)<5 && Math.Abs((int)(c>>8&255)-47)<5 && Math.Abs((int)(c>>16&255)-88)<5) matched++;
        }}finally{ReleaseDC(IntPtr.Zero,dc);}
      }
    }return true;},IntPtr.Zero);
    return matched;
  }
  static TcpListener listener;
  public static volatile int hits, ready;
  public static int Start(){
    listener=new TcpListener(IPAddress.Loopback,0);
    listener.Start();
    var t = new Thread(()=>{
      try{
        while(true) {
          using(var s=listener.AcceptTcpClient()) {
            s.ReceiveTimeout=6000;
            var stream=s.GetStream();
            var reader=new StreamReader(stream);
            var req=reader.ReadLine();
            if(req==null)continue;
            while(!String.IsNullOrEmpty(reader.ReadLine())) {}
            if(req.StartsWith("GET /demo ")) hits++;
            if(req.StartsWith("GET /loaded ")) ready++;
            var body=Encoding.UTF8.GetBytes("<!doctype html><meta charset=utf-8><title>Lite WebView2 Test</title><body style='font:20px sans-serif;background:#102f58;color:white;padding:3em'>Codex Lite<br>ブラウザー表示テスト<br><a style='color:white' href='/more'>次へ</a><script>if(location.pathname=='/demo')fetch('/loaded')</script>");
            var head=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: "+body.Length+"\r\n\r\n");
            stream.Write(head,0,head.Length);stream.Write(body,0,body.Length);
          }
        }
      }catch(Exception){}
    });
    t.IsBackground=true;t.Start();return ((IPEndPoint)listener.LocalEndpoint).Port;
  }
  public static void End(){listener.Stop();}
  delegate bool Callback(IntPtr h,IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(Callback fn,IntPtr p);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w,out int pid);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr w,StringBuilder s,int n);
  public static IntPtr Find(int pid){
    IntPtr main=IntPtr.Zero;
    EnumWindows((w,p)=>{
      int owner;GetWindowThreadProcessId(w,out owner);
      if(owner!=pid)return true;
      var title=new StringBuilder(512);
      GetWindowText(w,title,title.Capacity);
      if(!title.ToString().Contains("Codex"))return true;
      main=w;return false;
    },IntPtr.Zero);
    return main;
  }
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h,Callback fn,IntPtr p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr h,StringBuilder s,int n);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr w, out Rect r);
  struct Rect {public int x,y,r,b;}
  public static string Children(IntPtr h) {
    var log=new StringBuilder();
    EnumChildWindows(h,(w,p)=>{if(IsWindowVisible(w)) {
      var cls=new StringBuilder(256);GetClassName(w,cls,256);Rect r;GetWindowRect(w,out r);
      log.AppendFormat("{0} {1}x{2}, ",cls,r.r-r.x,r.b-r.y);
    }return true;},IntPtr.Zero);
    return log.ToString();
  }
}
'@

$proc=$null
$first=$null
try {
    $env:APPDATA=$root
    $port=[TestPage]::Start()
    $proc=Start-Process -FilePath $Bin -ArgumentList "codex://threads/$ThreadId" -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardError "$root\ui.log"
    for($i=0;$i -lt 160;$i++){
        Start-Sleep -Milliseconds 125
        $proc.Refresh()
        if($proc.HasExited){throw 'Unexpected exit while opening the test thread.'}
        $hwnd=[TestPage]::Find($proc.Id)
        if($hwnd -ne 0){break}
    }
    if($hwnd -eq 0){throw 'Expected the test window.'}
    [void][TestPage]::ShowWindowAsync($hwnd,4)
    Start-Sleep -Seconds 7
    $status=& $agent status | ConvertFrom-Json
    $first=$status.pid
    if(!$status.ready -or $status.clients -ne 1 -or $status.busy){throw 'Session was not idle and ready.'}
    if(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($proc.Id) AND Name='msedgewebview2.exe'"){
        throw 'WebView2 was loaded for a plain chat.'
    }
    Write-Host 'PASS cold thread launch without WebView2'
    $next=Start-Process -FilePath $Bin -ArgumentList "http://127.0.0.1:$port/demo" -WorkingDirectory $root -PassThru -WindowStyle Hidden
    if(!$next.WaitForExit(5000)){throw 'Second launch was not forwarded.'}
    for($i=0;$i -lt 150;$i++){
        Start-Sleep -Milliseconds 200
        if($proc.HasExited){throw 'Unexpected exit during navigation.'}
        $children=[TestPage]::Children($hwnd)
        if([TestPage]::ready -and $children -match 'Chrome_WidgetWin|WebView'){break}
    }
    if(![TestPage]::hits -or ![TestPage]::ready -or $children -notmatch 'Chrome_WidgetWin|WebView'){
        throw "No WebView2 document. Requests $([TestPage]::hits), script $([TestPage]::ready), children $children"
    }
    Write-Host "PASS browser navigation, JavaScript and visible child window. $children"
    # Optional interactive assertion. DirectComposition can cover a visible
    # WebView2 even after its scripts run. Only sample the test page's pixels.
    if($VerifyPixels) {
        $previous=[TestPage]::SetThreadDpiAwarenessContext(-4)
        try {
            [void][TestPage]::SetWindowPos($hwnd,-1,0,0,0,0,19)
            for($i=0;$i -lt 20;$i++){
                Start-Sleep -Milliseconds 250
                $visible=[TestPage]::PageSamples($hwnd)
                if($visible -ge 8){break}
            }
            if($visible -lt 8){throw "Expected the test page background on screen, matched $visible/16."}
            Write-Host "PASS browser page visible on screen, matched $visible/16."
        }finally{
            [void][TestPage]::SetWindowPos($hwnd,-2,0,0,0,0,19)
            [void][TestPage]::SetThreadDpiAwarenessContext($previous)
        }
    }
}finally{
    [TestPage]::End()
    if($proc -and !$proc.HasExited -and $proc.Path -eq $Bin){
        if($hwnd -ne 0){[void][TestPage]::PostMessage($hwnd,0x10,0,0)}
        if(!$proc.WaitForExit(10000)){ $proc.Kill(); $proc.WaitForExit() }
    }
    try {
        $status=& $agent status | ConvertFrom-Json
        if($first -and $status.pid -eq $first -and !$status.busy -and !$status.clients){& $agent quit | Out-Null}
    }finally{
        $env:APPDATA=$oldApp
    }
    Write-Host "Test profile $root"
}
