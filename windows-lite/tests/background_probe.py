"""Local, non-activating fixture. Does not read other windows or send input.

Requires Python 3, psutil, a local Windows Background source/build including
tests/native_parity.py and the pinned driver. Use --wait for a second client.
"""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

import psutil

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("source", type=Path)
parser.add_argument("native", type=Path)
parser.add_argument("--wait", action="store_true")
parser.add_argument("--out", type=Path, required=True)
args = parser.parse_args()
base = args.source.resolve(strict=True)
sys.path.insert(0,str(base/"tests"))
from native_parity import Peer, host_driver

direct = base/host_driver(base)[2]/"cua-driver.exe"
engine = base/"BackgroundUse.exe"
native = args.native.resolve(strict=True)
if "WINDOWS_BACKGROUND_POLICY" in os.environ:
    raise SystemExit("Use the standard managed client")
fixture = Path(__file__).with_name("BackgroundFixture.cs")
csc = Path(os.environ["WINDIR"])/"Microsoft.NET/Framework64/v4.0.30319/csc.exe"
clock = time.perf_counter

def memory(client):
    owner = psutil.Process(client.p.pid)
    tree = [owner]+owner.children(recursive=True)
    return dict(processes=len(tree), uss_mib=round(sum(p.memory_full_info().uss for p in tree)/1048576,3))

def run(app,window):
    routes = [
        ("cua-driver", [direct,"mcp"], "get_window_state"),
        ("windows-background", [engine], "cua_get_window_state"),
        ("rust", [native,"--server",engine], "cua_get_window_state"),
        ("bound", [native,"--server",engine], "observe"),
        ("buttons", [native,"--server",engine], "window_buttons"),
    ]
    rows=[]
    for iteration in range(len(routes)):
        for label,cmd,tool in routes[iteration:]+routes[:iteration]:
            start=clock()
            with closing(Peer(*cmd)) as client:
                init_ms=round((clock()-start)*1000,3)
                schema=client.rpc("tools/list",{})["tools"]
                ready_ms=round((clock()-start)*1000,3)
                assert any(t["name"]==tool for t in schema)
                pause=clock()
                before=memory(client)
                start+=clock()-pause
                if label=="bound":
                    binding=client.tool("bind_window",app="WbLiteFixture",window_id=str(window))
                    assert str(window) in json.dumps(binding)
                    params={}
                elif label=="buttons":
                    params=dict(pid=app.pid,window_id=window)
                else:
                    params=dict(pid=app.pid,window_id=window,include_screenshot=False,
                                include_accessibility_tree=True,full_output=True)
                for attempt in range(8):
                    if app.poll() is not None:
                        raise RuntimeError("Fixture closed")
                    t=clock()
                    result=client.tool(tool,**params)
                    end=clock()
                    answer=result.get("structuredContent")
                    if not answer:
                        answer=json.loads(result["content"][0]["text"])
                    if label=="buttons":
                        assert sorted(answer["buttonClassCaptions"])==["Capture marker","Extra details","Other action"],answer
                        assert not answer["incomplete"]
                    else:
                        if label!="bound":
                            assert answer["window_id"]==window and answer["pid"]==app.pid
                        assert any(e.get("label",e.get("name"))=="Capture marker" for e in answer["elements"])
                    size=len(json.dumps(result["content"],separators=(",",":"),ensure_ascii=False).encode())
                    if attempt==0:
                        cold_ms=round((end-start)*1000,3)
                        warm=[]
                    else:
                        warm.append(round((end-t)*1000,3))
                active=memory(client)
                if label=="buttons":
                    wrong=client.rpc("tools/call",{"name":"window_buttons","arguments":{"pid":os.getpid(),"window_id":window}})
                    assert wrong.get("isError") and "Capture marker" not in str(wrong)
                    assert client.tool("list_sessions")["structuredContent"]["sessions"]==[]
                    assert client.tool("window_buttons",**params)==result
                    assert client.rpc("tools/list",{})["tools"]==schema
                row=dict(route=label,round=iteration+1,init_ms=init_ms,ready_ms=ready_ms,
                         cold_ms=cold_ms,warm_ms=warm,content_bytes=size,discovery=before,active=active)
                rows.append(row)
                args.out.write_text(json.dumps(rows,indent=2)+"\n",encoding="utf8")
    for label,_,_ in routes:
        runs=[r for r in rows if r["route"]==label]
        print(label,{k:statistics.median(r[k] for r in runs)
                     for k in ("init_ms","ready_ms","cold_ms","content_bytes")},
              "warm",statistics.median(x for r in runs for x in r["warm_ms"]),
              "USS",*[statistics.median(r[k]["uss_mib"] for r in runs)
                       for k in ("discovery","active")],flush=True)

with tempfile.TemporaryDirectory() as folder:
    exe=Path(folder)/"WbLiteFixture.exe"
    subprocess.run([csc,"/nologo","/r:System.Drawing.dll","/r:System.Windows.Forms.dll",
                    "/out:"+str(exe),fixture],check=True,creationflags=subprocess.CREATE_NO_WINDOW)
    with subprocess.Popen([exe],stdout=subprocess.PIPE,text=True,creationflags=subprocess.CREATE_NO_WINDOW) as app:
        try:
            window=int(app.stdout.readline())
            assert window
            print("Fixture ready",flush=True)
            run(app,window)
            if args.wait:
                print("Waiting for second client",flush=True)
                app.wait(timeout=130)
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(5)
