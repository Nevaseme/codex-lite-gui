using System;
using System.Drawing;
using System.IO;
using System.Text;
using System.Windows.Forms;

// Runs only on the project's temporary test desktop. WM_CHAR is delivered
// locally to this test's own TextBox. No OS keyboard, clipboard or mouse input.
internal sealed class CanvasFixture : Form
{
    sealed class TypingField : TextBox
    {
        public void Character(char value){
            var message=Message.Create(Handle,0x102,(IntPtr)value,(IntPtr)1);
            base.WndProc(ref message);
        }
    }
    protected override bool ShowWithoutActivation { get { return true; } }
    Point target=new Point(26,26), neighbor=new Point(26,74);
    readonly Rectangle goal=new Rectangle(133,13,27,27);
    int drag, activations, downs, ups, moves;
    protected override void OnPaint(PaintEventArgs e){
        e.Graphics.Clear(Color.White);
        e.Graphics.DrawRectangle(Pens.Black,goal);
        e.Graphics.FillRectangle(Brushes.Blue,target.X-9,target.Y-9,19,19);
        e.Graphics.FillRectangle(Brushes.Red,neighbor.X-9,neighbor.Y-9,19,19);
    }
    static bool Hit(Point center,Point p){
        return Math.Abs(center.X-p.X)<=9 && Math.Abs(center.Y-p.Y)<=9;
    }
    protected override void WndProc(ref Message msg){
        if(msg.Msg==0x201 || msg.Msg==0x202 || (msg.Msg==0x200 && drag!=0)){
            var p=new Point((short)msg.LParam.ToInt64(),(short)(msg.LParam.ToInt64()>>16));
            if(msg.Msg==0x201){
                downs++;drag=Hit(target,p)?1:(Hit(neighbor,p)?2:0);
            }else{
                if(drag==1)target=p;
                if(drag==2)neighbor=p;
                if(msg.Msg==0x202){ups++;drag=0;}else{moves++;}
                Refresh();
            }
            return;
        }
        base.WndProc(ref msg);
    }

    [STAThread] static int Main(){
        if(Environment.GetEnvironmentVariable("TEACHING_ON_PRIVATE_DESKTOP")!="1")return 2;
        using(var editor=new Form())
        using(var field=new TypingField())
        using(var form=new CanvasFixture())
        using(var timer=new Timer()){
            form.AutoScaleMode=AutoScaleMode.None;
            form.Text="Canvas test";form.FormBorderStyle=FormBorderStyle.None;
            form.StartPosition=FormStartPosition.Manual;
            form.Location=new Point(300,180);form.ClientSize=new Size(190,100);
            form.Activated+=delegate{form.activations++;};
            field.MaxLength=4096;field.Dock=DockStyle.Top;
            editor.Text="Typing fixture";editor.Controls.Add(field);
            var expected=new StringBuilder();
            int loss=0;
            timer.Interval=16;
            timer.Tick+=delegate{
                if(!field.Focused)loss++;
                if(expected.Length>=2000){editor.Close();return;}
                char c="Input13"[expected.Length%7];
                field.Character(c);expected.Append(c);
            };
            editor.Shown+=delegate{
                form.Show();field.Focus();timer.Start();
                Console.WriteLine(form.Handle.ToInt64());
                var reader=new System.Threading.Thread(delegate(){
                    while(true){
                        string cmd=Console.ReadLine();
                        if(cmd==null || cmd=="stop"){
                            editor.BeginInvoke(new Action(editor.Close));return;
                        }
                        if(cmd=="stats"){
                            editor.Invoke(new Action(delegate{
                                Console.WriteLine(String.Join(",",new int[]{form.target.X,form.target.Y,
                                    form.neighbor.X,form.neighbor.Y,form.downs,form.ups,form.moves,
                                    form.activations,expected.Length,loss,field.Text==expected.ToString()?1:0,
                                    form.goal.Contains(form.target)?1:0,field.Focused?1:0}));
                            }));
                        }
                    }
                });
                reader.IsBackground=true;reader.Start();
            };
            Application.Run(editor);
            return 0;
        }
    }
}
