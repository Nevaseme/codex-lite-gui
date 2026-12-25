using System;
using System.IO;
using System.Net;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;

internal sealed class Feed {
    internal const string Repo="Nevaseme/codex-lite-gui";
    internal const string Releases="https://github.com/"+Repo+"/releases";
    const string Endpoint="https://api.github.com/repos/"+Repo+"/releases/latest";
    public class FileAsset {
        public string name {get;set;}
        public string digest {get;set;}
        public string browser_download_url {get;set;}
        public long size {get;set;}
    }
    public class Release {
        public string tag_name {get;set;}
        public bool? draft {get;set;}
        public bool? prerelease {get;set;}
        public FileAsset[] assets {get;set;}
    }
    internal string Version;
    internal string Digest;
    internal string Url;
    internal long Size;
    internal static Feed Parse(string json) {
        var r=new JavaScriptSerializer { MaxJsonLength=1048576,RecursionLimit=24 }.Deserialize<Release>(json);
        Package.Require(r!=null && r.draft==false && r.prerelease==false && r.tag_name!=null &&
            r.tag_name.StartsWith("v",StringComparison.Ordinal) && Boot.Valid(r.tag_name.Substring(1)) && r.assets!=null,
            "安定版の情報が不正です。");
        var version=r.tag_name.Substring(1);
        string name="CodexLite-windows-x64-portable.zip";
        string url=Releases+"/download/v"+version+"/"+name;
        var a=r.assets.SingleOrDefault(x=>x.name==name);
        Package.Require(a!=null && a.browser_download_url==url && a.size>0 && a.size<=Package.Limit &&
            Regex.IsMatch(a.digest??"",@"\Asha256:[0-9a-f]{64}\z"),"検証できる Windows x64 版が見つかりません。");
        return new Feed {Version=version, Url=url, Size=a.size, Digest=a.digest.Substring(7)};
    }
    static HttpWebResponse Get(string url,bool asset) {
        // The framework compiler may target a legacy TLS default.
        ServicePointManager.SecurityProtocol=SecurityProtocolType.Tls12;
        var next=new Uri(url);
        for(int i=0;i<4;i++){
            Package.Require(next.Scheme=="https" && next.IsDefaultPort && next.UserInfo=="" &&
                (asset ? (next.Host=="github.com" || next.Host=="release-assets.githubusercontent.com" ||
                    next.Host=="objects.githubusercontent.com") : next.Host=="api.github.com"),"配布元を確認できません。");
            var request=(HttpWebRequest)WebRequest.Create(next);
            request.UserAgent="CodexLite-Windows";
            request.Accept=asset?"application/octet-stream":"application/vnd.github+json";
            request.AllowAutoRedirect=false;
            request.Timeout=20000;
            request.ReadWriteTimeout=30000;
            var response=(HttpWebResponse)request.GetResponse();
            if (response.StatusCode==HttpStatusCode.OK) return response;
            using(response){
                Package.Require(asset && ((int)response.StatusCode==302 || (int)response.StatusCode==307) &&
                    !String.IsNullOrEmpty(response.Headers["Location"]),"配布元の応答が不正です。");
                next=new Uri(next,response.Headers["Location"]);
            }
        }
        throw new IOException("配布元の転送回数が多すぎます。");
    }
    static void Receive(HttpWebResponse r, Stream output,long limit,Action<int> progress) {
        using(var stream=r.GetResponseStream()){
            byte[] buf=new byte[65536]; int n;long total=0;int percent=0;
            var timer=System.Diagnostics.Stopwatch.StartNew();
            while((n=stream.Read(buf,0,buf.Length))>0) {
                total+=n;
                Package.Require(total<=limit && timer.Elapsed.TotalMinutes<10,"ダウンロード上限を超えました。");
                output.Write(buf,0,n);
                if (progress!=null && total*100/limit>percent) {
                    percent=(int)(total*100/limit);progress(percent);
                }
            }
        }
    }
    internal static Feed Latest() {
        using(var mem=new MemoryStream())
        using(var response=Get(Endpoint,false)){
            Receive(response,mem,1048576,null);
            return Parse(Encoding.UTF8.GetString(mem.ToArray()));
        }
    }
    internal void Apply(string root,Action<int> progress,bool background) {
        using(var f=new FileStream(Path.Combine(root,".download-"+Guid.NewGuid().ToString("N")),
            FileMode.CreateNew,FileAccess.ReadWrite,FileShare.None,65536,FileOptions.DeleteOnClose)) {
            using(var r=Get(Url,true)) Receive(r,f,Size,progress);
            Package.Require(f.Length==Size,"ダウンロードが完了しませんでした。");
            f.Position=0;
            using(Package.Lock(root)){
                if(background && !File.Exists(Path.Combine(root,"auto"))) return;
                Package.Install(root,Version,f,Digest,false);
                Integration.Refresh(root);
                Package.Prune(root);
            }
        }
    }
}
