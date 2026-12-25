using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;

internal static class Package {
    internal const long Limit = 256L*1024*1024;
    internal const string Launcher = "CodexLite.exe";
    internal static readonly string[] Files = {
        Boot.Gui, "codex-session.exe", Boot.Manager, "LICENSE", "LICENSE-APACHE",
        "LICENSE-kiro-mcp-server", "README.md", "VERSION", "Mobile.ps1", "Agent.ps1", "Measure.ps1"
    };
    internal const string Manifest = "SHA256SUMS";
    static readonly UTF8Encoding Utf8 = new UTF8Encoding(false,true);
    internal static void Require(bool ok, string error) {
        if (!ok) throw new InvalidDataException(error);
    }
    internal static string Digest(Stream input) {
        using (var hash = SHA256.Create()) return BitConverter.ToString(hash.ComputeHash(input)).Replace("-","").ToLowerInvariant();
    }
    internal static string Hash(string file) {
        using (var f=File.OpenRead(file)) return Digest(f);
    }
    internal static void Plain(string path) {
        Require((File.GetAttributes(path) & FileAttributes.ReparsePoint)==0, "リンクのある保存先は変更できません。");
    }
    internal static void Write(string path, string value) {
        string tmp=path+"."+Guid.NewGuid().ToString("N")+".tmp";
        try {
            File.WriteAllText(tmp,value,Utf8);
            if (File.Exists(path)) { Plain(path); File.Replace(tmp,path,null); }
            else File.Move(tmp,path);
        } finally { File.Delete(tmp); }
    }
    internal static FileStream Lock(string root) {
        Plain(root);
        var versions=Path.Combine(root,"versions");
        if (Directory.Exists(versions)) Plain(versions);
        var path=Path.Combine(root,"maintenance.lock");
        return new FileStream(path,FileMode.CreateNew,FileAccess.ReadWrite,FileShare.None,1,FileOptions.DeleteOnClose);
    }
    internal static void Verify(string dir, string version) {
        Plain(dir);
        var expected = new HashSet<string>(Files,StringComparer.Ordinal);
        var path = Path.Combine(dir,Manifest);
        Plain(path);
        Require(new FileInfo(path).Length < 16384,"ファイル一覧が不正です。");
        foreach (string line in File.ReadAllLines(path,Utf8)) {
            var match = Regex.Match(line,@"\A([0-9a-f]{64})  ([A-Za-z0-9._-]+)\z");
            string name=match.Groups[2].Value;
            Require(match.Success && expected.Remove(name),"配布ファイルの一覧が一致しません。");
            string file=Path.Combine(dir,name);
            Plain(file);
            Require(Hash(file)==match.Groups[1].Value,"検証に失敗しました。 "+name);
        }
        Require(expected.Count==0 && File.ReadAllText(Path.Combine(dir,"VERSION")).Trim()==version,
                "ファイルが不足しているかバージョンが異なります。");
        Require(Directory.GetFileSystemEntries(dir).Length==Files.Length+1,"管理外のファイルがあります。");
    }
    // Only exact archive entries are accepted. No path from a zip is used as a destination.
    static void Extract(ZipArchiveEntry item,string file,ref long budget) {
        Require(item!=null && item.Length>0 && item.Length<=budget,"配布ファイルのサイズが不正です。");
        budget-=item.Length;
        using(var output=new FileStream(file,FileMode.CreateNew,FileAccess.Write,FileShare.None))
        using(var input=item.Open()){
            var buf=new byte[81920]; int count;
            while((count=input.Read(buf,0,buf.Length))>0) {
                Require(output.Position+count<=item.Length,"展開サイズが一致しません。");
                output.Write(buf,0,count);
            }
            Require(output.Length==item.Length,"ファイルが途中で切れています。");
            output.Flush(true);
        }
    }
    static void ClearStage(string dir) {
        if (!Directory.Exists(dir)) return;
        Plain(dir);
        foreach(string name in Files.Concat(new[]{Manifest,Launcher,"active.txt"})) File.Delete(Path.Combine(dir,name));
        Directory.Delete(dir);
    }
    // The caller holds the root lock. Swapping a single pointer is the commit point.
    internal static void Install(string root,string version,Stream input,string digest,bool fresh) {
        Require(Boot.Valid(version) && input.CanSeek && input.Length<=Limit && Digest(input)==digest,
            "配布パッケージの SHA-256 が一致しません。");
        input.Position=0;
        var statePath=Path.Combine(root,"active.txt");
        var old=fresh ? new string[0] : Boot.State(root);
        if (!fresh) Require(new Version(version)>new Version(old[0]),"同じバージョンまたは以前のバージョンです。");
        var target=Boot.Folder(root,version);
        string stage=Path.Combine(root,".stage-"+Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(stage);
        try {
            using(var zip=new ZipArchive(input,ZipArchiveMode.Read,true)) {
                long budget=Limit;
                Require(zip.Entries.Count==Files.Length+3,"配布パッケージの構成が異なります。");
                foreach(var file in Files.Concat(new[]{Manifest}))
                    Extract(zip.GetEntry("versions/"+version+"/"+file),Path.Combine(stage,file),ref budget);
                Extract(zip.GetEntry("active.txt"),Path.Combine(stage,"active.txt"),ref budget);
                Require(File.ReadAllText(Path.Combine(stage,"active.txt")).Trim()==version,"配布バージョンが一致しません。");
                File.Delete(Path.Combine(stage,"active.txt"));
                string launcher=Path.Combine(stage,Launcher);
                Extract(zip.GetEntry(Launcher),launcher,ref budget);
                if (fresh) File.Move(launcher,Path.Combine(root,Launcher));
                else File.Delete(launcher);
            }
            Verify(stage,version);
            Directory.CreateDirectory(Path.Combine(root,"versions"));
            if (!Directory.Exists(target)) Directory.Move(stage,target);
            else {
                // A previously rolled-back release can be selected again if it is identical.
                Verify(target,version);
                Require(Hash(Path.Combine(target,Manifest))==Hash(Path.Combine(stage,Manifest)),
                    "同じバージョンに異なるファイルがあります。");
            }
            Write(statePath,version+(fresh?"":"\n"+old[0]));
        } finally {
            ClearStage(stage);
        }
    }
    internal static void Rollback(string root) {
        var state=Boot.State(root);
        Require(state.Length==2,"復元できるバージョンがありません。");
        Verify(Boot.Folder(root,state[1]),state[1]);
        File.Delete(Path.Combine(root,"auto"));
        Write(Path.Combine(root,"active.txt"),state[1]+"\n"+state[0]);
    }
    internal static void Prune(string root) {
        var keep=Boot.State(root);
        foreach(string f in Directory.GetDirectories(Path.Combine(root,"versions"))) {
            string version=Path.GetFileName(f);
            if (!Boot.Valid(version) || keep.Contains(version) || Boot.Running(f)) continue;
            try {
                Verify(f,version);
                foreach(var file in Files.Concat(new[]{Manifest})) File.Delete(Path.Combine(f,file));
                Directory.Delete(f);
            } catch(Exception) { /* Keep an unknown or occupied directory intact. */ }
        }
    }
}
