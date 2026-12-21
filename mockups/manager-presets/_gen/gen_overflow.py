#!/usr/bin/env python3
"""Generates mockups/manager-presets/overflow.html (run from the repo root):
what Candidate A's quick-switch pills do when 3, 4, 5 or more managers are pinned.

  1 Scroll   one row that scrolls sideways, soft fade at the cut edge
  2 Fit +N   short pills; whatever does not fit goes into one +N menu, a pick there swaps in
  3 Wrap     up to two rows, then +N; the second row costs worker rows (measured live)
  4 Dock     the active manager is a full pill, the others logo tiles with a level badge, then +N

Reuses gen.py's CSS and JS helpers (rail, worker rows, foot, chips) so the frames match
Candidate A exactly: 600 x 372 frame, 324px body, 5 worker rows; a narrow frame takes the
composer's width as .mp.setup.narrow does in src/pickerlook.css.
"""
import json
import os
import re

ROOT = os.getcwd()
OUT = os.path.join(ROOT, "mockups/manager-presets")
SRC = open(os.path.join(ROOT, "mockups/manager-presets/_gen/gen.py")).read()

BASE_CSS = re.search(r'CSS = r"""(.*?)"""', SRC, re.S).group(1)
BASE_JS = re.search(r'JS = r"""(.*?)/\* =+ TODAY', SRC, re.S).group(1)

LOGOS = json.load(open(os.path.join(ROOT, "mockups/sidebar/round3/_gen/logos.json")))
PIX = json.load(open(os.path.join(ROOT, "mockups/team-panel/_gen/pix.json")))
DUCK_RAW = re.search(
    r'<svg class="duck".*?</svg>',
    open(os.path.join(ROOT, "mockups/sidebar/d-spaces.html")).read(),
    re.S,
).group(0)


def duck_svg(size=22):
    return DUCK_RAW.replace('class="duck"', 'class="dk"').replace(
        'width="40" height="32"', f'width="{size}" height="{round(size * 0.8)}"', 1
    )


def pix_path(name):
    rows = PIX.get(name, PIX["yours"])
    d = ""
    for y, row in enumerate(rows):
        x = 0
        while x < 8:
            if row[x] != "#":
                x += 1
                continue
            e = x + 1
            while e < 8 and row[e] == "#":
                e += 1
            d += f"M{x} {y}h{e - x}v1h{x - e}z"
            x = e
    return d


PIX_PATHS = {k: pix_path(k) for k in PIX}

