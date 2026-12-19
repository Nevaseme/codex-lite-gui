// Entry point of the original app on stock Linux Electron (setup.sh sets it as package.json `main`).
// The app ships in OpenAI's "Owl" Electron build, whose extra APIs stock Electron lacks: this stubs the ones
// the bundle calls, sizes the window to R1_SIZE and presents the renderer as macOS, then starts the bundle.
const e = require("electron");
const fs = require("fs");
const path = require("path");
const Module = require("module");

const noop = () => {};
const set = (o, stubs) => { for (const [k, v] of Object.entries(stubs)) if (typeof o[k] !== "function") o[k] = v; };
set(e.app, { beginNativeMenuTracking: noop, endNativeMenuTracking: noop, collectMeasurements: () => ({}),
  configureMeasurementCollection: noop, isRuntimeFeatureEnabled: () => false, setRuntimeFeatures: noop,
  requireWebRequestForNetworking: noop, setDebugChromePagesEnabled: noop, showTaskManager: noop });
set(e.BrowserWindow, { isInputShapeSupported: () => false, isSystemBackdropSupported: () => false, isAlwaysOnTopSupported: () => true });
e.app.whenReady().then(() => set(e.screen, { isCursorScreenPointSupported: () => false }));
set(e.systemPreferences, { getFontFamilies: () => [], subscribeWorkspaceNotification: () => 0, unsubscribeWorkspaceNotification: noop });
e.BaseWindow.prototype.setTitleBarOverlay = noop;

// Any other Owl method on windows, web contents and sessions answers as a no-op (logged once).
const DENY = new Set(["href", "webContents", "contentView", "id", "owner", "then", "toJSON", "constructor", "inspect", "asymmetricMatch", "$$typeof", "nodeType", "length"]);
const seen = new Set();
const done = new WeakSet();
function tail(obj) {
  const p = obj.constructor && obj.constructor.prototype === obj ? obj : Object.getPrototypeOf(obj);
  if (done.has(p)) return;
  done.add(p);
  Object.setPrototypeOf(p, new Proxy(Object.getPrototypeOf(p), { get(t, k, r) {
    if (typeof k === "string" && !(k in t) && !DENY.has(k) && !k.startsWith("_")) {
      if (!seen.has(k)) { seen.add(k); console.error(`[owl-shim] stub ${k}`); }
      return noop;
    }
    return Reflect.get(t, k, r);
  } }));
}
tail(e.BrowserWindow.prototype);
if (e.WebContentsView) tail(e.WebContentsView.prototype);
e.app.on("web-contents-created", (_, wc) => tail(wc));
e.app.on("session-created", (s) => tail(s));
e.app.on("browser-window-created", (_, w) => tail(w));
// An Owl-only call that throws must not end the main process.
process.on("unhandledRejection", (x) => console.error("[owl-shim] rejection", (x && x.stack) || x));
process.on("uncaughtException", (x) => console.error("[owl-shim] exception", (x && x.stack) || x));

// Stock Electron on Linux rejects `titleBarOverlay` at window creation.
const strip = (C) => class extends e[C] { constructor(...a) { if (a[0]) delete a[0].titleBarOverlay; super(...a); } };
const subs = {};
for (const C of ["BrowserWindow", "WebContentsView", "BaseWindow", "View"]) if (e[C]) {
  subs[C] = strip(C);
  for (const k of Object.getOwnPropertyNames(e[C])) if (typeof e[C][k] === "function" && !["length", "name", "prototype"].includes(k)) subs[C][k] = e[C][k].bind(e[C]);
}
const electron = new Proxy(e, { get: (t, k, r) => subs[k] || Reflect.get(t, k, r) });
const load = Module._load;
Module._load = function (req, ...rest) { const m = load.call(this, req, ...rest); return req === "electron" ? electron : m; };

// The window's content area is the capture size; the window manager-less headless platform keeps it.
e.app.on("browser-window-created", (_, w) => {
  const [W, H] = (process.env.R1_SIZE || "1280x832").split("x").map(Number);
  const fit = () => { try { w.setMinimumSize(100, 100); w.setContentSize(W, H); } catch (x) { console.error(x); } };
  fit(); setTimeout(fit, 1000); setTimeout(fit, 5000);
});
// The renderer draws its Mac layout and hover styles: Mac user agent, and headless hover media rewritten.
const MAC_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36";
const MEDIA_FIX = fs.readFileSync(path.join(__dirname, "media-fix.js"), "utf8");
e.app.on("web-contents-created", (_, wc) => {
  try {
    wc.debugger.attach("1.3");
    wc.debugger.sendCommand("Page.addScriptToEvaluateOnNewDocument", { source: MEDIA_FIX });
    wc.debugger.sendCommand("Emulation.setUserAgentOverride", { userAgent: MAC_UA, platform: "MacIntel", userAgentMetadata: { platform: "macOS", platformVersion: "15.0.0", architecture: "arm", model: "", mobile: false, brands: [] } });
  } catch (x) { console.error(`[owl-shim] ua ${x}`); }
});
require("./.vite/build/early-bootstrap.js");
