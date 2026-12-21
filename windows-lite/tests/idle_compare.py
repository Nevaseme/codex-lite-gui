"""Compare the idle brokers against the same offline fixture, with no app windows."""
import argparse
import csv
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import psutil


def run(binpath, fixture, delay):
    with tempfile.TemporaryDirectory(prefix="il-",dir=Path.cwd()/"target") as folder:
        root = Path(folder).resolve()
        for name in ("local", "app", "home"):
            (root / name).mkdir()
        env = dict(os.environ, LOCALAPPDATA=str(root/"local"), APPDATA=str(root/"app"),
                   CODEX_HOME=str(root/"home"), CODEX_BIN=str(fixture))
        params = dict(env=env, cwd=root, creationflags=subprocess.CREATE_NO_WINDOW)
        with subprocess.Popen([binpath, "--serve"], **params) as proc:
            try:
                for _ in range(80):
                    if proc.poll() is not None:
                        raise RuntimeError("fixture server exited")
                    if list((root/"local"/"CodexLite").glob("*.sock")):
                        break
                    time.sleep(.1)
                time.sleep(1)
                state = json.loads(subprocess.check_output([binpath, "status"], **params))
                assert state["ready"] and state["pid"] == proc.pid and not state["clients"]
                time.sleep(.4)
                ps = psutil.Process(proc.pid)
                before = ps.num_ctx_switches().voluntary
                start = sum(ps.cpu_times()[:2])
                time.sleep(delay)
                switches = ps.num_ctx_switches().voluntary - before
                cpu = sum(ps.cpu_times()[:2]) - start
                t = time.perf_counter()
                subprocess.run([binpath, "quit"], check=True, **params, stdout=subprocess.DEVNULL)
                proc.wait(timeout=8)
                return switches, round(1000*cpu, 3), round((time.perf_counter()-t)*1000, 1)
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=5)


if __name__ == "__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("fixture",type=Path)
    parser.add_argument("build",nargs="+",type=Path)
    parser.add_argument("--seconds",type=int,default=10)
    args=parser.parse_args()
    writer=csv.writer(sys.stdout,lineterminator="\n")
    writer.writerow(["build","seconds","context_switches","cpu_ms","quit_ms"])
    for b in args.build:
        writer.writerow([b.name,args.seconds,*run((b/"codex-session.exe").resolve(),
                                                args.fixture.resolve(),args.seconds)])
        sys.stdout.flush()
