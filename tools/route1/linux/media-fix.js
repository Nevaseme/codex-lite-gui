// Headless Linux Chromium reports (hover: none) and (pointer: coarse/none); the app's hover styles sit in
// @media (hover:hover). This rewrites those media lists (and matchMedia) to match, as on a Mac.
(() => {
 const HOV = /\((any-)?hover: ?hover\)|\((any-)?pointer: ?fine\)/g, NOH = /\((any-)?hover: ?none\)|\((any-)?pointer: ?coarse\)/g;
 const fixText = (t) => t.replace(HOV, '(min-width: 0px)').replace(NOH, '(max-width: 0px)');
 const mm = window.matchMedia.bind(window); window.matchMedia = (q) => mm(fixText(q));
 const done = new WeakSet();
 const walk = (rules) => { for (const r of rules) { if (r.media && /hover|pointer/.test(r.media.mediaText)) { const t = fixText(r.media.mediaText); if (t !== r.media.mediaText) r.media.mediaText = t; } if (r.cssRules) walk(r.cssRules); } };
 window.__fixMedia = () => { for (const s of document.styleSheets) { if (done.has(s)) continue; try { walk(s.cssRules); done.add(s); } catch (e) {} } };
 setInterval(window.__fixMedia, 300);
})();
