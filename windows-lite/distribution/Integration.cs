using System;
using System.IO;
using System.Linq;
using System.Diagnostics;
using Microsoft.Win32;
using System.Reflection;

internal static class Integration {
#if TEST
    internal static readonly string Home=Path.Combine(Environment.GetEnvironmentVariable("LITE_QA_INSTALL"),"program");
    internal static readonly string Menu=Path.Combine(Environment.GetEnvironmentVariable("LITE_QA_INSTALL"),"menu");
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
    static void Shortcuts() {
        Directory.CreateDirectory(Menu);
        Package.Plain(Menu);
        dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell",true));
        foreach(var name in Links) {
            string path=Path.Combine(Menu,name);
            dynamic shortcut=shell.CreateShortcut(path);
            shortcut.TargetPath=Path.Combine(Home,Package.Launcher);
            shortcut.Arguments=name==Links[0] ? "" : "--manage";
            shortcut.WorkingDirectory=Home;
            shortcut.Save();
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
        Shortcuts();
        Refresh(Home);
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