CSS = BASE_CSS + r"""
/* ---------- overflow page ---------- */
.ctl{display:inline-flex;align-items:center;gap:4px;padding:3px;border-radius:999px;background:var(--band3);border:2px solid var(--line-soft)}
.ctl .lbl{font-size:12px;font-weight:600;color:var(--text-2);padding:0 6px 0 8px}
.ctl button{height:26px;min-width:30px;padding:0 10px;border-radius:999px;border:0;background:transparent;font:600 12.5px var(--sans);color:var(--text-1)}
.ctl button:hover{background:var(--inset);color:var(--text)}
.ctl button[aria-pressed="true"]{background:var(--active);color:var(--text);box-shadow:inset 0 0 0 2px var(--line)}
.topbar .ctls{display:flex;flex-wrap:wrap;gap:8px;margin-left:auto;align-items:center}

.mp{overflow:hidden}
/* rows touch, as the app's .tp-rows do: 24 + 40 + 32 + 5 x 40 = 296 of the 308 inside the col */
.mp .list{gap:0}
.mp.narrow-f .row.wk{height:auto;min-height:40px;flex-wrap:wrap;row-gap:2px;padding-top:4px;padding-bottom:4px}
.mp.narrow-f .row.wk .shelf{margin-left:auto}
.mp.narrow-f .row.wk .sp{display:none}
.mp.narrow-f .row.wk .who{flex:1 1 auto}

.meter{font:600 11.5px var(--sans);padding:2px 8px;border-radius:999px;border:1.5px solid var(--line-soft);background:var(--band3);color:var(--text-2)}
.meter.ok{color:var(--good);border-color:color-mix(in srgb,var(--good) 40%,transparent);background:color-mix(in srgb,var(--good) 10%,transparent)}
.meter.bad{color:#b0473a;border-color:#e3b4a8;background:#fbe6e0}
[data-theme="dark"] .meter.bad{color:#f2a99a;border-color:#7a4036;background:rgba(200,90,70,.18)}

/* 1 Scroll: one row, soft fade where it is cut */
.mgr-pills.scroll{overflow-x:auto;--fl:0px;--fr:0px;
  -webkit-mask-image:linear-gradient(to right,transparent 0,#000 var(--fl),#000 calc(100% - var(--fr)),transparent 100%);
          mask-image:linear-gradient(to right,transparent 0,#000 var(--fl),#000 calc(100% - var(--fr)),transparent 100%)}
.mgr-pills.fit{overflow:hidden}
.mgr-pills.wrap{overflow:hidden;flex-wrap:wrap;row-gap:5px;align-content:flex-start}
.mgr-strip.wrap{height:auto;min-height:40px;padding-top:4px;padding-bottom:4px;align-items:flex-start}
.mgr-strip.wrap .face,.mgr-strip.wrap .mgr-more{margin-top:2px}
.mgr-pill[hidden],.mgr-tile[hidden]{display:none}
.mgr-pill .kb{font:600 10px var(--mono);color:var(--text-2);opacity:.75;margin-left:1px}
.mgr-more.has{border-style:solid;color:var(--text-1)}
.mgr-more[aria-expanded="true"]{border-style:solid;border-color:var(--line);background:var(--active);color:var(--text)}

/* 4 Dock: logo tiles with a level badge */
.mgr-tile{position:relative;flex:none;width:30px;height:28px;border-radius:9px;border:2px solid var(--line-soft);
  background:var(--surface);display:grid;place-items:center;padding:0}
.mgr-tile:hover{border-color:var(--line);background:var(--inset)}
.mgr-tile .bd{position:absolute;right:-5px;bottom:-5px;font:800 8.5px/1 var(--sans);letter-spacing:.02em;
  padding:2px 3px 1.5px;border-radius:5px;background:var(--band3);border:1.5px solid var(--line-soft);color:var(--text-1)}
.mgr-pills.dock{overflow:hidden;gap:7px;padding:4px 5px 6px 0}

/* floating menu, like a worker's model popover */
.ovp{position:absolute;z-index:30;width:262px;background:var(--surface);border:2px solid var(--line);border-radius:14px;
  box-shadow:var(--pop-shadow);padding:6px;display:flex;flex-direction:column;gap:2px}
.ovp .sec{padding:2px 6px;min-height:20px}
.ovp .pop-row kbd{font:500 10.5px var(--mono);color:var(--text-2);opacity:.85;margin-left:4px}
.ovp .pop-row.all{color:var(--text-1);font-size:12.5px;font-weight:600}
.ovp .pop-row .lv{margin-left:2px}

.cells{gap:28px}
.tradeoffs{margin-top:10px}
.cmp td b{color:var(--text)}
.cmp .good{color:var(--good);font-weight:600}
.cmp .meh{color:var(--text-2)}
.rec-box{max-width:960px;margin-top:16px;padding:14px 18px;border:2px solid var(--line);border-radius:14px;background:var(--active);font-size:13.5px;line-height:1.55}
.rec-box b{color:var(--text)}
"""

