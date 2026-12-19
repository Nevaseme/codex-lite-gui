// Captures one reference from the original renderer served by server.mjs:
// `node tools/route1/capture.mjs <screen> <theme> <width> <height>` writes
// refs/<screen>/<theme>@<w>x<h>.png and .spec.json. The page runs in a fresh isolated context
// of the Mac's headless shell (Mac UA, America/Los_Angeles, en-US, native 2x), and reaches the
// state by clicking.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { openPage, isCaptureRequest } from "./chrome.mjs";

const SERVER = process.env.R1_SERVER || "http://127.0.0.1:4517";
const UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/155.0.0.0 Safari/537.36";
// R1_APP_CDP: capture the original desktop app (app.mjs) instead of the route1 server's page.
const APP = !!process.env.R1_APP_CDP;
// R1_INJECT: the mock app-server's MOCK_INJECT file (app/linux/run.sh: $R/app/inject.jsonl). Since 26.1120 the
// desktop no longer takes app-server traffic from window messages, so server messages go through the mock.
const INJECT = process.env.R1_INJECT;
const inject = (...messages) => fs.appendFileSync(INJECT, messages.map((m) => `${JSON.stringify(m)}\n`).join(""));
const NOW = Date.UTC(2026, 9, 15, 17, 0, 0);
// The clock and Math.random of preload-stub.js: relative times must not change between captures.
const CLOCK = `(() => {
  const RealDate = Date, t0 = performance.now(), now = () => Math.floor(${NOW} + performance.now() - t0);
  window.Date = class extends RealDate {
    constructor(...a) { super(...(a.length ? a : [now()])); }
    static now() { return now(); }
  };
  let seed = 42;
  Math.random = () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 2 ** 32);
})()`;
const read = (f) => fs.readFileSync(new URL(f, import.meta.url), "utf8");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// JS expression for the first visible element whose aria-label or first text line is `t`
// (menu items carry their shortcut on a second line).
const byText = (t, sel = "button,a,[role=button],[role=menuitem],[role=menuitemradio],[role=option],[role=tab],[role=link]") =>
  `[...document.querySelectorAll(${JSON.stringify(sel)})].find((e) => e.offsetParent !== null && ((e.getAttribute("aria-label") || "").trim() === ${JSON.stringify(t)} || e.innerText?.trim().split("\\n")[0].trim() === ${JSON.stringify(t)}))`;
// The Files tree rows are 28 px tall: with the folder open under `All files` (files state), its files follow it.
const TREE_ROW = { "notes.txt": 1, "other.txt": 2, "README.md": 3 };
const TREE_FOLDER_Y = 315;
async function openFile(d, name) {
  await d.clickAt(1110, TREE_FOLDER_Y + 28 * TREE_ROW[name]);
  await d.sleep(1500);
}
// The files that crates/app/tests/files_panel.rs writes, committed so that the tree lists them under `All files`
// and opens them as files rather than as changes. The app runs on this host (app/linux/run.sh).
const PANEL_FILES = {
  "README.md": "# Panel files\n\nThe **Files** tab renders Markdown.\n\n- find in the file\n- view the source\n- copy the Markdown\n\n```rust\nfn main() {}\n```\n",
  "notes.txt": "the first line\nanother line\nthe third line mentions the word the\nlast\n",
  "other.txt": "other\n",
};
function commitPanelFiles() {
  const proj = "/tmp/cgx-mac/proj", dir = path.join(proj, "cgx-b-panel-files");
  if (fs.existsSync(dir)) return;
  fs.mkdirSync(dir);
  for (const [name, text] of Object.entries(PANEL_FILES)) fs.writeFileSync(path.join(dir, name), text);
  execFileSync("git", ["-C", proj, "add", "cgx-b-panel-files"]);
  execFileSync("git", ["-C", proj, "-c", "user.name=Demo", "-c", "user.email=user@example.com", "commit", "-qm", "Add panel files"]);
}
const row = (prefix) => `[...document.querySelectorAll("nav [data-thread-title]")].find((e) => e.textContent.trim().startsWith(${JSON.stringify(prefix)}))`;

