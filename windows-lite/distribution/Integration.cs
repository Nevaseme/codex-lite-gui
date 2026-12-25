using System;
using System.IO;
using System.Linq;
using System.Diagnostics;
using Microsoft.Win32;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

internal static class Integration {
#if TEST
    internal static readonly string Home=Path.Combine(Environment.GetEnvironmentVariable("LITE_QA_INSTALL"),"試験 アプリ");
    internal static readonly string Menu=Path.Combine(Environment.GetEnvironmentVariable("LITE_QA_INSTALL"),"スタート メニュー");
    internal static readonly string Entry=@"Software\CodexLiteTest\"+Path.GetFileName(Environment.GetEnvironmentVariable("LITE_QA_INSTALL"));
#else
    internal static readonly string Home=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Programs","Codex Lite");
    internal static readonly string Menu=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs),"Codex Lite");
    internal const string Entry=@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Nevaseme.CodexLite";
#endif
    static readonly string[] Links={"Codex Lite.lnk","Codex Lite の管理.lnk"};
    internal static bool Installed(string root) {
        return String.Equals(root,Home,StringComparison.OrdinalIgnoreCase) &&
            File.Exists(Path.Combine(root,"installed"));
    }
    // WScript.Shell can convert the shortcut path through the local code page.
    // Use the wide Shell Link interface and IPersistFile for both save and readback.
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    class ShellLink {}
    [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellLinkW {
        void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path,int size,IntPtr findData,uint flags);
        void GetIDList(out IntPtr pidl);
        void SetIDList(IntPtr pidl);
        void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder text,int size);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string text);
        void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path,int size);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string path);
        void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder text,int size);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string text);
        void GetHotkey(out short key);
        void SetHotkey(short key);
        void GetShowCmd(out int cmd);
        void SetShowCmd(int cmd);
        void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path,int size,out int index);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string path,int index);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string path,uint reserved);
        void Resolve(IntPtr hwnd,uint flags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string path);
    }
    internal static void CheckLink(string path,string target,string arguments) {
        var link=(IShellLinkW)new ShellLink();
        try {
            ((IPersistFile)link).Load(path,0);
            var actual=new StringBuilder(32768);
            var args=new StringBuilder(1024);
            link.GetPath(actual,actual.Capacity,IntPtr.Zero,4);
            link.GetArguments(args,args.Capacity);
            Package.Require(String.Equals(actual.ToString(),target,StringComparison.OrdinalIgnoreCase) &&
                args.ToString()==arguments,"ショートカットの検証に失敗しました。");
        } finally { Marshal.FinalReleaseComObject(link); }
    }
    static void Shortcuts() {
        Directory.CreateDirectory(Menu);
        Package.Plain(Menu);
        foreach(var name in Links) {
            string path=Path.Combine(Menu,name);
            string target=Path.Combine(Home,Package.Launcher);
            string args=name==Links[0] ? "" : "--manage";
            if(File.Exists(path))Package.Plain(path);
            var link=(IShellLinkW)new ShellLink();
            try {
                link.SetPath(target);
                link.SetArguments(args);
                link.SetWorkingDirectory(Home);
                ((IPersistFile)link).Save(path,true);
            } finally { Marshal.FinalReleaseComObject(link); }
            CheckLink(path,target,args);
        }
    }
    internal static void Refresh(string root) {
        if(!Installed(root)) return;
        string version=Boot.State(root)[0];
        using(var key=Registry.CurrentUser.CreateSubKey(Entry)) {
            key.SetValue("DisplayName","Codex Lite");
            key.SetValue("Publisher","Nevaseme");
            key.SetValue("DisplayVersion",version);
            key.SetValue("InstallLocation",root);
            key.SetValue("DisplayIcon",Path.Combine(root,Package.Launcher));
            key.SetValue("URLInfoAbout",Feed.Releases);
            key.SetValue("UninstallString","\""+Path.Combine(root,Package.Launcher)+"\" --uninstall");
            key.SetValue("NoModify",1,RegistryValueKind.DWord);
            key.SetValue("NoRepair",1,RegistryValueKind.DWord);
        }
    }
    internal static void Setup(Stream bundle,string version,string digest,bool auto) {
        Package.Require(Environment.Is64BitOperatingSystem,"Windows x64 が必要です。");
        bool fresh=!Directory.Exists(Home);
        if(fresh){
            Package.Require(!Directory.Exists(Menu),"スタートメニューに同名のフォルダーがあります。");
            using (var key=Registry.CurrentUser.OpenSubKey(Entry)) Package.Require(key==null,"既存の登録を確認してください。");
        } else {
            Package.Require(Installed(Home),"同名のフォルダーがすでにあります。内容は変更していません。");
        }
        var dir=fresh ? Home+".setup-"+Guid.NewGuid().ToString("N") : Home;
        if(fresh) Directory.CreateDirectory(dir);
        try {
            using(Package.Lock(dir)) {
                if(fresh || Boot.State(dir)[0]!=version) Package.Install(dir,version,bundle,digest,fresh);
                else Package.Verify(Boot.Folder(dir,version),version);
                Package.Write(Path.Combine(dir,"installed"),"Codex Lite");
                if(auto) Package.Write(Path.Combine(dir,"auto"),"1");
                else File.Delete(Path.Combine(dir,"auto"));
            }
            if(fresh) Directory.Move(dir,Home);
        } finally {
            if(fresh && Directory.Exists(dir)) RemoveTree(dir);
        }
        try {
            Shortcuts();
            Refresh(Home);
        } catch {
            if(fresh) {
                if(Directory.Exists(Menu)){
                    Package.Plain(Menu);
                    foreach(var item in Links)File.Delete(Path.Combine(Menu,item));
                    Empty(Menu);
                }
                Registry.CurrentUser.DeleteSubKey(Entry,false);
                RemoveTree(Home);
            }
            throw;
        }
        using(Package.Lock(Home)) Package.Prune(Home);
    }
    // Never recurse through user data or remove anything outside the product file list.
    static void Empty(string dir) {
        if(Directory.Exists(dir) && !Directory.EnumerateFileSystemEntries(dir).Any()) Directory.Delete(dir);
    }
    static void RemoveTree(string root) {
        Package.Plain(root);
        string versions=Path.Combine(root,"versions");
        if(Directory.Exists(versions)){
            Package.Plain(versions);
            foreach(var dir in Directory.GetDirectories(versions)){
                if (!Boot.Valid(Path.GetFileName(dir))) continue;
                Package.Plain(dir);
                foreach(var file in Package.Files.Concat(new[]{Package.Manifest}))
                    File.Delete(Path.Combine(dir,file));
                Empty(dir);
            }
            Empty(versions);
        }
        foreach(var file in new[]{Package.Launcher,"active.txt","installed","auto"})
            File.Delete(Path.Combine(root,file));
        Empty(root);
    }
    internal static void StartRemoval(string root) {
        Package.Require(Installed(root),"インストール先が一致しません。");
        string copy=Path.Combine(Path.GetTempPath(),"CodexLite-remove-"+Guid.NewGuid().ToString("N")+".exe");
        File.Copy(Assembly.GetExecutingAssembly().Location,copy,false);
        Boot.Start(Path.GetDirectoryName(copy),Path.GetFileName(copy),"--remove "+Process.GetCurrentProcess().Id);
    }
    internal static void Uninstall(int parent) {
        try {
            using(var proc=Process.GetProcessById(parent)) {
                Package.Require(proc.ProcessName=="LiteMaintenance" && proc.WaitForExit(12000),"管理画面を閉じてください。");
            }
        } catch(ArgumentException) { }
        Package.Require(Installed(Home),"管理対象のインストール先が見つかりません。");
        using(Package.Lock(Home)) {
            Package.Require(!File.Exists(Path.Combine(Home,"startup.lock")),"更新の確認が終わってからお試しください。");
            foreach(var dir in Directory.GetDirectories(Path.Combine(Home,"versions"))) {
                if(!Boot.Valid(Path.GetFileName(dir))) continue;
                Package.Plain(dir);
                Package.Require(!Boot.Running(dir),"バックエンドを含め、Codex Lite を完全終了してからお試しください。");
                foreach(string filename in Package.Files.Concat(new[]{Package.Manifest})) {
                    string file=Path.Combine(dir,filename);
                    if (File.Exists(file)) {
                        Package.Plain(file);
                        using(File.Open(file,FileMode.Open,FileAccess.Read,FileShare.None)) {}
                    }
                }
            }
            using(File.Open(Path.Combine(Home,Package.Launcher),FileMode.Open,FileAccess.Read,FileShare.None)) {}
            if(Directory.Exists(Menu)){
                Package.Plain(Menu);
                foreach(var link in Links) File.Delete(Path.Combine(Menu,link));
                Empty(Menu);
            }
            RemoveTree(Home);
            Registry.CurrentUser.DeleteSubKey(Entry,false);
        }
        Empty(Home);
    }
}