JS = BASE_JS + r"""
/* ====================== overflow mocks ====================== */
const MGRS = [
  { agent: "claude", id: "opus-5.5",      effort: "Extra high", short: "Opus 5.5" },
  { agent: "agy",    id: "gemini-4-neon", effort: "High",       short: "Neon" },
  { agent: "codex",  id: "gpt-6.3-astra", effort: "Extra high", short: "Astra 6.3" },
  { agent: "claude", id: "opus-5.5",      effort: "High",       short: "Opus 5.5" },
  { agent: "dsh",    id: "deepseek-v5",   effort: "High",       short: "DeepSeek V5" },
  { agent: "claude", id: "sonnet-5.5",    effort: "Medium",     short: "Sonnet 5.5" },
];
const ABBR = { "Extra high": "XH", High: "H", Medium: "M", Low: "L", Default: "" };

const G = { count: 3, narrowW: 420, open: null }; // open: {key, narrow}
const KEYS = ["scroll", "fit", "wrap", "dock"];
const D = {};
for (const k of KEYS) D[k] = { active: 0, order: [0, 1, 2, 3, 4, 5] };

function pinned(d) { return d.order.filter(i => i < G.count); }
function nameOf(i) { return findModel(MGRS[i].agent, MGRS[i].id).name; }
function kbdOf(i) { return MGRS.indexOf(MGRS[i]) + 1; }

function fullPill(i, on, extra = "") {
  const c = MGRS[i];
  return `<button type="button" class="mgr-pill${on ? " active" : ""}" data-act="pick" data-i="${i}" title="${nameOf(i)} · ${c.effort}  ⌘${kbdOf(i)}" ${extra}>
    ${logo(c.agent, 13)}<span>${nameOf(i)}</span><span class="lv">${shortLevel(c.effort)}</span></button>`;
}
function shortPill(i, on) {
  const c = MGRS[i];
  return `<button type="button" class="mgr-pill${on ? " active" : ""}" data-act="pick" data-i="${i}" title="${nameOf(i)} · ${c.effort}  ⌘${kbdOf(i)}">
    ${logo(c.agent, 13)}<span>${c.short}</span><span class="lv">${ABBR[c.effort]}</span></button>`;
}
function tile(i) {
  const c = MGRS[i];
  return `<button type="button" class="mgr-tile" data-act="pick" data-i="${i}" title="${nameOf(i)} · ${c.effort}  ⌘${kbdOf(i)}" aria-label="${nameOf(i)} ${c.effort}">
    ${logo(c.agent, 14)}<span class="bd">${ABBR[c.effort] || "D"}</span></button>`;
}

function strip(key) {
  const d = D[key];
  const list = pinned(d);
  if (!list.includes(d.active)) d.active = list[0];
  let pills, cls = key, stripCls = "";
  if (key === "scroll") pills = list.map(i => fullPill(i, i === d.active)).join("");
  else if (key === "fit") pills = list.map(i => shortPill(i, i === d.active)).join("");
  else if (key === "wrap") { pills = list.map(i => fullPill(i, i === d.active)).join(""); stripCls = " wrap"; }
  else pills = list.map(i => i === d.active ? shortPill(i, true) : tile(i)).join("");
  return `<div class="mgr-strip${stripCls}">
    <span class="face duckface">${DUCK_22}</span>
    <div class="mgr-pills ${cls}">${pills}</div>
    <button type="button" class="mgr-more" data-act="more" aria-expanded="false">All${ic("down", "i car")}</button>
  </div>`;
}

function frame(key, narrow) {
  const w = narrow ? G.narrowW : 600;
  return `<div class="mp${narrow ? " narrow-f" : ""}" data-key="${key}" data-narrow="${narrow ? 1 : 0}" style="width:${w}px">
    <div class="body">
      ${renderRail("ruddy")}
      <div class="col">
        <div class="list">
          <div class="sec"><span class="sec-t">Manager</span><span class="sp"></span><label class="ans"><span class="sw on"></span><span>Answers requests</span></label></div>
          ${strip(key)}
          ${renderWorkers()}
        </div>
      </div>
    </div>
    ${renderFoot("manager")}
  </div>`;
}

/* Hide pills from the end (never the active one) until the strip fits; they go into +N. */
function fitStrip(mp, key) {
  const box = mp.querySelector(".mgr-pills");
  const more = mp.querySelector(".mgr-more");
  const d = D[key];
  const els = [...box.querySelectorAll("[data-i]")];
  const hidden = [];
  if (key !== "scroll") {
    const maxH = 2 * 28 + 5 + 4 + 1; // two rows, the gap, the box's 2px padding top and bottom
    const over = () => key === "wrap" ? box.scrollHeight > maxH : box.scrollWidth > box.clientWidth + 1;
    for (let k = els.length - 1; k >= 0 && over(); k--) {
      if (+els[k].dataset.i === d.active) continue;
      els[k].hidden = true;
      hidden.unshift(+els[k].dataset.i);
      more.innerHTML = `+${hidden.length}${ic("down", "i car")}`;
      more.classList.add("has");
    }
  } else {
    const a = box.querySelector(".active");
    if (a) box.scrollLeft = a.offsetLeft - box.offsetLeft - box.clientWidth / 2 + a.offsetWidth / 2;
    const fade = () => {
      box.style.setProperty("--fl", box.scrollLeft > 2 ? "26px" : "0px");
      box.style.setProperty("--fr", box.scrollLeft + box.clientWidth < box.scrollWidth - 2 ? "26px" : "0px");
    };
    fade();
    box.onscroll = fade;
    box.onwheel = (e) => { if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) { box.scrollLeft += e.deltaY; e.preventDefault(); } };
  }
  mp._hidden = hidden;
  mp._visible = els.filter(e => !e.hidden).map(e => +e.dataset.i);
}

/* How many worker rows are in sight without scrolling, and how much is cut off. */
function measure(mp) {
  const list = mp.querySelector(".list");
  const lb = list.getBoundingClientRect().bottom;
  const rows = [...list.querySelectorAll(".row.wk")];
  const inView = rows.filter(r => r.getBoundingClientRect().bottom <= lb + 0.5).length;
  const cut = Math.max(0, list.scrollHeight - list.clientHeight);
  return { inView, cut };
}

function popover(mp, key) {
  const d = D[key];
  const btn = mp.querySelector(".mgr-more");
  btn.setAttribute("aria-expanded", "true");
  const hiddenOnly = key !== "scroll" && mp._hidden.length > 0;
  const rows = (hiddenOnly ? mp._hidden : pinned(d)).map(i => {
    const c = MGRS[i];
    const on = i === d.active;
    return `<button type="button" class="pop-row${on ? " pick" : ""}" data-act="pop-pick" data-i="${i}">
      ${logo(c.agent, 14)}<span class="nm">${nameOf(i)}</span><span class="lv">${shortLevel(c.effort)}</span>
      <span class="sp"></span>${on ? ic("check", "i ok") : ""}<kbd>⌘${kbdOf(i)}</kbd></button>`;
  }).join("");
  const r = btn.getBoundingClientRect(), m = mp.getBoundingClientRect();
  const el = document.createElement("div");
  el.className = "ovp";
  el.style.top = `${r.bottom - m.top + 4}px`;
  el.style.right = `${Math.max(6, m.right - r.right - 2)}px`;
  el.innerHTML = `<div class="sec"><span class="sec-t">${hiddenOnly ? "More managers" : "Pinned managers"}</span><span class="sec-n">${hiddenOnly ? mp._hidden.length : pinned(d).length}</span></div>
    ${rows}<div class="pop-sep"></div>
    <button type="button" class="pop-row all" data-act="pop-all">${ic("search")}<span class="nm">All models</span><span class="sp"></span>${ic("right", "i car")}</button>`;
  mp.appendChild(el);
}

/* A pick from +N swaps it with the last pill in sight, so it stays one click away next time. */
function promote(mp, key, i) {
  const d = D[key];
  const vis = mp._visible;
  const last = [...vis].reverse().find(v => v !== d.active);
  if (last !== undefined && !vis.includes(i)) {
    const a = d.order.indexOf(i), b = d.order.indexOf(last);
    [d.order[a], d.order[b]] = [d.order[b], d.order[a]];
  }
  d.active = i;
}

function renderAll() {
  for (const key of KEYS) {
    document.getElementById(`live-${key}`).innerHTML = renderComposerChip(MGRS[pinned(D[key]).includes(D[key].active) ? D[key].active : pinned(D[key])[0]]);
    for (const narrow of [false, true]) {
      const host = document.getElementById(`${key}-${narrow ? "n" : "w"}`);
      host.innerHTML = frame(key, narrow);
      const mp = host.firstElementChild;
      fitStrip(mp, key);
      const { inView } = measure(mp);
      const extra = mp.querySelector(".mgr-strip").offsetHeight - 40;
      const meter = document.getElementById(`m-${key}-${narrow ? "n" : "w"}`);
      meter.className = `meter ${extra > 0 ? "bad" : "ok"}`;
      meter.textContent = `Workers in sight ${inView}/5 · manager row ${extra > 0 ? `+${extra}px` : "40px"}`;
      if (G.open && G.open.key === key && G.open.narrow === narrow) popover(mp, key);
      host.onclick = (e) => {
        const b = e.target.closest("[data-act]");
        if (!b) return;
        const act = b.dataset.act;
        if (act === "pick") { D[key].active = +b.dataset.i; G.open = null; renderAll(); }
        else if (act === "more") { G.open = G.open && G.open.key === key && G.open.narrow === narrow ? null : { key, narrow }; renderAll(); }
        else if (act === "pop-pick") { promote(mp, key, +b.dataset.i); G.open = null; renderAll(); }
        else if (act === "pop-all") { G.open = null; renderAll(); }
        e.stopPropagation();
      };
    }
  }
  document.querySelectorAll("[data-count]").forEach(b => b.setAttribute("aria-pressed", String(+b.dataset.count === G.count)));
  document.querySelectorAll("[data-nw]").forEach(b => b.setAttribute("aria-pressed", String(+b.dataset.nw === G.narrowW)));
  document.querySelectorAll(".nw-label").forEach(s => s.textContent = `${G.narrowW} × 372`);
}

document.addEventListener("click", (e) => {
  if (G.open && !e.target.closest(".ovp")) { G.open = null; renderAll(); }
});
document.querySelectorAll("[data-count]").forEach(b => b.onclick = (e) => { e.stopPropagation(); G.count = +b.dataset.count; G.open = null; renderAll(); });
document.querySelectorAll("[data-nw]").forEach(b => b.onclick = (e) => { e.stopPropagation(); G.narrowW = +b.dataset.nw; G.open = null; renderAll(); });
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && G.open) { G.open = null; renderAll(); }
});

function setTheme(t) {
  document.documentElement.dataset.theme = t;
  document.getElementById("th-light").setAttribute("aria-pressed", String(t === "light"));
  document.getElementById("th-dark").setAttribute("aria-pressed", String(t === "dark"));
}
document.getElementById("th-light").onclick = (e) => { e.stopPropagation(); setTheme("light"); };
document.getElementById("th-dark").onclick = (e) => { e.stopPropagation(); setTheme("dark"); };

(document.fonts ? document.fonts.ready : Promise.resolve()).then(renderAll);
renderAll();
"""

