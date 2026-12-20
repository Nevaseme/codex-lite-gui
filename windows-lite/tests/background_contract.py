"""Check the complete standard and denied discovery protocols, using no desktop data."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument("engine",type=Path)
parser.add_argument("native",type=Path)
args=parser.parse_args()
engine=args.engine.resolve(strict=True)
native=args.native.resolve(strict=True)
if "WINDOWS_BACKGROUND_POLICY" in os.environ:
    raise SystemExit("Run on an unmanaged test setup only")

def query(argv,env,requests):
    packets=("\n".join(json.dumps({"jsonrpc":"2.0",**p}) for p in requests)+"\n").encode()
    result=subprocess.run(argv,input=packets,stdout=subprocess.PIPE,timeout=15,check=True,
                          env=env,creationflags=subprocess.CREATE_NO_WINDOW)
    return [json.loads(s) for s in result.stdout.splitlines()]

base=[str(engine)]
wrapper=[str(native),"--server",str(engine)]
for protocol in ("2025-11-25","2025-06-18","2025-03-26","2024-11-05","future"):
    discovery=[
        {"method":"server/discover","id":0,"params":{}},
        {"method":"initialize","id":1,"params":{"protocolVersion":protocol,
          "capabilities":{},"clientInfo":{"name":"local-contract","version":"1"}}},
        {"method":"notifications/initialized"},
        {"method":"tools/list","id":'日本語\\" \n'},
    ]
    first=query(base,os.environ,discovery)
    second=query(wrapper,os.environ,discovery)
    extra=second[-1]["result"]["tools"].pop()
    assert extra["name"]=="window_buttons"
    assert first==second
    with tempfile.TemporaryDirectory() as tmp:
        env={**os.environ,"WINDOWS_BACKGROUND_POLICY":str(Path(tmp)/"unavailable.json")}
        assert query(base,env,discovery)==query(wrapper,env,discovery)
    packets=discovery+[
        {"method":"ping","id":2},
        {"method":"tools/call","id":3,"params":{"name":"list_sessions","arguments":{}}},
        {"method":"ping","id":4,"params":{"padding":"L"*131072}},
        {"method":"tools/list","id":5,"params":{}},
    ]
    results=query(wrapper,os.environ,packets)
    assert len(results)==7
    # Requests were pipelined. The native and delegated replies may interleave.
    by_id={response["id"]:response for response in results}
    assert len(by_id)==len(packets)-1
    assert by_id[5]["result"]==by_id[discovery[-1]["id"]]["result"]
    assert by_id[3]["result"]["structuredContent"]=={"sessions":[]}
    assert by_id[4]=={"jsonrpc":"2.0","id":4,"result":{}}
print("PASS 5 protocol offers, full standard catalog + 1, managed denial, handshake, handoff, oversized input and trailing catalog")
