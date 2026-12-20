using System;
using System.Drawing;
using System.Windows.Forms;

// An inert, non-activating app for both the installed Computer Use plugin and
// the MCP clients. The test never has to direct input at another application.
internal sealed class BackgroundFixture : Form
{
    protected override bool ShowWithoutActivation {get{return true;}}
    // Capture the actual WinForms styles without showing the fixture.
    [System.Runtime.InteropServices.DllImport("user32.dll",CharSet=System.Runtime.InteropServices.CharSet.Unicode)]
    static extern int GetClassName(IntPtr h,System.Text.StringBuilder value,int capacity);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern int GetWindowLongW(IntPtr h,int index);
    [STAThread] static void Main(string[] args)
    {
        using(var form=new BackgroundFixture())
        using(var timer=new Timer()){
            form.Text="WB Lite Test 3A72";
            form.ShowInTaskbar=true;
            form.StartPosition=FormStartPosition.Manual;
            form.Location=new Point(20,75);
            form.ClientSize=new Size(322,185);
            form.Controls.Add(new Label {Text="Codex Lite   動作試験", AutoSize=true, Left=16, Top=16});
            form.Controls.Add(new Label {Text="この画面は自動で閉じます。", AutoSize=true, Left=16, Top=41});
            form.Controls.Add(new Button {Text="Capture marker",AccessibleName="Capture marker",Width=135,Height=30,Left=16,Top=71});
            form.Controls.Add(new Button {Text="Other action",Width=120,Height=30,Left=160,Top=71});
            form.Controls.Add(new CheckBox {Text="Extra details",Left=16,Top=121});
            if(args.Length==1 && args[0]=="--styles"){
                foreach(Control c in form.Controls){
                    var caption=new System.Text.StringBuilder(256);
                    GetClassName(c.Handle,caption,caption.Capacity);
                    Console.WriteLine("{0} {1} {2}",c.GetType().Name,caption,GetWindowLongW(c.Handle,-16)&15);
                }
                return;
            }
            timer.Interval=120000;
            timer.Tick+=delegate{form.Close();};
            form.Shown+=delegate{Console.WriteLine(form.Handle.ToInt64());timer.Start();};
            Application.Run(form);
        }
    }
}
