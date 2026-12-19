#!/bin/bash
# Linux port of ../run.sh: starts the original app (prepared by setup.sh in $R) headless in the background,
# with a fresh profile, on the fixture mock app-server and the loopback backend stub: `run.sh <theme>`.
# The app gets no network apart from 127.0.0.1. stop.sh ends the processes.
# Env: R (default /tmp/cgx-route1-linux), PORT CDP port, STUB_PORT, R1_SIZE window content size (1280x832).
# MOCK_INJECT: each JSON line appended to $R/app/inject.jsonl reaches the app as an app-server message.
# R1_AUTH_FILE: copies an approved Codex auth.json into the fresh CODEX_HOME (real-account capture).
# R1_REAL_CLI: uses the real Codex CLI as app-server instead of the fixture mock (real-account capture).
# CODEX_APP_SERVER_WS_URL: moves the durable host off wss://codex-cloud-backend.chatgpt.com/ onto a
# test-owned loopback WebSocket (e.g. ws://127.0.0.1:PORT/).
set -eu
THEME=${1:?usage: run.sh dark|light}
R=${R:-/tmp/cgx-route1-linux}
PORT=${PORT:-29601}
STUB_PORT=${STUB_PORT:-4791}
# The durable host's WebSocket, redirected by setup.sh to loopback (ws-app-server.mjs replays fixtures).
WS_PORT=${WS_PORT:-47931}
here=$(cd "$(dirname "$0")" && pwd)
route1=$here/../..
D=$R/app
R="$R" PORT="$PORT" "$here/stop.sh"
rm -rf "$R/prof" "$D"
mkdir -p "$R/prof/home" "$R/prof/codex-home" "$R/prof/userdata" "$R/prof/xdg" "$D/mock/linux"
cp "$here/codex" "$route1/app/seed.mjs" "$D/"
ln -s "$route1/../../fixtures" "$D/mock/fixtures"
cp "$route1/linux/mock-app-server.mjs" "$D/mock/linux/"
cp "$here/ws-app-server.mjs" "$D/mock/"
cp "$route1/backend-stub.mjs" "$route1/oracle.json" "$route1/../../refs/interactions/mobile-mfa.json" "$D/mock/"
[ -f "$R/cert.pem" ] || openssl req -x509 -newkey rsa:2048 -nodes -keyout "$R/key.pem" -out "$R/cert.pem" -days 30 -subj /CN=127.0.0.1 2>/dev/null
# The fixture threads ran in /tmp/cgx-mac/proj: a git repository whose working tree holds the subtract change.
P=/tmp/cgx-mac/proj
rm -rf "$P"
mkdir -p "$P/src"
printf 'def add(a, b):\n    return a + b\n' >"$P/src/math.py"
printf 'print("Hello, world")\n' >"$P/hello.py"
git -C "$P" init -q
git -C "$P" add -A
git -C "$P" -c user.name=Demo -c user.email=user@example.com commit -qm "Initial commit"
printf 'def add(a, b):\n    return a + b\n\n\ndef subtract(a, b):\n    return a - b\n' >"$P/src/math.py"
node "$D/seed.mjs" "$D/mock/oracle.json" "$R/prof/codex-home"
# R1_REAL_CLI: the app-server is the real Codex CLI, so the app reports the approved account and the
# durable host authenticates against the real cloud. Default is the fixture mock.
cli="$D/codex"
[ -n "${R1_REAL_CLI:-}" ] && cli="$R/codex-cli/codex"
# R1_AUTH_FILE: an approved Codex session copied into the fresh CODEX_HOME, for a real-account capture.
if [ -n "${R1_AUTH_FILE:-}" ]; then
  install -m 600 "$R1_AUTH_FILE" "$R/prof/codex-home/auth.json"
fi
R1_ORACLE="$D/mock/oracle.json" TLS_KEY="$R/key.pem" TLS_CERT="$R/cert.pem" STUB_LOG="$D/stub.log" \
  setsid node "$D/mock/backend-stub.mjs" "$STUB_PORT" >"$D/stub.out" 2>&1 </dev/null &
setsid node "$D/mock/ws-app-server.mjs" "$WS_PORT" "$D/codex" >"$D/ws.out" 2>&1 </dev/null &
sleep 1
env -i PATH="$(dirname "$(command -v node)"):/usr/bin:/bin" USER="$USER" LOGNAME="$USER" TZ=America/Los_Angeles TMPDIR=/tmp LANG=en_US.UTF-8 \
  HOME="$R/prof/home" XDG_CONFIG_HOME="$R/prof/xdg" CODEX_HOME="$R/prof/codex-home" CODEX_ELECTRON_USER_DATA_PATH="$R/prof/userdata" \
  ${CODEX_APP_SERVER_WS_URL:+CODEX_APP_SERVER_WS_URL="$CODEX_APP_SERVER_WS_URL"} CODEX_CLI_PATH="$cli" REAL_CODEX="$R/codex-cli/codex" R1_SIZE="${R1_SIZE:-1280x832}" STUB_PORT="$STUB_PORT" R1_THEME="$THEME" \
  setsid "$R/electron/ChatGPT" --ozone-platform=headless --no-sandbox --remote-debugging-port="$PORT" --remote-debugging-address=127.0.0.1 \
  --user-data-dir="$R/prof/userdata" --force-device-scale-factor=2 --num-raster-threads=1 --disable-checker-imaging --disable-partial-raster \
  --disable-gpu --disable-gpu-compositing --disable-gpu-rasterization \
  --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling \
  --ignore-certificate-errors '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1' \
  >"$D/app.log" 2>&1 </dev/null &
echo "app starting on CDP $PORT"
