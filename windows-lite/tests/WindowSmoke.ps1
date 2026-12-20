Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WindowSmoke {
 delegate bool Walk(IntPtr h,IntPtr state);
 [DllImport("user32.dll")] static extern bool EnumWindows(Walk f, IntPtr data);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int id);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,System.Text.StringBuilder buf,int size);
 [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int state);
 [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h,IntPtr z,int x,int y,int width,int height,int flags);
 // Show our own test window at HWND_BOTTOM, preserving size, position and focus.
 public static bool ShowBehind(IntPtr h) => SetWindowPos(h,(IntPtr)1,0,0,0,0,0x0053);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,System.Text.StringBuilder buf,int size);
 // The default terminal may be hosted by an existing process. Observe newly
 // visible windows, not process counts. Never read or close terminal contents.
 static System.Collections.Generic.HashSet<IntPtr> TerminalWindows() {
   var result=new System.Collections.Generic.HashSet<IntPtr>();
   var name=new System.Text.StringBuilder(128);
   EnumWindows((h,_)=>{
     if(IsWindowVisible(h) && GetClassName(h,name,name.Capacity)>0) {
       var cls=name.ToString();
       if(cls=="CASCADIA_HOSTING_WINDOW_CLASS" || cls=="ConsoleWindowClass") result.Add(h);
     }
     return true;
   },IntPtr.Zero);
   return result;
 }
 public static System.Threading.Tasks.Task<bool> WatchTerminals(System.Threading.CancellationToken stop) {
   var initial=TerminalWindows();
   return System.Threading.Tasks.Task.Run(()=>{
     do {
       if(!TerminalWindows().IsSubsetOf(initial)) return true;
     } while(!stop.WaitHandle.WaitOne(20));
     return false;
   });
 }
 public static IntPtr Find(int process) {
   IntPtr result=IntPtr.Zero;
   EnumWindows((h,_)=>{
     int id; GetWindowThreadProcessId(h,out id);
     if(id!=process) return true;
     var name=new System.Text.StringBuilder(512);
     GetWindowText(h,name,512);
     if(name.ToString().Contains("Codex")){ result=h;return false; }
     return true;
   },IntPtr.Zero);
   return result;
 }
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr w,uint msg,IntPtr key,IntPtr arg);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
}
'@
