"""Windows stdio discovery comparison. Never starts a Kiro turn."""
import argparse, csv, ctypes as ct, json, subprocess, time, sys, threading
from pathlib import Path
import psutil

def sample(pid):
    # PROCESS_MEMORY_COUNTERS_EX2 (Windows 11 22H2+, 64-bit)
    k = ct.WinDLL("kernel32", use_last_error=True)
    k.OpenProcess.restype = ct.c_void_p
    handle = ct.c_void_p(k.OpenProcess(0x410,0,pid))
    data = (ct.c_uint64 * 12)()
    data[0] = ct.sizeof(data)
    try:
        if not handle or not k.K32GetProcessMemoryInfo(handle,ct.byref(data),ct.sizeof(data)):
            raise ct.WinError(ct.get_last_error())
        if not data[10]:
            raise RuntimeError("No private working set counter")
        p = psutil.Process(pid)
        cpu = p.cpu_times()
        return [round(data[10]/1048576,3),round(data[9]/1048576,3),round(1000*(cpu.user+cpu.system),2)]
    finally:
        if handle: k.CloseHandle(handle)

def rpc(p,method,params,i=None):
    msg = dict(jsonrpc="2.0",method=method,params=params)
    if i is not None: msg["id"]=i
    p.stdin.write((json.dumps(msg)+"\n").encode())
    p.stdin.flush()
    if i is None: return
    while True:
        line=p.stdout.readline()
        if not line: raise RuntimeError(f"EOF at {method}")
        result=json.loads(line)
        if result.get("id")==i: return result

def test(cmd,version):
    start = time.perf_counter()
    with subprocess.Popen(cmd,stdin=-1,stdout=-1,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW) as p:
        limit=threading.Timer(30, p.kill)
        limit.start()
        try:
            discover=rpc(p,"server/discover",{},0)
            assert discover["error"]["code"]==-32601
            init=rpc(p,"initialize",dict(protocolVersion=version,capabilities={},clientInfo=dict(name="litebench",version="1")),"init")
            assert "result" in init, init
            rpc(p,"notifications/initialized",{})
            tools=rpc(p,"tools/list",{},2)
            assert len(tools["result"]["tools"]) > 0
            resources=rpc(p,"resources/list",{},5)
            templates=rpc(p,"resources/templates/list",{},6)
            assert resources['result']=={'resources':[]}
            assert rpc(p,'ping',{},7)['result']=={}
            ms=round((time.perf_counter()-start)*1000,2)
            time.sleep(1)
            tree=[psutil.Process(p.pid),*psutil.Process(p.pid).children(recursive=True)]
            stats=[round(sum(row),3) for row in zip(*(sample(c.pid) for c in tree))]
            if "--kiro-stdio" in cmd and any(c.name().lower() not in ("conhost.exe","openconsole.exe") for c in tree[1:]):
                raise AssertionError("unexpected child before first tool request")
            t=time.perf_counter()
            # Uses a deliberately nonexistent in-memory session. No login, CLI or model.
            probe=rpc(p,"tools/call",{"name":"kiro_session_state","arguments":{"session_id":"lite-test-missing"}},3)
            assert probe.get("result",{}).get("isError") is True
            response=rpc(p,"lite/unknownProbe",{},4)
            assert response["error"]["code"]==-32601
            assert rpc(p,"tools/list",{},2)==tools
            elapsed=round((time.perf_counter()-t)*1000,2)
            tree=[psutil.Process(p.pid),*psutil.Process(p.pid).children(recursive=True)]
            stats.extend([elapsed,len(tree)-1,round(sum(sample(c.pid)[0] for c in tree),3)])
            return [init["result"],tools["result"],templates["result"],probe["result"]],[ms,*stats]
        finally:
            p.stdin.close()
            try:
                p.wait(timeout=12)
            finally:
                limit.cancel()
                if p.poll() is None: p.kill()
            if sys.exc_info()[0] is None:
                assert p.returncode==0,p.returncode

if __name__=="__main__":
    a=argparse.ArgumentParser()
    a.add_argument("node")
    a.add_argument("entry")
    a.add_argument("--aot")
    a.add_argument("--rust")
    a.add_argument("--runs",type=int,default=3)
    args=a.parse_args()
    commands={"Node":[args.node,args.entry]}
    if args.aot: commands['Bun-AOT']=[args.aot]
    if args.rust: commands['Rust']=[args.rust,'--kiro-stdio',args.node,args.entry]
    if args.rust and args.aot:
        commands["Rust+AOT"]=[args.rust,'--kiro-stdio',args.node,args.entry,str(Path(args.aot).resolve())]
    report=csv.writer(sys.stdout,lineterminator="\n")
    report.writerow(['run','runtime','ready_ms','private_MiB','commit_MiB','cpu_ms','forward_ms','children','after_call_MiB'])
    expected=None
    for n in range(args.runs):
        for name in (list(commands) if n%2==0 else list(commands)[::-1]):
            catalog,values=test(commands[name],"2025-11-25")
            if expected is None:
                expected=catalog
            assert catalog==expected,name
            report.writerow([n+1,name,*values])
            sys.stdout.flush()
