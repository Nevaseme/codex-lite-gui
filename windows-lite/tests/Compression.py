"""Windows. Run from project root. Uses only checked-in sources and fixtures.
Python 3.14. Git for Windows libzstd. Optional lz4 and brotli Python wheels.
No training data, dictionary or conversation is persisted.
"""
import ctypes as c
import os
import sys
import time
import statistics
import subprocess
from pathlib import Path

if __name__ != "__main__":
    raise ImportError("Run this benchmark as a script from the repository root")

if len(sys.argv) == 1:
    for kb in [0,8,32,64]:
        subprocess.run([sys.executable,__file__,str(kb)],check=True)
    raise SystemExit
kb = int(sys.argv[1])
if kb not in (0, 8, 32, 64):
    raise SystemExit("Pass a dictionary size of 0, 8, 32 or 64 KiB")
dll=Path(os.environ["ProgramFiles"])/"Git"/"mingw64"/"bin"/"libzstd.dll"
lib=c.CDLL(str(dll))
S,P,I=c.c_size_t,c.c_void_p,c.c_int
def fn(name, result, *args):
    f=getattr(lib,name)
    f.argtypes=args
    f.restype=result
    return f
def ok(n):
    if error(n):
        raise ValueError(fn("ZSTD_getErrorName",c.c_char_p,S)(n))
    return n
error=fn("ZSTD_isError", I, S)
class Mem(c.Structure):
    _fields_=[("cb",c.c_ulong),("faults",c.c_ulong)]+[(k,S) for k in
        "peak ws q1 q2 q3 q4 pagefile maxpage private".split()]
mem=c.windll.psapi.GetProcessMemoryInfo
mem.argtypes=[P,P,c.c_ulong]
def ram():
    m=Mem()
    if not mem(-1, c.byref(m), c.sizeof(m)):
        raise OSError()
    return m

def blocks(data,n):
    return [data[i:i+n] for i in range(0,len(data)-n+1,n)]

# Match command output consisting of source extracts and structured logs.
# Disjoint train and evaluation file lists, deterministic sampling.
train=sorted(Path('crates/app/src/host').rglob('*.rs'))
train+=sorted(Path('crates/ui/src/thread').rglob('*.rs'))
train+=[Path("fixtures/sessions/explain.jsonl")]
holdout=[Path('crates/app/src/lib.rs'),Path('crates/ui/src/thread.rs'),Path('fixtures/readback.jsonl')]
assert set(train).isdisjoint(holdout)
samples=[b for p in train for b in blocks(p.read_bytes(),2048)]
raw=b"".join(samples)
sizes=(S*len(samples))(*(len(b) for b in samples))
print(f"dict {kb} KiB  zstd {fn('ZSTD_versionNumber',I)()}  train {len(samples)} blocks, {len(raw)} B")
if kb:
    buf=c.create_string_buffer(kb*1024)
    train_fn=fn("ZDICT_trainFromBuffer",S,P,S,P,P,c.c_uint)
    start=ram()
    cpu=time.process_time_ns()
    wall=time.perf_counter_ns()
    n=ok(train_fn(buf,len(buf),raw,sizes,len(samples)))
    end=ram()
    print("train %.1f ms wall %.1f ms processCPU, additional peak WS %.2f MiB, peak commit %.2f MiB" % (
        (time.perf_counter_ns()-wall)/1e6,(time.process_time_ns()-cpu)/1e6,
        (end.peak-start.peak)/1048576,(end.maxpage-start.maxpage)/1048576))
    cd=fn('ZSTD_createCDict',P,P,S,I)(buf,n,1)
    dd=fn('ZSTD_createDDict',P,P,S)(buf,n)
    assert cd and dd
    print("dict buffers bytes",n,fn('ZSTD_sizeof_CDict',S,P)(cd),fn('ZSTD_sizeof_DDict',S,P)(dd))
cc=fn('ZSTD_createCCtx',P)()
dc=fn('ZSTD_createDCtx',P)()
assert cc and dc
if kb:
    compress=fn("ZSTD_compress_usingCDict",S,P,P,S,P,S,P)
    decompress=fn("ZSTD_decompress_usingDDict",S,P,P,S,P,S,P)
else:
    compress=fn("ZSTD_compressCCtx",S,P,P,S,P,S,I)
    decompress=fn("ZSTD_decompressDCtx",S,P,P,S,P,S)
buf=c.create_string_buffer(70000)
def encode(x):
    n=ok(compress(cc,buf,len(buf),x,len(x),cd if kb else 1))
    return c.string_at(buf,n)
def decode(x):
    n=ok(decompress(dc,buf,len(buf),x,len(x),dd) if kb else decompress(dc,buf,len(buf),x,len(x)))
    return c.string_at(buf,n)
def bench(name,bs,enc,dec):
    size=sum(map(len,bs))
    ec,dcost=[],[]
    for i in range(9):
        t=time.perf_counter_ns()
        encoded=[enc(b) for b in bs]
        t1=time.perf_counter_ns()
        plain=[dec(b) for b in encoded]
        t2=time.perf_counter_ns()
        assert plain==bs
        ec.append(t1-t)
        dcost.append(t2-t1)
    print(f"{name} {size} -> {sum(map(len,encoded))} B, {sum(map(len,encoded))/size:.2%}, median {statistics.median(ec)*1.048576/size:.2f}/{statistics.median(dcost)*1.048576/size:.2f} ms/MiB")
for count in [2048,32768]:
    for label,paths in [('source',holdout[:2]),('jsonl',holdout[2:])]:
        bs=[b for p in paths for b in blocks(p.read_bytes(),count)]
        bench(f"{label} {count} zstd",bs,encode,decode)
        if not kb:
            try:
                import lz4.block,brotli
            except ImportError:
                continue
            bench("LZ4",bs,lz4.block.compress,lz4.block.decompress)
            bench("Brotli 4",bs,lambda x:brotli.compress(x,quality=4),brotli.decompress)
print('contexts bytes',fn('ZSTD_sizeof_CCtx',S,P)(cc),fn('ZSTD_sizeof_DCtx',S,P)(dc))
for kind,ctx in [('CCtx',cc),('DCtx',dc)]+([('CDict',cd),('DDict',dd)] if kb else []):
    ok(fn('ZSTD_free'+kind,S,P)(ctx))
