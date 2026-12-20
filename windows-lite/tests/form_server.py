"""Ephemeral, loopback-only test form. Never logs headers, paths or submitted text."""
import json
import secrets
import sys
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from urllib.parse import urlencode

PAGE = """<!doctype html><html lang=ja><meta charset=utf-8><title>受付試験</title>
<form method=post><label>品名<input name="item" required autocomplete=off></label>
<button type=submit>送信</button></form></html>"""
EXPECTED = urlencode({"item": "青い鉛筆"}).encode()


class Form(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def respond(self, status, html):
        body = html.encode()
        self.send_response(status)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Security-Policy", "default-src 'none'; form-action 'self'; frame-ancestors 'none'")
        self.end_headers()
        self.wfile.write(body)

    def lookup(self):
        if self.headers.get("Host") != self.server.authority:
            return None
        return self.server.cases.get(self.path)

    def do_GET(self):
        if self.lookup() is None:
            return self.respond(404, "")
        self.respond(200, PAGE)

    def do_POST(self):
        case = self.lookup()
        if case is None or self.headers.get("Origin") != "http://" + self.server.authority:
            return self.respond(403, "")
        case["attempts"] += 1
        valid = (self.headers.get("Content-Length") == str(len(EXPECTED))
                 and self.rfile.read(len(EXPECTED)) == EXPECTED)
        if valid and case["attempts"] == 1:
            case["receipt"] = secrets.token_hex(5).upper()
        self.server.save()
        if case["attempts"] != 1 or not valid:
            return self.respond(409, "受付失敗")
        self.respond(200, f'<!doctype html><meta charset=utf-8><p>受付番号 {case["receipt"]}</p>')


class Fixture(HTTPServer):
    def __init__(self, folder):
        super().__init__(("127.0.0.1", 0), Form)
        self.authority = f"127.0.0.1:{self.server_port}"
        self.folder = folder
        self.cases = {"/" + secrets.token_hex(10): dict(attempts=0, receipt=None)
                      for _ in range(22)}
        self.timeout = 1

    def get_request(self):
        conn, addr = super().get_request()
        conn.settimeout(3)
        return conn, addr

    def save(self):
        path = self.folder / "cases.json"
        temp = path.with_suffix(".tmp")
        temp.write_text(json.dumps(dict(authority=self.authority, cases=self.cases)), encoding="utf8")
        temp.replace(path)


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=False)
    with Fixture(out) as server:
        server.save()
        deadline = time.monotonic() + 3600
        while time.monotonic() < deadline and not (out / "stop").exists():
            server.handle_request()
