using System;
using System.IO;
using System.Drawing;
using System.Diagnostics;
using System.Linq;
using System.Reflection;
using System.Threading.Tasks;
using System.Windows.Forms;

internal sealed class Program : Form {
    readonly Label title=new Label(), version=new Label(), detail=new Label();
    readonly CheckBox automatic=new CheckBox();
    readonly Button primary=new Button(), secondary=new Button(), close=new Button();
    readonly ProgressBar bar=new ProgressBar();
    readonly string root;
    bool busy;
#if SETUP
    bool complete;
#endif
#if !SETUP
    Feed found;
#endif
    static bool Auto(string dir) { return File.Exists(Path.Combine(dir,"auto")); }
    static void Error(string text) {
        MessageBox.Show(text,"Codex Lite",MessageBoxButtons.OK,MessageBoxIcon.Warning);
    }
    static void OpenNotes() { Process.Start(new ProcessStartInfo(Feed.Releases){UseShellExecute=true}); }
    void Place(Control c,string text,int x,int y,int w,int h) {
        c.Text=text; c.SetBounds(x,y,w,h); Controls.Add(c);
    }
    Program(string directory, bool trayCheck=false) {
        root=directory;
        Text="Codex Lite";
        Font=new Font("Yu Gothic UI",10);
        AutoScaleMode=AutoScaleMode.None;
        FormBorderStyle=FormBorderStyle.FixedDialog;
        MaximizeBox=false;
        StartPosition=FormStartPosition.CenterScreen;
        ClientSize=new Size(566,316);
        BackColor=Color.White;
        ForeColor=Color.FromArgb(27,34,43);
        title.Font=new Font("Yu Gothic UI",16,FontStyle.Bold);
        Place(title,"Codex Lite",24,20,397,38);
        Place(version,"",26,64,514,28);
        Place(detail,"",26,100,512,70);
        detail.ForeColor=Color.FromArgb(61,73,89);
        Place(bar,"",28,177,506,5);
        bar.Visible=false;
        Place(automatic,"起動時に安定版を自動確認し、次回の完全起動時に更新する",26,194,509,30);
        Place(primary,"",24,248,194,40);
        Place(secondary,"",230,248,190,40);
        Place(close,"閉じる",432,248,106,40);
        primary.FlatStyle=FlatStyle.Flat;
        primary.BackColor=Color.FromArgb(23,78,154);
        primary.ForeColor=Color.White;
        secondary.FlatStyle=close.FlatStyle=FlatStyle.System;
        close.Click+=(s,e)=>Close();
        FormClosing+=(s,e)=>{if (busy && e.CloseReason==CloseReason.UserClosing) e.Cancel=true;};
        AcceptButton=primary;
        CancelButton=close;
#if SETUP
        Text="Codex Lite セットアップ";
        version.Text="Windows 11 x64    /    v"+Build.Version;
        bool installed=Integration.Installed(root);
        detail.Text="現在のユーザー用にインストールし、スタートメニューに追加します。\n"+root+"\nCodex または Gemini の CLI は別途ご用意ください。";
        automatic.Checked=!installed || Auto(root);
        primary.Text=installed?"セットアップを実行":"インストール";
        secondary.Text="リリース情報";
        secondary.Click+=(s,e)=>OpenNotes();
        primary.Click+=async (s,e)=>{
            if (complete) { Boot.Start(root,Package.Launcher,""); Close(); return; }
            bool enabled=automatic.Checked;
            await Work("ファイルを検証しています…",()=>{
                using(var stream=Assembly.GetExecutingAssembly().GetManifestResourceStream("Package.zip"))
                    Integration.Setup(stream,Build.Version,Build.Hash,enabled);
            },()=>{
                complete=true; automatic.Visible=false;
                primary.Text="Codex Lite を起動";
                detail.Text="セットアップが完了しました。\nスタートメニューからも起動できます。";
            });
        };
#else
        Text="Codex Lite の管理";
        title.Text="更新と復元";
        automatic.Checked=Auto(root);
        automatic.CheckedChanged+=(s,e)=>{
            try{
                using(Package.Lock(root)){
                    if(automatic.Checked) Package.Write(Path.Combine(root,"auto"),"1");
                    else File.Delete(Path.Combine(root,"auto"));
                }
            } catch(Exception ex){Error(ex.Message); Close();}
        };
        primary.Text="更新を確認";
        primary.Click+=async (s,e)=>{
            Feed candidate=found;
            if(candidate==null){
                await Work("GitHub で安定版を確認しています…",()=>candidate=Feed.Latest(),()=>{
                    if(new Version(candidate.Version)>new Version(Boot.State(root)[0])){
                        found=candidate;
                        primary.Text="v"+found.Version+" に更新";
                        detail.Text="新しい安定版があります。サイズは約 "+Math.Ceiling(found.Size/1048576.0)+" MiB です。\n更新後も現在の作業は続きます。";
                    } else Reload("新しい安定版はありません。");
                });
            } else {
                await Work("ダウンロードと検証を行っています…",()=>candidate.Apply(root,
                    i=>BeginInvoke((Action)(()=>{bar.Style=ProgressBarStyle.Continuous;bar.Value=i;})),false),
                    ()=>Reload("更新を準備しました。"));
            }
        };
        secondary.Click+=async (s,e)=>{
            string[] state=Boot.State(root);
            if(state.Length==1){OpenNotes();return;}
            if(MessageBox.Show("v"+state[1]+" に戻し、自動更新をオフにしますか？","Codex Lite",
                MessageBoxButtons.YesNo,MessageBoxIcon.Question)!=DialogResult.Yes) return;
            await Work("保存したバージョンを検証しています…",()=>{
                using(Package.Lock(root)){
                    Package.Require(Boot.State(root).SequenceEqual(state),"状態が変わりました。画面を開き直してください。");
                    Package.Rollback(root); Integration.Refresh(root);
                }
            },()=>{automatic.Checked=false;Reload("起動先を変更しました。");});
        };
        Reload("設定と会話履歴は引き継がれます。");
        if(trayCheck) Shown+=(s,e)=>primary.PerformClick();
        var notes=new LinkLabel();
        Place(notes,"リリース情報",434,22,105,27);
        notes.LinkClicked+=(s,e)=>OpenNotes();
        notes.BringToFront();
#endif
        using(var graphics=CreateGraphics()){
            float scale=graphics.DpiX/96f;
            if(scale!=1f) Scale(new SizeF(scale,scale));
        }
    }
#if !SETUP
    void Reload(string text) {
        string[] state=Boot.State(root);
        found=null;
        primary.Text="更新を確認";
        secondary.Text=state.Length>1?"v"+state[1]+" に戻す":"リリース情報";
        version.Text=(Integration.Installed(root)?"インストール版":"ポータブル版")+"    /    起動先  v"+state[0];
        bool previousRunning=state.Length>1 && Boot.Running(Boot.Folder(root,state[1]));
        detail.Text=text+(previousRunning
            ? "\n切り替えるには、作業後にトレイの Lite を右クリックして「完全終了」し、スタートメニューまたは CodexLite.exe から起動してください。"
            : "");
    }
#endif
    async Task Work(string message,Action work,Action done) {
        if(busy)return;
        busy=true;
        primary.Enabled=secondary.Enabled=close.Enabled=automatic.Enabled=false;
        bar.Style=ProgressBarStyle.Marquee;bar.Visible=true;
        detail.Text=message;
        try { await Task.Run(work); done(); }
        catch(Exception e){detail.Text="処理を完了できませんでした。\n"+e.Message;}
        finally {
            busy=false;bar.Visible=false;
            primary.Enabled=secondary.Enabled=close.Enabled=automatic.Enabled=true;
        }
    }
#if !SETUP
    static void Background(string root) {
        if (!Auto(root))return;
        using(var gate=new FileStream(Path.Combine(root,"startup.lock"),FileMode.CreateNew,FileAccess.ReadWrite,
            FileShare.None,1,FileOptions.DeleteOnClose)) {
            var candidate=Feed.Latest();
            if(new Version(candidate.Version)>new Version(Boot.State(root)[0])) candidate.Apply(root,null,true);
        }
    }
#endif
    [STAThread]
    static int Main(string[] args) {
        string mode=args.Length>0?args[0]:"";
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        try {
#if SETUP
            if(mode=="--verify"){
                using(var stream=Assembly.GetExecutingAssembly().GetManifestResourceStream("Package.zip"))
                    return Package.Digest(stream)==Build.Hash ? 0:1;
            }
            if(mode=="--install" && args.Length==2 && (args[1]=="--auto" || args[1]=="--manual")) {
                using(var stream=Assembly.GetExecutingAssembly().GetManifestResourceStream("Package.zip"))
                    Integration.Setup(stream,Build.Version,Build.Hash,args[1]=="--auto");
                return 0;
            }
            Application.Run(new Program(Integration.Home));
#else
            if(mode=="--remove" && args.Length==2) {
                if(MessageBox.Show("Codex Lite を削除しますか？\n設定、会話履歴、CLI は残ります。","Codex Lite",
                    MessageBoxButtons.YesNo,MessageBoxIcon.Question)==DialogResult.Yes) {
                    Integration.Uninstall(Int32.Parse(args[1]));
                    MessageBox.Show("アンインストールが完了しました。","Codex Lite");
                }
                return 0;
            }
            string root=Directory.GetParent(Boot.Root).Parent.FullName;
            Package.Require(String.Equals(Boot.Root,Boot.Folder(root,Path.GetFileName(Boot.Root)),StringComparison.OrdinalIgnoreCase),
                "配布フォルダー全体を展開してください。");
            if(mode=="--background"){Background(root);return 0;}
            if(mode=="--uninstall"){Integration.StartRemoval(root);return 0;}
            if(mode=="--verify"){Package.Verify(Boot.Root,Path.GetFileName(Boot.Root));return 0;}
            Application.Run(new Program(root,mode=="--tray-update"));
#endif
            return 0;
        } catch(Exception e) {
            if(mode!="--background" && mode!="--verify" && mode!="--install") Error(e.Message);
            return 1;
        }
    }
}
