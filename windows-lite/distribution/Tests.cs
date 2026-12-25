// Runs against a disposable tree, registry key and shortcuts. No real Start menu,
// profile, remote services, or signed-in AI account is needed.
using System;
using System.IO;
using System.IO.Compression;
using System.Linq;
using Microsoft.Win32;

class DistributionTests {
    static void Check(bool ok,string name) { if(!ok)throw new Exception(name);Console.WriteLine("PASS "+name); }
    static void Reject(Action f,string name) {
        try {f();} catch(Exception){Console.WriteLine("PASS "+name);return;}
        throw new Exception(name);
    }
    static byte[] Zip(string version,string problem) {
        using(var bytes=new MemoryStream()){
            using(var zip=new ZipArchive(bytes,ZipArchiveMode.Create,true)) {
                string prefix="versions/"+version+"/";
                Action<string,string> add=(path,text)=>{
                    using(var w=new StreamWriter(zip.CreateEntry(path).Open()))w.Write(text);
                };
                add(Package.Launcher,"bootstrap");
                add("active.txt",version);
                string sums="";
                foreach(var name in Package.Files) {
                    string text=name=="VERSION"?version:"fixture";
                    using(var stream=new MemoryStream(System.Text.Encoding.UTF8.GetBytes(text)))
                        sums+=Package.Digest(stream)+"  "+name+"\n";
                    if(problem=="tamper" && name==Boot.Gui)text="different";
                    add(problem=="path" && name==Boot.Gui?"../../unexpected":prefix+name,text);
                }
                add(prefix+Package.Manifest,sums);
                if(problem=="duplicate")add(prefix+Boot.Gui,"another");
            }
            return bytes.ToArray();
        }
    }
    static void Apply(string root,string version,string problem){
        using(var data=new MemoryStream(Zip(version,problem))){
            string hash=Package.Digest(data);data.Position=0;
            using(Package.Lock(root))Package.Install(root,version,data,problem=="hash"?"invalid":hash,false);
        }
    }
    static void Tests(string root) {
        string sha=new string('a',64);
        string name="CodexLite-windows-x64-portable.zip";
        string json="{\"tag_name\":\"v1.2.3\",\"prerelease\":false,\"draft\":false,\"assets\":[{\"name\":\""+name+"\",\"browser_download_url\":\""+Feed.Releases+"/download/v1.2.3/"+name+"\",\"size\":300,\"digest\":\"sha256:"+sha+"\"}]}";
        Check(Feed.Parse(json).Version=="1.2.3","stable public release");
        Reject(()=>Feed.Parse(json.Replace(sha,"bad")),"missing or invalid digest");
        Reject(()=>Feed.Parse(json.Replace("github.com","example.org")),"foreign package host");
        Reject(()=>Feed.Parse(json.Replace("false","true")),"draft or pre-release");
        Reject(()=>Feed.Parse(json.Replace("v1.2.3","v../bad")),"unsafe version");
        string v=Boot.State(root)[0];
        foreach(string error in new[]{"tamper","hash","path","duplicate"}){
            Reject(()=>Apply(root,"42.1.0",error),"reject "+error);
            Check(Boot.State(root).Single()==v && !File.Exists(Path.Combine(root,"unexpected")),"active version intact");
        }
        Reject(()=>Apply(root,v,""),"no silent reinstall");
        using(Package.Lock(root))Reject(()=>Apply(root,"42.1.0",""),"concurrent update");
        Apply(root,"42.1.0","");
        Check(Boot.State(root).SequenceEqual(new[]{"42.1.0",v}),"upgrade and retain");
        Reject(()=>Apply(root,v,""),"no silent downgrade");
        File.WriteAllText(Path.Combine(root,"auto"),"1");
        Package.Rollback(root);
        Check(Boot.State(root)[0]==v && !File.Exists(Path.Combine(root,"auto")),"rollback disables auto update");
        Apply(root,"42.1.0","");
        Apply(root,"42.2.0","");
        Package.Prune(root);
        Check(!Directory.Exists(Boot.Folder(root,v)) && Directory.Exists(Boot.Folder(root,"42.1.0")),"keep just previous version");
        string old=Boot.Folder(root,"42.1.0");
        File.WriteAllText(Path.Combine(old,Boot.Gui),"damaged");
        Reject(()=>Package.Rollback(root),"reject damaged restore");
        Check(Boot.State(root)[0]=="42.2.0","keep active after failed restore");
    }
    [STAThread]
    static int Main(string[] args) {
        string baseDir=Environment.GetEnvironmentVariable("LITE_QA_INSTALL");
        if(!System.Text.RegularExpressions.Regex.IsMatch(Path.GetFileName(baseDir),@"^lite-test-[0-9a-f]{32}$"))return 2;
        try {
            using(var file=File.OpenRead(args[0])){
                var hash=Package.Digest(file);file.Position=0;
                Integration.Setup(file,args[1],hash,true);
            }
            string root=Integration.Home;
            Check(Integration.Installed(root) && Directory.GetFiles(Integration.Menu,"*.lnk").Length==2,"per-user install and shortcuts");
            Integration.CheckLink(Path.Combine(Integration.Menu,"Codex Lite の管理.lnk"),Path.Combine(root,Package.Launcher),"--manage");
            Console.WriteLine("PASS Unicode shortcut target and arguments");
            using(var key=Registry.CurrentUser.OpenSubKey(Integration.Entry))Check(key!=null && key.GetValue("DisplayVersion").ToString()==args[1],"application registration");
            Package.Verify(Boot.Folder(root,args[1]),args[1]);
            Tests(root);
            File.WriteAllText(Path.Combine(root,"keep.txt"),"user data");
            Integration.Uninstall(Int32.MaxValue);
            Check(File.Exists(Path.Combine(root,"keep.txt")) && !File.Exists(Path.Combine(root,Package.Launcher)) &&
                !Directory.Exists(Integration.Menu) && Registry.CurrentUser.OpenSubKey(Integration.Entry)==null,"uninstall leaves unrelated data");
            return 0;
        } catch(Exception e){Console.Error.WriteLine(e);return 1;}
        finally { Registry.CurrentUser.DeleteSubKey(Integration.Entry,false); }
    }
}
