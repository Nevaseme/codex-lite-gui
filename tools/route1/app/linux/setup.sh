#!/bin/bash
# Prepares the original desktop app to run on Linux, in $R (default /tmp/cgx-route1-linux):
#   setup.sh <ChatGPT-darwin-arm64-<version>.zip>
# The zip is the Mac build from https://persistent.oaistatic.com/codex-app-prod/appcast.xml. Its app.asar runs
# in the stock Linux Electron of the same Chromium major (ELECTRON), with better-sqlite3 and node-pty rebuilt
# for it and four patches (owl-shim.js, Mac platform in the preload and in getSystemInfo, no Owl shell check).
# CLI is the Linux codex CLI release of the app's bundled CLI. Re-running skips the steps already done.
set -eu
ZIP=$(realpath "${1:?usage: setup.sh <ChatGPT-darwin-arm64-version.zip>}")
R=${R:-/tmp/cgx-route1-linux}
ELECTRON=${ELECTRON:-46.0.0-alpha.5}
CLI=${CLI:-rust-v0.174.0-alpha.9}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$R/dl"

# Electron reports app.isPackaged only when its binary is not named `electron`; unpackaged, the app loads a dev server.
if [ ! -x "$R/electron/ChatGPT" ]; then
  curl -fsSL -o "$R/dl/electron.zip" "https://github.com/electron/electron/releases/download/v$ELECTRON/electron-v$ELECTRON-linux-x64.zip"
  mkdir -p "$R/electron" && unzip -q -o "$R/dl/electron.zip" -d "$R/electron"
  mv "$R/electron/electron" "$R/electron/ChatGPT"
fi
if [ ! -x "$R/codex-cli/codex" ]; then
  mkdir -p "$R/codex-cli"
  curl -fsSL "https://github.com/openai/codex/releases/download/$CLI/codex-x86_64-unknown-linux-musl.tar.gz" | tar -xz -C "$R/codex-cli"
  mv "$R/codex-cli/codex-x86_64-unknown-linux-musl" "$R/codex-cli/codex"
fi

A=$R/asar
if [ ! -f "$A/owl-shim.js" ]; then
  rm -rf "$A" "$R/dl/ChatGPT.app"
  unzip -q -o "$ZIP" 'ChatGPT.app/Contents/Resources/app.asar' 'ChatGPT.app/Contents/Resources/app.asar.unpacked/*' -d "$R/dl"
  npx -y @electron/asar extract "$R/dl/ChatGPT.app/Contents/Resources/app.asar" "$A"
  # Since 26.1123 the renderer ships as Resources/webview.asar; older builds keep webview/ inside app.asar.
  # Unpacked, early-bootstrap reads <app root>/webview, so the split renderer extracts there.
  if unzip -Z1 "$ZIP" | grep -qx 'ChatGPT.app/Contents/Resources/webview.asar'; then
    unzip -q -o "$ZIP" 'ChatGPT.app/Contents/Resources/webview.asar' -d "$R/dl"
    # The archive's paths start at webview/, so extract into the app root.
    npx -y @electron/asar extract "$R/dl/ChatGPT.app/Contents/Resources/webview.asar" "$A"
  fi
  [ -d "$A/webview" ] || { echo "setup.sh: no renderer webview/ in app.asar or webview.asar" >&2; exit 1; }
  # Native modules: the bundle's are Mac builds. better-sqlite3 still calls V8 APIs that Electron 46 renamed.
  N=$R/natives
  mkdir -p "$N"
  ( cd "$N" && echo '{"name":"natives","version":"1.0.0"}' >package.json &&
    npm i --ignore-scripts "better-sqlite3@$(jq -r .version "$A/node_modules/better-sqlite3/package.json")" \
      "node-pty@$(jq -r .version "$A/node_modules/node-pty/package.json")" >/dev/null )
  sed -i 's/((obj)->GetPrototypeV2())/((obj)->GetPrototype())/; s/(info).HolderV2()/(info).Holder()/' "$N/node_modules/better-sqlite3/src/util/macros.cpp"
  for m in better-sqlite3 node-pty; do
    ( cd "$N/node_modules/$m" && npx -y node-gyp rebuild --target="$ELECTRON" --dist-url=https://electronjs.org/headers --runtime=electron -j 8 >/dev/null )
    mkdir -p "$A/node_modules/$m/build/Release"
    cp "$N/node_modules/$m/build/Release/"*.node "$A/node_modules/$m/build/Release/"
  done
  B=$A/.vite/build
  # The Owl shell check fails on stock Electron; owl-shim.js stubs the Owl APIs the bundle calls instead.
  sed -i 's/"function"!=typeof o.app.showTaskManager/!1/' "$B"/early-bootstrap-*.js
  # The renderer draws its Mac layout from getSystemInfo and the preload's process.platform.
  sed -i 's/async getSystemInfo(){return{platform:process.platform,/async getSystemInfo(){return{platform:"darwin",/' "$B"/early-bootstrap-*.js
  grep -q 'getSystemInfo(){return{platform:"darwin"' "$B"/early-bootstrap-*.js || { echo "setup.sh: getSystemInfo patch missed" >&2; exit 1; }
  node -e '
    const fs = require("fs"), [fix, preload] = process.argv.slice(1);
    const src = fs.readFileSync(preload, "utf8").replace(/process\.platform/g, "\"darwin\"");
    fs.writeFileSync(preload, `try { require("electron").webFrame.executeJavaScript(${JSON.stringify(fs.readFileSync(fix, "utf8"))}); } catch (e) { console.error(e); }\n${src}`);
  ' "$here/../../linux/media-fix.js" "$B/preload.js"
  # The durable host's cloud WebSocket URL is compiled into the bundle; point it at the loopback
  # fixture server (run.sh starts it), so the durable connection replays fixtures instead of the
  # cloud. R1_DURABLE_WS overrides the URL, and an empty value keeps the real cloud URL for an
  # account-backed capture. run.sh's WS_PORT must match the URL.
  ws=${R1_DURABLE_WS-ws://127.0.0.1:47931/}
  if [ -n "$ws" ]; then
    sed -i "s#wss://codex-cloud-backend.chatgpt.com/#$ws#g" "$B"/*.js
    grep -qF "$ws" "$B"/*.js || { echo "setup.sh: durable WebSocket URL patch missed" >&2; exit 1; }
  fi
  cp "$here/../../linux/media-fix.js" "$here/owl-shim.js" "$A/"
  jq '.main = "owl-shim.js"' "$A/package.json" >"$A/package.json.new" && mv "$A/package.json.new" "$A/package.json"
fi
ln -sfn "$A" "$R/electron/resources/app"
echo "ready: R=$R $here/run.sh dark|light"
