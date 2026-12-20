"""Move only the blue shape while the fixture's focused editor receives local text."""
import argparse
import base64
from io import BytesIO
from PIL import Image
from contextlib import closing
import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from time import perf_counter

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument("--source",type=Path,default=Path(os.getenv("LITE_CANVAS_SOURCE") or Path(__file__).resolve().parents[3]/"windows-background-use"))
parser.add_argument("--binary",type=Path,required=True)
parser.add_argument("--automatic",action="store_true")
parser.add_argument("--capture",type=Path,help="Save the synthetic PNG only, send no action")
args=parser.parse_args()
source=args.source.resolve(strict=True)
engine=args.binary.resolve(strict=True)
sys.path.insert(0,str(source/"tests"))
from agent_indicator import private_desktop
from native_parity import Peer
from window_jobs import data

csc=Path(os.environ["WINDIR"])/"Microsoft.NET/Framework64/v4.0.30319/csc.exe"
def compile_fixture(exe,file):
    subprocess.run([csc,"/nologo","/r:System.Windows.Forms.dll","/r:System.Drawing.dll","/out:"+str(exe),file],
                   check=True,creationflags=subprocess.CREATE_NO_WINDOW)

def probe(folder):
    assert os.getenv("TEACHING_ON_PRIVATE_DESKTOP")=="1"
    os.environ["WINDOWS_BACKGROUND_DATA"]=str(folder/"data")
    exe=folder/"CanvasFixture.exe"
    compile_fixture(exe,Path(__file__).with_name("CanvasFixture.cs"))
    with subprocess.Popen([exe],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,
                          creationflags=subprocess.CREATE_NO_WINDOW) as form:
        try:
            handle=form.stdout.readline().strip()
            assert handle.isdigit()
            def read():
                form.stdin.write("stats\n")
                form.stdin.flush()
                row=list(map(int,form.stdout.readline().strip().split(",")))
                assert len(row)==13
                return row
            with closing(Peer(engine)) as client:
                client.tool("bind_window",app=exe.stem,window_id=handle)
                point={"x":26,"y":26}
                dest={"x":146,"y":26}
                before=read()
                clipboard=ctypes.windll.user32.GetClipboardSequenceNumber()
                assert before[0:6]==[26,26,26,74,0,0]
                start=perf_counter()
                query=client.tool("observe_surface",sample=point)
                info=query["structuredContent"]
                raw=next(c["data"] for c in query["content"] if c["type"]=="image")
                frame=Image.open(BytesIO(base64.b64decode(raw,validate=True))).convert("RGB")
                if os.getenv("LITE_CANVAS_TEST_CAPTURE"):
                    with Path(os.environ["LITE_CANVAS_TEST_CAPTURE"]).open("xb") as capture:
                        capture.write(base64.b64decode(raw,validate=True))
                    print(frame.size,sorted(frame.getcolors(65536),reverse=True)[:12])
                    from collections import Counter
                    patterns=Counter()
                    for _ in range(12):
                        image=client.tool("observe_surface",sample=point)
                        b=base64.b64decode(next(c["data"] for c in image["content"] if c["type"]=="image"))
                        seq=Image.open(BytesIO(b)).convert("RGB")
                        patterns[(seq.size,seq.getpixel((26,26)),seq.getpixel((26,74)),seq.getpixel((146,13)))]+=1
                    print(patterns)
                    print("Input counters",read())
                    return
                assert frame.size==(190,100) and info["rgb"]=="#0000FF",(frame.size,info["rgb"])
                def center(rgb):
                    xy=[(x,y) for y in range(frame.height) for x in range(frame.width) if frame.getpixel((x,y))==rgb]
                    assert xy,(frame.size,rgb,info["rgb"])
                    return {k:(min(p[i] for p in xy)+max(p[i] for p in xy))//2 for i,k in enumerate(["x","y"])}
                point=center((0,0,255))
                dest=center((0,0,0))
                assert center((255,0,0))["y"]>point["y"]
                print("observed",frame.size,point,dest,"initial sample",info["rgb"],flush=True)
                action={"gesture":"drag","width":info["width"],"height":info["height"],"from":point,
                        "to":dest,"before":dict(point,rgb="#0000FF"),"after":dict(dest,rgb="#0000FF")}
                result=client.rpc("tools/call",{"name":"surface_action","arguments":action})
                if result.get("isError"):
                    raise AssertionError((result["content"][0]["text"],read(),frame.size,point,dest))
                outcome=data(result)
                elapsed=round((perf_counter()-start)*1000,2)
                assert outcome["status"]=="pixel_verified"
                after=read()
                assert after[:6]==[146,26,26,74,1,1] and after[6]>=1 and after[11]==1,after
                assert after[7]==0 and after[10]==1 and after[8]>before[8],(before,after)
                assert before[12]==after[12]==1 and after[9]==before[9],(before,after)
                assert ctypes.windll.user32.GetClipboardSequenceNumber()==clipboard
                # A stale image must not cause a second drag.
                stale=client.rpc("tools/call",{"name":"surface_action","arguments":action})
                assert stale.get("isError") and read()[:8]==after[:8]
                client.tool("unbind_window")
                print(json.dumps(dict(observe_drag_ms=elapsed, target=after[:2],neighbor=after[2:4],
                      down=after[4],up=after[5],moves=after[6],activations=after[7],
                      editor_characters=after[8]-before[8],focus_before=before[12],focus_after=after[12],
                      lost_focus_ticks=after[9]-before[9],sequence_available=bool(clipboard),
                      editor_exact=True,stale_refused=True)))
        finally:
            if form.poll() is None:
                form.stdin.write("stop\n")
                form.stdin.flush()
                form.wait(5)

with tempfile.TemporaryDirectory() as tmp:
    folder=Path(tmp)
    if args.automatic:
        probe(folder)
    else:
        starter=folder/"PrivateDesktop.exe"
        compile_fixture(starter,source/"tests/TeachingPrivateDesktop.cs")
        os.environ.update(LITE_CANVAS_SOURCE=str(source),TEACHING_FIXTURE_PYTHON=sys.executable,
                          TEACHING_FIXTURE_SCRIPT=str(Path(__file__).resolve()),
                          PYTHONDONTWRITEBYTECODE="1")
        os.environ.pop("LITE_CANVAS_TEST_CAPTURE",None)
        if args.capture:
            os.environ["LITE_CANVAS_TEST_CAPTURE"]=str(args.capture.resolve())
        private_desktop(starter,folder,engine,timeout_ms=65000)
        print((folder/"private-desktop-result.txt").read_text(encoding="utf-8-sig").strip())