function driver(p, w, h) {
  const waitFor = async (expr, what = expr, ms = 30000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) if (await p.evaluate(`!!(${expr})`)) return;
    throw new Error(`timeout waiting for ${what}`);
  };
  const mouse = (type, x, y, extra = {}) => p.send("Input.dispatchMouseEvent", { type, x, y, ...extra });
  const hover = async (expr, what = expr) => {
    await waitFor(expr, what);
    const [x, y] = await p.evaluate(`(() => { const r = (${expr}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await mouse("mouseMoved", x, y);
    return [x, y];
  };
  const click = async (expr, what = expr) => {
    const [x, y] = await hover(expr, what);
    await mouse("mousePressed", x, y, { button: "left", clickCount: 1 });
    await mouse("mouseReleased", x, y, { button: "left", clickCount: 1 });
    await sleep(300);
  };
  const key = async (key, code = key, keyCode = 0, modifiers = 0) => {
    await p.send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode: keyCode, modifiers });
    await p.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: keyCode, modifiers });
  };
  const type = (text) => p.send("Input.insertText", { text });
  // The pointer rests on the empty titlebar centre, where nothing reacts to hover.
  const park = () => mouse("mouseMoved", Math.round(w * 0.6), 6);
  // A press at window coordinates, for content outside the page's DOM (the Files tree).
  const clickAt = async (x, y) => {
    await mouse("mouseMoved", x, y);
    await mouse("mousePressed", x, y, { button: "left", buttons: 1, clickCount: 1 });
    await sleep(50);
    await mouse("mouseReleased", x, y, { button: "left", clickCount: 1 });
    await sleep(300);
  };
  return { waitFor, hover, click, clickAt, key, type, park, sleep, evaluate: p.evaluate };
}

// Each state starts on a freshly loaded Home route.
const STATES = {
  home: async () => {},
  // A real-account Home with no fixture threads. Skip the account onboarding card if it shows;
  // it can appear between the reload and the first render, so poll instead of clicking once.
  "home-empty": async (d) => {
    for (let i = 0; i < 40; i++) {
      if (!(await d.evaluate(`document.body.innerText.includes("What type of work do you do")`))) break;
      await d.evaluate(`(() => { const b = [...document.querySelectorAll("button")].find((e) => (e.innerText || "").trim() === "Skip"); if (b) b.click(); })()`);
      await sleep(500);
    }
    await d.waitFor(`document.querySelector("[contenteditable=true],textarea") && !document.body.innerText.includes("What type of work do you do")`, "real home composer");
  },
  sidebar: async (d) => {
    await d.click(byText("Search"));
    // The Home composer keeps focus; the search field must have it before typing.
    await d.click(`document.querySelector("[cmdk-input]")`, "search field");
    await d.type("math");
    await d.waitFor(`document.querySelector("[cmdk-input]")?.value === "math"`, "search query");
    await d.waitFor(`(() => { const t = document.querySelector("[cmdk-list]")?.innerText ?? ""; return t.includes("subtract") && !t.includes("greeting"); })()`, "filtered results");
  },
  thread: async (d) => {
    await d.click(row("Add a subtract"));
    await d.waitFor(`document.body.innerText.includes("Worked for") && document.body.innerText.includes("View changes")`, "subtract thread");
  },
  // The subtract thread with s015's first command approval request pending in the composer.
  "thread-approval": async (d) => {
    await STATES.thread(d);
    await d.click(`document.querySelector(".ProseMirror")`, "composer");
    const data = JSON.parse(read("../../refs/interactions/s015.json")).steps[8].message;
    const { threadId, turnId } = data.request.params;
    // The desktop shows a request only for a running turn.
    if (INJECT) inject({ method: "turn/started", params: { threadId, turn: { id: turnId, items: [], status: "inProgress", error: null } } }, data.request);
    else await d.evaluate(`window.dispatchEvent(new MessageEvent("message", { data: ${JSON.stringify(data)} }))`);
    await d.waitFor(`document.body.innerText.includes("Allow once")`, "approval card");
  },
  // The subtract thread with its `Worked for` activity expanded, then its tool summary row too.
  "thread-worked": async (d) => {
    await STATES.thread(d);
    await d.click(byText("Worked for 17s"));
    await d.waitFor(`document.body.innerText.includes("Edited a file, read files, ran commands")`, "expanded activity");
  },
  "thread-tools": async (d) => {
    await STATES["thread-worked"](d);
    // The `Worked for` disclosure still animates; s015 waits 800 ms before the next click.
    await d.sleep(800);
    const before = await d.evaluate(`document.body.innerText.length`);
    // The summary row is a plain element; s015 clicks its text box, the innermost match.
    const label = "Edited a file, read files, ran commands";
    await d.click(`[...document.querySelectorAll("*")].filter((e) => e.offsetParent !== null && e.innerText?.trim() === ${JSON.stringify(label)}).at(-1)`, "tool summary row");
    await d.waitFor(`document.body.innerText.length > ${before}`, "expanded tool rows");
    // The rows grow open; shoot after the motion ends, as the port's 400 ms advance does.
    await d.sleep(800);
  },
  // The greeting chat after s008's bridge step: its final answer becomes a Python code block.
  "thread-code": async (d) => {
    await d.click(row("Change the greeting"));
    await d.waitFor(`document.body.innerText.includes("Edited hello.py")`, "greeting thread");
    const data = JSON.parse(read("../../refs/interactions/s008.json")).steps[1].message;
    if (INJECT) inject({ method: data.method, params: data.params });
    else await d.evaluate(`window.dispatchEvent(new MessageEvent("message", { data: ${JSON.stringify(data)} }))`);
    await d.waitFor(`!!document.querySelector('[data-markdown-copy="code-block"]')`, "code block");
  },
  // The Home composer with its focus, empty and with a typed draft.
  "composer-rest": async (d) => {
    await d.click(`document.querySelector(".ProseMirror")`, "composer");
  },
  "composer-typed": async (d) => {
    await d.click(`document.querySelector(".ProseMirror")`, "composer");
    await d.type("Refactor src/math.py");
  },
  composer: async (d) => {
    await d.click(`document.querySelector(".ProseMirror")`, "composer");
    // The draft survives a viewport change within one launch; start from an empty composer.
    await d.evaluate(`document.execCommand("selectAll"), document.execCommand("delete")`);
    await d.type("Refactor src/math.py");
    await d.click(`[...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && b.innerText.trim().startsWith("GPT-6 Astra"))`, "model picker");
    await d.waitFor(`document.querySelector("[role=menu]")`, "model menu");
  },
  // The sidebar's `Switch mode` dropdown (ChatGPT / Codex).
  "mode-menu": async (d) => {
    await d.click(`[...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && (b.getAttribute("aria-label") || "").startsWith("Switch mode"))`, "mode switch");
    await d.waitFor(`document.querySelector("[role=menu]")`, "mode menu");
  },
  diff: async (d) => {
    await STATES.thread(d);
    await d.click(byText("View changes"));
    // The hunk body does not render here (header row only); README explains why.
    await d.waitFor(`/Last [Tt]urn/.test(document.body.innerText)`, "diff panel");
  },
  // The Changes header's `Changes options` menu.
  "diff-menu": async (d) => {
    await STATES.diff(d);
    await d.click(byText("Changes options"));
    await d.waitFor(`document.body.innerText.includes("Copy git apply command")`, "Changes options menu");
  },
  settings: async (d) => {
    await d.click(byText("Open profile menu"));
    await d.click(byText("Settings"));
    // 26.1120 opens Settings on Account; General is one row down the grouped nav. A click before the
    // Account page has loaded is lost.
    await d.waitFor(`document.body.innerText.includes("Review your account details")`, "settings account");
    await d.sleep(1000);
    await d.click(byText("General"));
    await d.waitFor(`document.body.innerText.includes("Default permissions")`, "settings general");
  },
  "profile-menu": async (d) => {
    await d.click(byText("Open profile menu"));
    await d.waitFor(`[...document.querySelectorAll("[role=menu]")].some((m) => m.innerText.includes("Log out"))`, "profile menu");
  },
  "chat-options": async (d) => {
    // The button shows (and takes its width) only while its section title is hovered.
    await d.hover(`document.querySelector('[data-app-action-sidebar-section-heading=Recents] [class*="group/nav-section-title"]')`, "Recents title");
    await d.sleep(300);
    await d.click(byText("Chat sidebar options"));
    // 26.1029 says `Sort chats by`, 26.1120 `Sort by`; both end with `New section`.
    await d.waitFor(`document.querySelector("[role=menu]")?.innerText.includes("New section")`, "chat options menu");
  },
  // By keys: the pointer then rests on the titlebar without closing the submenu.
  "chat-options-organize": async (d) => {
    await STATES["chat-options"](d);
    await d.key("ArrowDown", "ArrowDown", 40);
    await d.key("ArrowRight", "ArrowRight", 39);
    await d.waitFor(`[...document.querySelectorAll("[role=menu]")].some((m) => m.innerText.includes("In one list"))`, "organize submenu");
  },
  "chat-options-sort": async (d) => {
    await STATES["chat-options"](d);
    await d.key("ArrowDown", "ArrowDown", 40);
    await d.key("ArrowDown", "ArrowDown", 40);
    await d.key("ArrowRight", "ArrowRight", 39);
    await d.waitFor(`[...document.querySelectorAll("[role=menu]")].some((m) => m.innerText.includes("Manual order"))`, "sort submenu");
  },
  automations: async (d) => {
    await d.click(byText("Scheduled"));
    await d.waitFor(`document.body.innerText.includes("Scheduled") && !document.body.innerText.includes("Loading scheduled")`, "automations page");
  },
  // The subtract thread's Files tab with `cgx-b-panel-files` open under `All files`. Since 26.1120 Files sits in
  // the side panel launcher's `More tools and shortcut options` menu. The tree is not in the page's DOM: wait by time.
  files: async (d) => {
    commitPanelFiles();
    await STATES.thread(d);
    await d.click(byText("Show tabs"));
    await d.click(byText("More tools and shortcut options"));
    await d.click(byText("Files"));
    await d.sleep(3000);
    await d.clickAt(1110, TREE_FOLDER_Y);
    await d.sleep(2500);
  },
  "files-markdown": async (d) => {
    await STATES.files(d);
    await openFile(d, "README.md");
    await d.click(byText("Hide files"));
  },
  "files-open": async (d) => {
    await STATES["files-markdown"](d);
    // `Open options` comes once the default app for the file resolves, slowly on a loaded host.
    await d.waitFor(byText("Open options"), "Open options", 120000);
    await d.click(byText("Open options"));
    await d.waitFor(`document.querySelector("[role=menu]")`, "Open menu");
  },
  // `notes.txt` pinned by a click in its text, then `other.txt`, which `README.md` replaces.
  "files-tabs": async (d) => {
    await STATES.files(d);
    await openFile(d, "notes.txt");
    await d.clickAt(900, 300);
    await openFile(d, "other.txt");
    await openFile(d, "README.md");
    await d.click(byText("Hide files"));
  },
  // `Find in file…` for `the`, then Enter. The app takes Ctrl+F on Linux; the route1 page gets the
  // `find-in-thread` host message, as ⌘F sends it.
  "files-find": async (d) => {
    await STATES.files(d);
    await openFile(d, "notes.txt");
    await d.click(byText("Hide files"));
    await d.clickAt(900, APP ? 160 : 300);
    if (APP) await d.key("f", "KeyF", 70, 2);
    else await d.evaluate(`import(window.__R1__.appShared).then((s) => Object.values(s).find((v) => typeof v?.dispatchHostMessage === "function").dispatchHostMessage({ type: "find-in-thread" }))`);
    await d.sleep(500);
    await d.type("the");
    await d.key("Enter", "Enter", 13);
    await d.sleep(500);
  },
  terminal: async (d) => {
    await STATES.thread(d);
    if (APP) {
      // The mock app-server answers a follow-up turn with the subtract session and never completes its
      // python3 check (MOCK_HOLD_COMMAND), so the command keeps running while the turn ends.
      await d.click(`document.querySelector(".ProseMirror")`, "composer");
      await d.type("Run the check again");
      await d.key("Enter", "Enter", 13);
      await d.waitFor(`(document.body.innerText.match(/Worked for \\d+s/g) ?? []).length >= 2 && !document.querySelector('button[aria-label="Stop"]')`, "the follow-up turn to end", 60000);
    } else {
      // server.mjs replays the subtract session's python3 check as still running (README).
      await d.waitFor(`fetch("/__r1/replay-running-command?sid=" + __R1__.sid).then(async (r) => (await r.text(), r.ok))`, "replay");
    }
    await d.waitFor(`[...document.querySelectorAll("button")].some((b) => b.getAttribute("aria-label") === "Stop all background terminals")`, "background terminal list");
    // The list lives in the thread summary panel (header `Summary`); its row opens the
    // `Background terminal` side tab. The panel slides in, so the row is clicked once it is hit.
    // A click while the turn's end re-renders the header is lost; it is repeated until the row is hit.
    const entry = `[...document.querySelectorAll("[data-slot=thread-summary-panel-item-group] button")].find((b) => b.innerText.trim().startsWith("python3"))`;
    const hit = `(() => { const b = ${entry}; if (!b) return false; const r = b.getBoundingClientRect(); return b.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })()`;
    for (let i = 0; ; i++) {
      await d.click(byText("Summary"));
      try {
        await d.waitFor(hit, "summary panel row", 10000);
        break;
      } catch (e) {
        if (i === 2) throw e;
      }
    }
    await d.click(entry, "background terminal row");
    await d.waitFor(`document.querySelector(".xterm") && [...document.querySelectorAll("[role=tab]")].some((t) => t.innerText.trim().startsWith("python3"))`, "background terminal tab");
  },
  mobile: async (d) => {
    await d.click(byText("Open profile menu"));
    await d.click(byText("Help"));
    await d.click(byText("Set up mobile"));
    await d.waitFor(`document.body.innerText.includes("Connect your phone to this Mac")`, "mobile setup");
  },
  // The step after `Get started`: server.mjs answers the MFA requirement (`required`) and the MFA
  // status (`mfa_enabled_v2: true`) from their recordings, so the allow-host step opens.
  "mobile-continuation": async (d) => {
    await STATES.mobile(d);
    await d.click(byText("Get started"));
    await d.waitFor(`document.body.innerText.includes("Allow devices to control this computer?")`, "mobile allow-host step");
  },
  // The public plugin catalog is a ChatGPT backend read (`/ps/plugins/home`) that offline mode
  // does not have, so this state is the page's own load failure.
  plugins: async (d) => {
    await d.click(byText("Plugins"));
    await d.waitFor(`document.body.innerText.includes("Failed to load plugins")`, "plugin directory");
  },
  skills: async (d) => {
    await STATES.plugins(d);
    await d.click(byText("Skills"));
    await d.waitFor(`document.body.innerText.includes("Extend Codex with task-specific skills") && document.body.innerText.includes("Recommended")`, "skill directory");
  },
  // `screenshotToCurrentChat` hands the selected PNG to the composer as an image data URL; an
  // image paste takes the same attachment path. The PNG is the s017 recording's image.
  screenshot: async (d) => {
    const png = JSON.parse(read("../../refs/interactions/s017.json")).steps[1].clipboard.pngDataUrl;
    await d.click(`document.querySelector(".ProseMirror")`, "composer");
    await d.evaluate(`(async () => {
      const t = new DataTransfer();
      t.items.add(new File([Uint8Array.from(atob(${JSON.stringify(png)}.split(",")[1]), (c) => c.charCodeAt(0))], "image.png", { type: "image/png" }));
      document.querySelector(".ProseMirror").dispatchEvent(new ClipboardEvent("paste", { clipboardData: t, bubbles: true, cancelable: true }));
    })()`);
    await d.waitFor(`[...document.images].some((i) => i.complete && i.naturalWidth === 2)`, "image attachment");
  },
};

// Blink phase and running animations depend on wall time, so they are fixed before the shot:
// finite animations jump to their end, infinite ones (spinners, shimmers) rest at t=0, and the
// caret is transparent (its blink phase is arbitrary in any still; the port draws its own).
const FREEZE = `(() => {
  for (const a of document.getAnimations()) {
    try {
      if (a.effect.getComputedTiming().endTime === Infinity) { a.pause(); a.currentTime = 0; } else a.finish();
    } catch {}
  }
  if (!document.getElementById("r1-freeze")) {
    const s = document.createElement("style");
    s.id = "r1-freeze";
    s.textContent = "*{caret-color:transparent!important}";
    document.head.append(s);
  }
})()`;
// An SVG <img> keeps the raster size its document got while the page was still laying out, and
// that differs between loads by a few levels at edges. Loading each one again (new URL fragment)
// on the still page renders it at its final size.
const RELOAD_SVG_IMAGES = `Promise.all([...document.images].filter((i) => /\\.svg([?#]|$)/.test(i.currentSrc)).map((i) => {
  i.src = i.currentSrc.replace(/#.*$/, "") + "#r1";
  return i.decode().catch(() => {});
}))`;
// Marks DOM mutations in page time; settle() reads how long the DOM has been quiet.
const WATCH_DOM = `(() => {
  if (window.__r1dom === undefined) {
    window.__r1dom = performance.now();
    new MutationObserver(() => (window.__r1dom = performance.now())).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  }
})()`;
// Text that CSS generates (::before/::after `content`, e.g. the composer placeholder) has no text
// node, so spec.js misses it. Each one is measured as a real span carrying the pseudo element's
// computed style (pseudo switched off meanwhile), after the screenshot; DOM state is restored.
const PSEUDO_TEXTS = `(() => {
  const r4 = (r) => [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 100) / 100);
  const off = document.createElement("style");
  off.textContent = ".r1-nopseudo::before,.r1-nopseudo::after{content:none!important}";
  document.head.append(off);
  const out = [];
  for (const el of document.body.querySelectorAll("*")) {
    if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    for (const which of ["before", "after"]) {
      const ps = getComputedStyle(el, "::" + which);
      const attr = /^attr\\(([^)]+)\\)$/.exec(ps.content);
      const text = attr ? el.getAttribute(attr[1].trim()) : /^"(.*)"$/s.exec(ps.content)?.[1];
      if (!text?.trim() || ps.display === "none" || ps.visibility === "hidden" || +ps.opacity === 0) continue;
      const span = document.createElement("span");
      for (const k of ps) span.style.setProperty(k, ps.getPropertyValue(k));
      span.style.content = "normal";
      span.textContent = text;
      el.classList.add("r1-nopseudo");
      which === "before" ? el.prepend(span) : el.append(span);
      const range = document.createRange();
      range.selectNodeContents(span.firstChild);
      for (const tr of range.getClientRects())
        if (tr.width && tr.height)
          out.push({ owner: [el.tagName.toLowerCase(), ...r4(el.getBoundingClientRect())], pseudo: which, text: text.trim().slice(0, 200), rect: r4(tr), font: ps.fontWeight + " " + ps.fontSize + "/" + ps.lineHeight + " " + ps.fontFamily, color: ps.color });
      span.remove();
      el.classList.remove("r1-nopseudo");
    }
  }
  off.remove();
  return out;
})()`;

export async function capture(screen, theme, w, h, outDir = new URL("../../refs/", import.meta.url).pathname) {
  if (!STATES[screen]) throw new Error(`unknown screen ${screen}; one of ${Object.keys(STATES).join(", ")}`);
  const p = await openPage();
  // In-flight http requests of the document and the time of the last network or server event;
  // settle() needs DOM and network quiet. Not tracked: EventSource (never ends), blob:/data: URLs
  // and worker scripts (empty loaderId), whose end is reported to other targets or not at all.
  const net = { inflight: new Map(), last: Date.now() };
  p.on((x) => {
    if (x.sessionId !== p.sessionId || !x.method?.startsWith("Network.")) return;
    net.last = Date.now();
    if (x.method === "Network.requestWillBeSent" && isCaptureRequest(x.params))
      net.inflight.set(x.params.requestId, `${x.params.type} ${x.params.request.url}`);
    if (x.method === "Network.loadingFinished" || x.method === "Network.loadingFailed") net.inflight.delete(x.params.requestId);
  });
  // Resolves once DOM and network have been quiet for `quiet` ms with fonts and images loaded.
  // A slow page (the Mac renders through ssh tunnels) pauses on lazy chunks and app-server
  // answers; a DOM-only check would shoot in such a pause.
  const settle = async (quiet) => {
    await p.evaluate(WATCH_DOM);
    let state;
    for (const t0 = Date.now(); Date.now() - t0 < 60000; await sleep(100)) {
      const [domIdle, loaded] = await p.evaluate(`[performance.now() - __r1dom, document.fonts.status === "loaded" && [...document.images].every((i) => i.complete)]`);
      state = { domIdle, loaded, netIdle: Date.now() - net.last, inflight: [...net.inflight.values()].map((u) => u.slice(0, 120)) };
      if (loaded && domIdle > quiet && !net.inflight.size && state.netIdle > quiet) return;
    }
    throw new Error(`page did not settle in 60 s: ${JSON.stringify(state)}`);
  };
  let clockScript;
  try {
    await p.send("Network.enable");
    if (!APP) {
      await p.send("Emulation.setUserAgentOverride", {
        userAgent: UA,
        platform: "MacIntel",
        userAgentMetadata: { brands: [{ brand: "Chromium", version: "155" }], fullVersion: "155.0.0.0", platform: "macOS", platformVersion: "26.2.0", architecture: "arm", model: "", mobile: false },
      });
      await p.send("Emulation.setTimezoneOverride", { timezoneId: "America/Los_Angeles" });
      await p.send("Emulation.setLocaleOverride", { locale: "en-US" });
      await p.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
    }
    // Scale 2 comes from the shell's --force-device-scale-factor=2 (layout in device px, as in the
    // app); emulating the scale factor would lay out in CSS px and snap boxes differently.
    await p.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: false });
    // macOS overlay scrollbars are invisible at rest.
    await p.send("Emulation.setScrollbarsHidden", { hidden: true });
    if (APP) {
      // The app keeps its own locale, zone and theme (app.mjs launches it for one theme); only the
      // clock is fixed, and the page starts again at Home.
      await p.send("Page.enable");
      ({ identifier: clockScript } = await p.send("Page.addScriptToEvaluateOnNewDocument", { source: CLOCK }));
      const origin = await p.evaluate("performance.timeOrigin");
      await p.send("Page.reload");
      for (let i = 0; i < 100 && (await p.evaluate("performance.timeOrigin").catch(() => origin)) === origin; i++) await sleep(100);
    } else await p.send("Page.navigate", { url: `${SERVER}/index.html?theme=${theme}` });
    const d = driver(p, w, h);
    // The fixture Home fills Recents; a real account can have none, so home-empty only needs the
    // composer. A real account may also still show its onboarding card, which the state step skips.
    const ready = screen === "home-empty"
      ? `(document.querySelector("[contenteditable=true],textarea")) && !document.body.innerText.includes("What type of work do you do") && !document.body.innerText.includes("Loading model")`
      : `document.querySelector("nav[aria-label='App navigation']") && document.querySelectorAll("nav [data-thread-title]").length >= 3 && !document.body.innerText.includes("Loading model")`;
    await d.waitFor(ready, "home", 90000);
    // Main sends the opaque-window message once, when a window starts; the reloaded page asks for it again.
    if (APP) await p.evaluate(`window.dispatchEvent(new MessageEvent("message", { data: { type: "electron-window-opaque-surface-changed", opaqueWindowSurfaceEnabled: true } }))`);
    if (APP && !(await p.evaluate(`document.documentElement.dataset.theme === ${JSON.stringify(theme)}`))) throw new Error(`the app runs another theme than ${theme}`);
    await settle(1000);
    // Announcement modals and beacon banners are dismissed the way a user would.
    for (const t of ["Continue with current model", "Dismiss ChatGPT beacon banner"])
      if (await p.evaluate(`!!(${byText(t)})`)) await d.click(byText(t));
    await STATES[screen](d).catch(async (e) => {
      const shot = await p.send("Page.captureScreenshot", { format: "png" });
      fs.mkdirSync(path.join(outDir, screen), { recursive: true });
      fs.writeFileSync(path.join(outDir, screen, `${theme}@${w}x${h}.failed.png`), Buffer.from(shot.data, "base64"));
      throw e;
    });
    // The announcement modal can come back after navigation; close it again.
    if (await p.evaluate(`!!(${byText("Continue with current model")})`)) await d.click(byText("Continue with current model"));
    await d.park();
    await settle(1500);
    await p.evaluate(FREEZE);
    // A menu hands focus back to its button, which draws a focus ring in the app; the browser page does not.
    if (APP) await p.evaluate(`document.activeElement?.matches("button,a,[role=button]") && document.activeElement.blur()`);
    await p.evaluate(RELOAD_SVG_IMAGES);
    // Tiles and decoded images can keep a raster from while the page was still moving. A critical
    // memory-pressure signal drops them; the shot then rasterizes the still page from scratch.
    await p.send("Memory.simulatePressureNotification", { level: "critical" });
    await sleep(500);
    const shot = await p.send("Page.captureScreenshot", { format: "png" });
    const spec = JSON.parse(await p.evaluate(read("../capture/spec.js")));
    // Provenance for original-app captures: the bundle version run.sh read from app.asar.
    if (APP && process.env.R1_APP_VERSION) spec.appVersion = process.env.R1_APP_VERSION;
    for (const { owner, ...t } of await p.evaluate(PSEUDO_TEXTS)) {
      const node = spec.nodes.find((n) => n.tag === owner[0] && n.rect.every((v, i) => v === owner[i + 1]));
      spec.texts.push({ node: node?.id ?? -1, ...t });
    }
    fs.mkdirSync(path.join(outDir, screen), { recursive: true });
    const name = path.join(outDir, screen, `${theme}@${w}x${h}`);
    fs.writeFileSync(`${name}.png`, Buffer.from(shot.data, "base64"));
    fs.writeFileSync(`${name}.spec.json`, JSON.stringify(spec, null, 1));
    // The visible interactive controls of this state, for per-control diffs.
    const controls = await p.evaluate(`JSON.stringify([...document.querySelectorAll("button,a[href],input,textarea,select,[role=button],[role=menuitem],[role=menuitemradio],[role=menuitemcheckbox],[role=option],[role=tab],[role=switch],[role=checkbox],[role=combobox],[contenteditable=true]")].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight; }).map((e) => { const r = e.getBoundingClientRect(); return { tag: e.tagName.toLowerCase(), role: e.getAttribute("role"), label: (e.getAttribute("aria-label") || e.innerText || e.getAttribute("placeholder") || "").trim().split("\\n")[0].slice(0, 80), rect: [r.x, r.y, r.width, r.height].map(Math.round) }; }))`);
    fs.writeFileSync(`${name}.controls.json`, controls);
    return `${name}.png`;
  } finally {
    if (clockScript) await p.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: clockScript }).catch(() => {});
    await p.close();
  }
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  const [screen, theme, w, h] = process.argv.slice(2);
  console.log(await capture(screen, theme, +w, +h, process.env.R1_OUT));
}
