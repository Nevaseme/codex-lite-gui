// A standalone inert client area for the model-driven drag trial. No clipboard,
// keyboard hooks or global input. Record events independently of tool replies.
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Windows.Forms;

internal sealed class ModelCanvas : Form
{
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window, int command);
    protected override bool ShowWithoutActivation { get { return true; } }
    readonly Rectangle goal = new Rectangle(282, 22, 84, 84);
    Point blue = new Point(64,64), red = new Point(64,162);
    int dragging, downs, ups, moves, activations, wrong, outside, other;
    string file;
    static Rectangle Square(Point p) {return new Rectangle(p.X-22,p.Y-22,45,45);}
    protected override void OnPaint(PaintEventArgs e) {
        e.Graphics.Clear(Color.White);
        using(var pen=new Pen(Color.Black,4)) e.Graphics.DrawRectangle(pen,goal);
        e.Graphics.FillRectangle(Brushes.Blue,Square(blue));
        e.Graphics.FillRectangle(Brushes.Red,Square(red));
    }
    void Record(string action) {
        File.AppendAllText(file,String.Join(",",new object[]{
            DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),action,blue.X,blue.Y,red.X,red.Y,
            downs,ups,moves,dragging,wrong,outside,other,activations,
            goal.Contains(Square(blue))?1:0}) + Environment.NewLine);
    }
    protected override void WndProc(ref Message m) {
        if(file!=null && (m.Msg==0x201 || m.Msg==0x202 || (m.Msg==0x200 && dragging!=0))) {
            var p = new Point((short)m.LParam.ToInt64(),(short)(m.LParam.ToInt64()>>16));
            if(!ClientRectangle.Contains(p))outside++;
            if(m.Msg==0x201){
                downs++;
                dragging=Square(blue).Contains(p)?1:(Square(red).Contains(p)?2:0);
                if(dragging!=1)wrong++;
                Record("down");
            }else{
                if(dragging==1)blue=p;
                if(dragging==2)red=p;
                if(m.Msg==0x202){ups++;dragging=0;}else{moves++;}
                Refresh();
                Record(m.Msg==0x202?"up":"move");
            }
            return;
        }
        if(file!=null && (m.Msg==0x203 || m.Msg==0x204 || m.Msg==0x207 || m.Msg==0x100)){
            other++;Record("other");
        }
        base.WndProc(ref m);
    }
    [STAThread] static int Main(string[] args) {
        if(args.Length!=1 || !Regex.IsMatch(args[0],"^CanvasQA[0-9a-f]{12}$"))return 2;
        var name=args[0];
        SetProcessDPIAware();
        using(var form=new ModelCanvas())
        using(var timer=new Timer()){
            form.Text=name;
            form.StartPosition=FormStartPosition.Manual;
            form.FormBorderStyle=FormBorderStyle.FixedSingle;
            form.MaximizeBox=false;
            form.AutoScaleMode=AutoScaleMode.None;
            form.ClientSize=new Size(420,226);
            form.Location=new Point(22,62);
            using(var csv=new StreamWriter(new FileStream(name+".csv",FileMode.CreateNew,FileAccess.Write)))
                csv.WriteLine("ms,event,bx,by,rx,ry,down,up,moves,dragging,wrong,outside,other,activated,inside");
            form.file=name+".csv";
            form.Activated+=delegate {form.activations++;};
            var clock=Stopwatch.StartNew();
            timer.Interval=200;
            timer.Tick+=delegate{
                if(clock.Elapsed.TotalMinutes>=10 || File.Exists(name+".stop"))form.Close();
            };
            form.Shown+=delegate {
                ShowWindow(form.Handle,4);
                form.Refresh();
                form.Record("start");
                File.WriteAllText(name+".ready",Process.GetCurrentProcess().Id+","+form.Handle.ToInt64());
                timer.Start();
            };
            form.FormClosed+=delegate{form.Record("closed");};
            Application.Run(form);
        }
        return 0;
    }
}