DESIGNS = [
    ("scroll", "1", "One row that scrolls",
     "Full pills, never wraps. Past the edge they slide under a soft fade; scroll or swipe sideways. "
     "The active pill is scrolled into view. <b>All ▾</b> lists every pinned manager.", False),
    ("fit", "2", "Short pills + one “+N” menu that swaps in",
     "Pills drop the family word and shorten the level (<b>Opus 5.5 XH</b>, <b>Neon H</b>). Whatever does not fit "
     "goes into the end button, which reads <b>+N ▾</b> instead of <b>All ▾</b>: one control. "
     "A pick from it <b>swaps</b> with the last pill in sight, so your recent managers stay one click away.", True),
    ("wrap", "3", "Wrap to two rows, then +N",
     "Full pills wrap onto a second row; past two rows the rest go to <b>+N</b>. "
     "The second row costs 34px of the 324px body — watch the worker meter: Pi drops out of sight.", False),
    ("dock", "4", "Dock: active pill + logo tiles (my proposal)",
     "Only the active manager is a pill; the others are 30px logo tiles with a level badge, like the workers’ shelf tiles. "
     "Positions never move, so they work like ⌘1–⌘5. Full names live in tooltips and the <b>+N</b> menu.", False),
]


def section(key, num, title, desc, rec):
    return f"""
  <section class="cand" id="d-{key}">
    <div class="cand-head"><span class="key">{num}</span><h2>{title}</h2>{'<span class="rec">Recommended</span>' if rec else ''}</div>
    <p class="cand-desc">{desc}</p>
    <div class="live-bar"><span class="live-lbl">Composer chip:</span><span id="live-{key}"></span></div>
    <div class="cells">
      <figure class="cell">
        <figcaption><b>Wide</b><span class="size">600 × 372</span><span class="meter" id="m-{key}-w"></span></figcaption>
        <div id="{key}-w"></div>
      </figure>
      <figure class="cell">
        <figcaption><b>Narrow</b><span class="size nw-label">420 × 372</span><span class="meter" id="m-{key}-n"></span></figcaption>
        <div id="{key}-n"></div>
      </figure>
    </div>
  </section>"""


