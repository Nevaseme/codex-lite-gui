// The only stable entry point. The per-version manager performs downloads
// and writes. Starting Lite never waits for a network request.
using System;
using System.IO;
using System.Diagnostics;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows.Forms;

internal static class Boot {
    internal static readonly string Root = Path.GetDirectoryName(typeof(Boot).Assembly.Location);
    internal const string Gui = "codex-lite-gui.exe";
    internal const string Manager = "LiteMaintenance.exe";
    internal static bool Valid(string s) {
        return s != null && Regex.IsMatch(s, @"\A(?:0|[1-9][0-9]{0,4})(?:\.(?:0|[1-9][0-9]{0,4})){2}\z");
    }
    internal static string Folder(string root, string version) {
        if (!Valid(version)) throw new InvalidDataException("バージョンが正しくありません。");
        return Path.Combine(root, "versions", version);
    }
    internal static string[] State(string root) {
        var a = File.ReadAllLines(Path.Combine(root, "active.txt"));
        if (a.Length < 1 || a.Length > 2 || !a.All(Valid) || a.Distinct().Count() != a.Length)
            throw new InvalidDataException("起動先を確認できません。セットアップをもう一度実行してください。");
        return a;
    }
    internal static bool Running(string dir) {
        foreach (var name in new [] {"codex-lite-gui","codex-session","windows-background-lite"}) {
            foreach (var p in Process.GetProcessesByName(name)) using (p) {
                try {
                    if (String.Equals(Path.GetDirectoryName(p.MainModule.FileName), dir, StringComparison.OrdinalIgnoreCase)) return true;
                } catch (InvalidOperationException) { }
                  catch (System.ComponentModel.Win32Exception) { return true; }
            }
        }
        return false;
    }
    internal static void Start(string dir, string file, string args) {
        Process.Start(new ProcessStartInfo(Path.Combine(dir,file),args) {
            UseShellExecute=false, WorkingDirectory=dir, CreateNoWindow=true
        });
    }
#if LAUNCHER
    [STAThread]
    static int Main(string[] args) {
        try {
            var state = State(Root);
            string dir = Folder(Root,state[0]);
            string mode = args.Length == 0 ? "" : args[0];
            if (state.Length == 2) {
                string last = Folder(Root,state[1]);
                if (!File.Exists(Path.Combine(dir,Manager)) ||
                    (mode != "--manage" && (!File.Exists(Path.Combine(dir,Gui)) || Running(last))))
                    dir = last;
            }
            if (mode == "--manage" || mode == "--uninstall") {
                Start(dir,Manager,mode);
                return 0;
            }
            if (mode=="--verify") {
                using(var verify=Process.Start(new ProcessStartInfo(Path.Combine(dir,Manager),"--verify") {UseShellExecute=false,WorkingDirectory=dir})) {
                    verify.WaitForExit();
                    return verify.ExitCode;
                }
            }
            if (mode != "" && mode != "--gemini") throw new ArgumentException("起動オプションを確認してください。");
            bool check = File.Exists(Path.Combine(Root,"auto")) &&
                !Process.GetProcessesByName("codex-lite-gui").Any();
            Start(dir,Gui,mode);
            try {
                if (check) Start(dir,Manager,"--background");
            } catch (Exception) { /* A failed check must not prevent startup. */ }
            return 0;
        } catch(Exception e) {
            if (args.Length>0 && args[0]=="--verify")return 1;
            MessageBox.Show(e.Message + "\nスタートメニューの「Codex Lite の管理」から復元できます。","Codex Lite",MessageBoxButtons.OK,MessageBoxIcon.Error);
            return 1;
        }
    }
#endif
}