HTML = f"""<!DOCTYPE html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Manager pills overflow · Ruddy Mocks</title>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link href="https://fonts.googleapis.com/css2?family=Baloo+2:wght@600;700;800&display=swap" rel="stylesheet">
<style>{CSS}</style>
</head>
<body>
<header class="topbar">
  <div class="topbar-in">
    <h1>{duck_svg(26)} Candidate A · 3, 4, 5+ managers</h1>
    <div class="ctls">
      <span class="ctl"><span class="lbl">Pinned</span>
        <button type="button" data-count="2">2</button><button type="button" data-count="3">3</button>
        <button type="button" data-count="4">4</button><button type="button" data-count="5">5</button>
        <button type="button" data-count="6">6</button></span>
      <span class="ctl"><span class="lbl">Narrow</span>
        <button type="button" data-nw="380">380</button><button type="button" data-nw="420">420</button>
        <button type="button" data-nw="500">500</button></span>
      <button type="button" class="theme-btn" id="th-light" aria-pressed="true">Light</button>
      <button type="button" class="theme-btn" id="th-dark" aria-pressed="false">Dark</button>
    </div>
  </div>
</header>

<main class="wrap">
  <p class="intro">
    Pinned in order: <b>Opus 5.5 · Extra high</b>, <b>Gemini 4 Neon · High</b>, <b>GPT-6.3-Astra · Extra high</b>,
    <b>Opus 5.5 · High</b>, <b>DeepSeek V5 · High</b>, <b>Sonnet 5.5 · Medium</b> — the <b>Pinned</b> switch shows the first 2–6.
    Frames are Candidate A’s: 600 × 372, a 324px body, 5 worker rows. <b>Narrow</b> is a composer under 556px, where the setup takes the composer’s width
    and worker shelves drop under their row (so fewer workers are in sight there whatever the pills do). The meter by each frame is measured live: workers fully in sight, and what the manager row costs over its 40px.
    <span class="hint-pill">Click pills, +N / All ▾, and menu rows</span>
  </p>
  {''.join(section(*d) for d in DESIGNS)}

  <section class="cand" id="tradeoffs">
    <div class="cand-head"><h2>Trade-offs</h2></div>
    <table class="cmp tradeoffs">
      <thead><tr><th></th><th>Names in sight</th><th>Worker rows (324px)</th><th>5+ managers</th><th>Narrow</th><th>Clicks to any manager</th><th>Pills move?</th></tr></thead>
      <tbody>
        <tr><td><b>1 Scroll</b></td><td>Full names, ~2½ in sight</td><td class="good">5/5 always</td><td>Endless row; the far end is unseen</td><td class="meh">~1½ pills in sight</td><td>1, or scroll + 1</td><td>No, but the view slides</td></tr>
        <tr><td><b>2 Fit +N</b></td><td>Short names, 3–4 in sight (wide)</td><td class="good">5/5 always</td><td>+N menu, full names, ⌘ keys</td><td>2 short pills + +N</td><td>1, or 2 via +N</td><td>Only on a +N pick (swap)</td></tr>
        <tr><td><b>3 Wrap</b></td><td>Full names, up to 2 rows</td><td class="meh">4/5 once it wraps; Pi below</td><td>Two rows, then +N</td><td class="meh">Wraps from 2; always 2 rows tall</td><td>1, or 2 via +N</td><td>No</td></tr>
        <tr><td><b>4 Dock</b></td><td>Active name only; others by logo + badge</td><td class="good">5/5 always</td><td>All 6 fit in wide</td><td class="good">Active + 3 tiles at 420, then +N</td><td>1 (most cases)</td><td>Never</td></tr>
      </tbody>
    </table>
    <div class="rec-box">
      <b>Recommendation: 2 · Fit +N.</b> It keeps what you liked about A — named pills, one click — and never costs a worker row.
      The end button stays one control (<b>All ▾</b> when everything fits, <b>+N ▾</b> when not), and the swap-in keeps the ones you actually use in sight.
      Scroll hides managers with nothing to say how many; Wrap pushes Pi out of the 324px body at 3+ managers; the Dock fits the most,
      but two Opus pins look alike except for a tiny badge.
    </div>
  </section>
</main>

<script>
{JS.replace("__LOGOS__", json.dumps(LOGOS)).replace("__PIX__", json.dumps(PIX_PATHS)).replace("__DUCK_20__", json.dumps(duck_svg(20))).replace("__DUCK_22__", json.dumps(duck_svg(22)))}
</script>
</body>
</html>
"""

out_path = os.path.join(OUT, "overflow.html")
open(out_path, "w").write(HTML)
print(f"Wrote {out_path} ({len(HTML):,} bytes)")
