#!/usr/bin/env python3
"""Generates mockups/manager-presets/index.html:
Interactive mocks comparing ways to simplify picking a Manager model + reasoning combo
when you regularly rotate between 2–4 favorite managers (e.g. Opus 5.5 · Extra high, Gemini 4 Neon · High).

  Today   Flat 24-model wall across all agents, no stars, no saved reasoning combos.
  A       Quick-switch pills right on the Manager tab + Pinned combos & Agent filter in All models (Recommended).
  B       Compact floating popover on the Manager chip (keeps Manager tab identical to today).
  C       Redesigned Manager's model list (Pinned combos on top + Agent filter) + Starred tab synergy.
"""
import json
import os
import re

ROOT = os.getcwd()
OUT = os.path.join(ROOT, "mockups/manager-presets")
os.makedirs(OUT, exist_ok=True)

LOGOS = json.load(open(os.path.join(ROOT, "mockups/sidebar/round3/_gen/logos.json")))
PIX = json.load(open(os.path.join(ROOT, "mockups/team-panel/_gen/pix.json")))
DUCK_RAW = re.search(
    r'<svg class="duck".*?</svg>',
    open(os.path.join(ROOT, "mockups/sidebar/d-spaces.html")).read(),
    re.S,
).group(0)


def duck_svg(size=22):
    return (
        DUCK_RAW.replace('class="duck"', 'class="dk"')
        .replace('width="40" height="32"', f'width="{size}" height="{round(size * 0.8)}"', 1)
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

CSS = r"""
:root{
  --page:#fff8e8;--surface:#fffdf7;--inset:#fff8e8;--band3:#faf1dc;--active:#f8e9bf;--line:#9a825f;--line-soft:#decfaf;
  --text:#33271b;--text-1:#4c3d2c;--text-2:#725f48;--good:#48905d;--primary:#e9b949;
  --cap-code:#dbe8fb;--cap-code-text:#2f5d9e;--cap-make:#fbdde6;--cap-make-text:#a8395e;
  --cap-lookup:#d9f0de;--cap-lookup-text:#2a6b3d;--cap-words:#fde3cc;--cap-words-text:#8f4815;
  --sans:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;--display:"Baloo 2",system-ui,sans-serif;
  --mono:ui-monospace,"SF Mono",Menlo,monospace;
  --shadow:0 10px 28px rgba(80,55,20,.12);
  --pop-shadow:0 12px 26px rgba(60,40,15,.18);
}
[data-theme="dark"]{
  --page:#211c14;--surface:#2d261b;--inset:#211c14;--band3:#332b1e;--active:#4b3c20;--line:#8b7b59;--line-soft:#4b3c20;
  --text:#fbf3dd;--text-1:#e3d6b9;--text-2:#c8b998;--good:#7ed49a;
  --cap-code:rgba(120,160,230,.2);--cap-code-text:#b3cff7;--cap-make:rgba(230,120,160,.2);--cap-make-text:#f4b3c8;
  --cap-lookup:rgba(110,190,130,.2);--cap-lookup-text:#a8dcb5;--cap-words:rgba(240,150,90,.2);--cap-words-text:#f5c19b;
  --shadow:0 12px 30px rgba(0,0,0,.42);
  --pop-shadow:0 14px 28px rgba(0,0,0,.55);
}
*{box-sizing:border-box}
body{margin:0;background:var(--page);color:var(--text);font:14px/1.4 var(--sans);padding-bottom:64px}
button{font:inherit;color:inherit;cursor:pointer}

/* sticky page header */
.topbar{position:sticky;top:0;z-index:40;background:var(--page);border-bottom:2px solid var(--line-soft)}
.topbar-in{max-width:1320px;margin:0 auto;padding:12px 28px;display:flex;flex-wrap:wrap;align-items:center;gap:12px 18px}
.topbar h1{font:800 24px/1.1 var(--display);margin:0;display:flex;align-items:center;gap:9px}
.topbar nav{display:flex;flex-wrap:wrap;gap:6px;margin-left:auto}
.topbar nav a,.theme-btn{
  display:inline-flex;align-items:center;gap:6px;height:32px;padding:0 12px;border-radius:999px;
  border:2px solid var(--line-soft);background:var(--surface);color:var(--text-1);text-decoration:none;
  font:600 13px var(--sans);
}
.topbar nav a:hover,.theme-btn:hover{border-color:var(--line);color:var(--text)}
.theme-btn[aria-pressed="true"]{background:var(--active);border-color:var(--line);color:var(--text)}

.wrap{max-width:1320px;margin:0 auto;padding:24px 28px 0}
.intro{max-width:860px;margin:0 0 26px;color:var(--text-1);font-size:14.5px;line-height:1.55}
.intro b{color:var(--text)}
.hint-pill{display:inline-flex;align-items:center;gap:5px;padding:2px 9px;border-radius:999px;background:var(--active);border:1.5px solid var(--line-soft);font-size:12px;font-weight:600;color:var(--text)}

.cand{margin:0 0 44px;scroll-margin-top:76px}
.cand-head{display:flex;flex-wrap:wrap;align-items:center;gap:10px;margin:0 0 8px}
.cand-head .key{font:800 15px/1 var(--display);background:var(--active);border:2px solid var(--line);border-radius:10px;padding:5px 10px 3px}
.cand-head h2{font:800 21px/1.15 var(--display);margin:0}
.rec{font-size:12px;font-weight:700;background:var(--primary);color:#33271b;border-radius:99px;padding:3px 10px}
.cand-desc{margin:0 0 14px;max-width:920px;color:var(--text-1);font-size:13.5px}
.cand-desc b{color:var(--text)}

.cells{display:flex;gap:24px;flex-wrap:wrap;align-items:flex-start}
.cell{margin:0}
.cell figcaption{display:flex;gap:8px;align-items:center;margin:0 0 8px 2px;font-size:13px;color:var(--text-2)}
.cell figcaption b{color:var(--text);font-weight:600}
.size{font:600 11px var(--mono);background:var(--band3);border:1.5px solid var(--line-soft);border-radius:6px;padding:1px 6px}
.tag-note{font-size:12px;color:var(--text-2)}

/* live composer chip bar under a candidate */
.live-bar{display:flex;align-items:center;gap:10px;margin:0 0 12px;flex-wrap:wrap}
.live-lbl{font-size:12px;font-weight:600;color:var(--text-2)}
.mp-chip{
  display:inline-flex;align-items:center;gap:7px;height:34px;padding:0 10px 0 9px;
  background:var(--surface);border:2px solid var(--line);border-radius:999px;
  font-size:13px;font-weight:600;color:var(--text);
}
.mp-chip .lv{color:var(--text-2);font-weight:500}
.mp-chip .marks{display:inline-flex;align-items:center;gap:4px;padding-left:7px;border-left:2px solid var(--line-soft)}
.clicks-badge{font-size:12px;font-weight:600;color:var(--good);background:color-mix(in srgb,var(--good) 12%,transparent);padding:3px 9px;border-radius:999px}

/* icons */
svg.i{width:15px;height:15px;fill:none;stroke:currentColor;stroke-width:2.2;stroke-linecap:round;stroke-linejoin:round;flex:none}
svg.i.car{width:12px;height:12px;stroke-width:2.6;color:var(--text-2)}
svg.i.ok{width:14px;height:14px;stroke-width:2.6}
svg.i.solid path{fill:currentColor}
svg.lg,svg.dk,svg.px{flex:none;display:block}
.sp{flex:1}

/* exact Ruddy model picker frame: 600 × 372 */
.mp{
  position:relative;width:600px;background:var(--surface);border:2px solid var(--line);border-radius:16px;
  overflow:hidden;display:flex;flex-direction:column;box-shadow:var(--shadow);
}
.mp.allow-pop{overflow:visible}
.mp.allow-pop .body{border-radius:14px 14px 0 0;overflow:visible}
.mp.allow-pop .rail{border-radius:14px 0 0 0}
.mp.allow-pop .foot{border-radius:0 0 14px 14px}

.body{display:flex;height:324px}
.rail{
  flex:none;width:44px;background:var(--band3);border-right:2px solid var(--line-soft);
  display:flex;flex-direction:column;align-items:center;gap:6px;padding:8px 0;
}
.rail .r{
  width:32px;height:32px;border-radius:10px;display:grid;place-items:center;
  border:2px solid transparent;background:transparent;padding:0;color:var(--text);
}
.rail .r:hover{background:var(--inset)}
.rail .r.sel{background:var(--active);border-color:var(--line)}
.rail .r svg.i{width:14px;height:14px}

.col{flex:1;min-width:0;display:flex;flex-direction:column;padding:8px;position:relative}
.col.side{flex:0 0 190px;border-left:2px solid var(--line-soft);background:var(--band3)}
.list{flex:1;min-height:0;overflow:auto;scrollbar-width:thin;display:flex;flex-direction:column;gap:2px}
.search{
  flex:none;display:flex;align-items:center;gap:8px;height:32px;padding:0 10px;
  border:2px solid var(--line-soft);border-radius:10px;background:var(--inset);
  color:var(--text-2);margin:0 0 6px;font-size:13.5px;
}
.search:focus-within{border-color:var(--line)}
.search input{
  flex:1;min-width:0;border:0;background:transparent;outline:none;color:var(--text);font:inherit;font-size:13px;
}
.search input::placeholder{color:var(--text-2)}

.sec{
  flex:none;display:flex;align-items:center;gap:6px;min-height:24px;padding:4px 10px 2px;
  color:var(--text-2);font-size:12px;font-weight:600;white-space:nowrap;
}
.sec .sec-n{color:var(--text-2);font-weight:500;opacity:.85;overflow:hidden;text-overflow:ellipsis}

/* rows */
.row{
  display:flex;align-items:center;gap:8px;height:32px;padding:0 8px 0 10px;
  border-radius:10px;border:2px solid transparent;flex:none;background:transparent;text-align:left;width:100%;
}
.row.btn:hover{background:var(--inset)}
.row.pick{background:var(--active);border-color:var(--line)}
.row .nm{font-weight:500;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;font-size:13.5px}
.row.pick .nm{font-weight:600}
.row kbd{font:500 10.5px var(--mono);color:var(--text-2);opacity:.85;min-width:18px;text-align:right}
.row .sub{color:var(--text-2);font-size:12px;white-space:nowrap}
.row .lv-pill{
  flex:none;font-size:11.5px;font-weight:600;color:var(--text-2);
  padding:1px 6px;border-radius:999px;background:var(--band3);border:1.5px solid var(--line-soft);
}
.row.pick .lv-pill{background:var(--surface);border-color:var(--line);color:var(--text-1)}

.row.back{gap:8px;color:var(--text);margin:0 0 4px;padding:0 6px;height:30px;cursor:default}
.row.back .nm{font-weight:600;font-size:14px}
.back-btn{
  width:26px;height:26px;border-radius:999px;border:0;background:transparent;display:grid;place-items:center;padding:0;
}
.back-btn:hover{background:var(--inset)}

.row.wk,.row.mgr{height:40px;padding:0 8px 0 10px}
.row.wk:hover{background:color-mix(in srgb,var(--active) 45%,transparent)}
.row.wk.off .nm{color:var(--text-2)}
.face{width:26px;height:26px;border-radius:8px;background:var(--band3);display:grid;place-items:center;flex:none}
.face.duckface{background:none}
.who{display:flex;align-items:center;gap:6px;min-width:0}
.mw{
  display:inline-flex;align-items:center;gap:4px;border:0;background:none;padding:3px 6px;
  border-radius:8px;font:500 13px var(--sans);color:var(--text-2);white-space:nowrap;
}
.mw:hover,.mw[aria-expanded="true"]{background:var(--active);color:var(--text)}
.mw .lv{color:var(--text-2);opacity:.8}
.mw.off{padding-left:2px;cursor:default}
.row.mgr .mw{color:var(--text-1)}
.ans{display:inline-flex;align-items:center;gap:7px;font-size:12.5px;font-weight:600;color:var(--text-1);white-space:nowrap;cursor:pointer}
.shelf{display:flex;gap:3px;align-items:center;flex:none}
.row.wk .nm{flex:none}
.tile{width:22px;height:22px;border-radius:7px;display:grid;place-items:center;flex:none;background:var(--look-bg);color:var(--look-fg)}
.tile[data-look=code]{--look-bg:var(--cap-code);--look-fg:var(--cap-code-text)}
.tile[data-look=make]{--look-bg:var(--cap-make);--look-fg:var(--cap-make-text)}
.tile[data-look=lookup]{--look-bg:var(--cap-lookup);--look-fg:var(--cap-lookup-text)}
.tile[data-look=words]{--look-bg:var(--cap-words);--look-fg:var(--cap-words-text)}
.tile.add{background:none;border:2px solid var(--line-soft);color:var(--text-2);border-radius:99px}
.tile.add svg.i{width:11px;height:11px}

/* switch */
.sw{width:30px;height:18px;border-radius:99px;background:var(--line-soft);position:relative;flex:none;display:inline-block}
.sw::after{content:"";position:absolute;top:2px;left:2px;width:14px;height:14px;border-radius:50%;background:#fffdf7;box-shadow:0 1px 2px rgba(0,0,0,.2);transition:left .12s}
.sw.on{background:var(--good)}
.sw.on::after{left:14px}
[data-theme="dark"] .sw::after{background:#fbf3dd}

/* chips */
.chip{
  display:inline-flex;align-items:center;gap:5px;height:28px;padding:0 10px;border:2px solid var(--line-soft);
  border-radius:999px;background:var(--surface);color:var(--text-1);font:600 12.5px var(--sans);white-space:nowrap;
}
.chip:hover{border-color:var(--line);color:var(--text)}
.chip svg.i{width:13px;height:13px}
.chip.sm{height:26px;padding:0 9px}
.chip.sq{width:26px;padding:0;justify-content:center}
.chip.tog{padding-left:12px}
.chip.on{background:var(--active);border-color:var(--line);color:var(--text)}

.foot{display:flex;align-items:center;gap:6px;height:44px;padding:0 8px;background:var(--band3);border-top:2px solid var(--line-soft)}

/* NEW: Candidate A — quick-switch manager pills right on the Manager row */
.mgr-strip{
  flex:none;display:flex;align-items:center;gap:6px;height:40px;padding:0 8px 0 10px;
}
.mgr-pills{
  flex:1;min-width:0;display:flex;align-items:center;gap:5px;overflow-x:auto;scrollbar-width:none;padding:2px 0;
}
.mgr-pills::-webkit-scrollbar{display:none}
.mgr-pill{
  flex:none;display:inline-flex;align-items:center;gap:5px;height:28px;padding:0 9px 0 7px;
  border-radius:999px;border:2px solid var(--line-soft);background:var(--surface);
  font-size:12.5px;font-weight:600;color:var(--text-1);white-space:nowrap;transition:background .1s,border-color .1s;
}
.mgr-pill:hover{border-color:var(--line);color:var(--text);background:var(--inset)}
.mgr-pill.active{background:var(--active);border-color:var(--line);color:var(--text)}
.mgr-pill .lv{color:var(--text-2);font-weight:500}
.mgr-pill.active .lv{color:var(--text-1)}
.mgr-more{
  flex:none;display:inline-flex;align-items:center;gap:3px;height:28px;padding:0 8px;
  border-radius:999px;border:2px dashed var(--line-soft);background:transparent;
  font-size:12px;font-weight:600;color:var(--text-2);white-space:nowrap;
}
.mgr-more:hover{border-style:solid;border-color:var(--line);background:var(--active);color:var(--text)}

/* NEW: Agent filter pills inside Manager's model */
.agent-tabs{
  flex:none;display:flex;align-items:center;gap:4px;margin:0 0 6px;overflow-x:auto;scrollbar-width:none;
}
.agent-tabs::-webkit-scrollbar{display:none}
.atab{
  flex:none;display:inline-flex;align-items:center;justify-content:center;gap:4px;height:26px;min-width:30px;padding:0 8px;
  border-radius:8px;border:2px solid transparent;background:var(--band3);
  font-size:12px;font-weight:600;color:var(--text-2);white-space:nowrap;
}
.atab:hover{color:var(--text);border-color:var(--line-soft)}
.atab.on{background:var(--active);border-color:var(--line);color:var(--text)}

/* star button on rows */
.star-btn{
  flex:none;width:24px;height:24px;border-radius:6px;border:0;background:transparent;
  display:grid;place-items:center;padding:0;color:var(--line);opacity:.35;
}
.row:hover .star-btn,.row.pick .star-btn,.star-btn.on{opacity:1}
.star-btn.on{color:var(--text)}
.star-btn:hover{background:var(--inset);opacity:1}

/* Pin-combo button at bottom of Reasoning column */
.pin-box{
  flex:none;padding:6px 4px 2px;border-top:2px solid var(--line-soft);margin-top:4px;
}
.pin-combo-btn{
  width:100%;display:flex;align-items:center;justify-content:center;gap:6px;
  height:32px;padding:0 8px;border-radius:10px;border:2px solid var(--line-soft);
  background:var(--surface);color:var(--text-1);font-size:12px;font-weight:600;
}
.pin-combo-btn:hover{border-color:var(--line);color:var(--text)}
.pin-combo-btn.on{background:var(--active);border-color:var(--line);color:var(--text)}

/* fold button */
.fold-btn{
  flex:none;display:flex;align-items:center;gap:6px;height:28px;padding:0 10px;
  border:0;border-radius:9px;background:transparent;color:var(--text-2);font-size:12.5px;font-weight:600;text-align:left;
}
.fold-btn:hover{background:var(--inset);color:var(--text)}

/* NEW: Candidate B — compact floating popover under Manager chip */
.pop-anchor{position:relative;display:inline-flex}
.mgr-pop{
  position:absolute;top:calc(100% + 5px);left:-8px;z-index:20;
  width:332px;background:var(--surface);border:2px solid var(--line);border-radius:14px;
  box-shadow:var(--pop-shadow);padding:6px;display:flex;flex-direction:column;gap:3px;
}
.mgr-pop .sec{padding:2px 6px 2px;min-height:20px}
.pop-row{
  display:flex;align-items:center;gap:7px;height:32px;padding:0 6px 0 8px;
  border-radius:9px;border:2px solid transparent;background:transparent;width:100%;text-align:left;
}
.pop-row:hover{background:var(--inset)}
.pop-row.pick{background:var(--active);border-color:var(--line)}
.pop-row .nm{font-size:13px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.pop-row .lv{font-size:11.5px;color:var(--text-2);font-weight:500;white-space:nowrap}
.pop-row .badge-rec{font-size:10.5px;color:var(--text-2);font-style:italic}
.pop-sep{height:2px;background:var(--line-soft);margin:3px 2px}
.pop-levels{display:flex;align-items:center;gap:3px;padding:2px 4px}
.pop-lv{
  flex:1;height:24px;border-radius:7px;border:1.5px solid transparent;background:var(--band3);
  font-size:11px;font-weight:600;color:var(--text-2);padding:0 4px;
}
.pop-lv:hover{color:var(--text);border-color:var(--line-soft)}
.pop-lv.on{background:var(--active);border-color:var(--line);color:var(--text)}
.pop-foot{display:flex;align-items:center;justify-content:space-between;gap:6px;padding:2px 2px 0}
.pop-action{
  display:inline-flex;align-items:center;gap:5px;height:28px;padding:0 8px;border-radius:8px;
  border:0;background:transparent;color:var(--text-1);font-size:12px;font-weight:600;
}
.pop-action:hover{background:var(--inset);color:var(--text)}
.pop-action.pin-on{color:var(--text)}

/* Today callout */
.wall-note{
  font-size:12px;color:var(--text-2);padding:7px 12px;border-top:2px dashed var(--line-soft);
  background:var(--band3);line-height:1.4;
}
.wall-note b{color:var(--text)}

/* Comparison table */
.cmp{margin-top:16px;border-collapse:collapse;width:100%;max-width:960px;background:var(--surface);border:2px solid var(--line-soft);border-radius:14px;overflow:hidden}
.cmp th,.cmp td{padding:10px 14px;text-align:left;border-bottom:1.5px solid var(--line-soft);font-size:13px;vertical-align:top}
.cmp th{background:var(--band3);font-weight:700;color:var(--text)}
.cmp tr:last-child td{border-bottom:0}
"""

JS = r"""
const LOGOS = __LOGOS__;
const PIX_PATHS = __PIX__;
const DUCK_20 = __DUCK_20__;
const DUCK_22 = __DUCK_22__;

const ICONS = {
  down: '<path d="m7 10 5 5 5-5"/>',
  up: '<path d="m7 14 5-5 5 5"/>',
  right: '<path d="m10 7 5 5-5 5"/>',
  back: '<path d="M19 12H5M11 6l-6 6 6 6"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  check: '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
  wand: '<path d="M4 20 15 9M18 3v4M16 5h4M20 11v3M18.5 12.5h3"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4 4"/>',
  ask: '<path d="M12 20a8 8 0 1 0-7-4.2L4 20l4.2-1A8 8 0 0 0 12 20z"/><path d="M10 10a2 2 0 1 1 2.6 1.9c-.4.2-.6.5-.6.9v.4M12 15.5v.1"/>',
  bolt: '<path d="M13 3 6 13.5h5L10 21l7-10.5h-5z" fill="currentColor"/>',
  gauge: '<path d="M4.5 17a8 8 0 1 1 15 0"/><path d="m12 14 3.5-4"/>',
  star: '<path d="m12 3.5 2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.8l-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z"/>',
};

function ic(name, cls = "i") {
  return `<svg class="${cls}" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>`;
}

function logo(agent, size = 15) {
  const l = LOGOS[agent];
  if (!l) return "";
  return `<svg class="lg" viewBox="${l.vb}" width="${size}" height="${size}" aria-hidden="true"><path d="${l.d}" fill="${l.fill}"/></svg>`;
}

function pix(name) {
  const d = PIX_PATHS[name] || PIX_PATHS["yours"];
  return `<svg class="px" viewBox="0 0 8 8" width="12" height="12" aria-hidden="true"><path d="${d}" fill="currentColor"/></svg>`;
}

const CAP_GROUP = {
  "writes code": "code", "writes tests": "code", "fixes bugs": "code",
  "makes pictures": "make", "searches the web": "lookup", "reads long files": "lookup",
  "analyses data": "lookup", "writes articles": "words", "writes docs": "words",
};

const AGENTS = [
  { id: "claude", name: "Claude Code", short: "Claude" },
  { id: "codex", name: "Codex", short: "Codex" },
  { id: "agy", name: "Antigravity", short: "Agy" },
  { id: "dsh", name: "DeepSeek Harness", short: "DeepSeek" },
  { id: "pi", name: "Pi", short: "Pi" },
];

const ALL_MODELS = [
  { agent: "claude", id: "default", name: "Default model", flagship: false, levels: ["Default","Low","Medium","High","Extra high"] },
  { agent: "claude", id: "opus-5.5", name: "Opus 5.5", flagship: true, levels: ["Default","Low","Medium","High","Extra high"] },
  { agent: "claude", id: "sonnet-5.5", name: "Sonnet 5.5", flagship: true, levels: ["Default","Low","Medium","High"] },
  { agent: "claude", id: "fable-5.1", name: "Fable 5.1", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "claude", id: "haiku-4.5", name: "Haiku 4.5", flagship: false, levels: ["Default","Low","Medium"] },
  { agent: "claude", id: "mythos-5.1", name: "Mythos 5.1", flagship: false, levels: ["Default","High","Extra high"] },

  { agent: "codex", id: "default", name: "Default model", flagship: false, levels: ["Default","Low","Medium","High","Extra high"] },
  { agent: "codex", id: "gpt-6.3-astra", name: "GPT-6.3-Astra", flagship: true, levels: ["Default","Low","Medium","High","Extra high"] },
  { agent: "codex", id: "gpt-6.2-sol", name: "GPT-6.2-Sol", flagship: true, levels: ["Default","Low","Medium","High","Extra high"] },
  { agent: "codex", id: "gpt-6.2-astra", name: "GPT-6.2-Astra", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "codex", id: "gpt-6.1-terra", name: "GPT-6.1 Terra", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "codex", id: "gpt-6.1-sol", name: "GPT-6.1-Sol", flagship: false, levels: ["Default","Medium","High"] },

  { agent: "agy", id: "gemini-4-neon", name: "Gemini 4 Neon", flagship: true, levels: ["Default","Low","Medium","High","Extra high"] },
  { agent: "agy", id: "gemini-4-carbon", name: "Gemini 4 Carbon", flagship: true, levels: ["Default","Low","Medium","High"] },
  { agent: "agy", id: "gemini-4-hydrogen", name: "Gemini 4 Hydrogen", flagship: false, levels: ["Default","Low","Medium","High"] },
  { agent: "agy", id: "agy-opus-5.5", name: "Claude Opus 5.5", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "agy", id: "agy-sonnet-5.5", name: "Claude Sonnet 5.5", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "agy", id: "orch-neon", name: "Orchestrator (Neon)", flagship: false, levels: ["Default"] },

  { agent: "dsh", id: "deepseek-v5", name: "DeepSeek V5", flagship: true, levels: ["Default","Medium","High"] },
  { agent: "dsh", id: "deepseek-r3", name: "DeepSeek R3", flagship: false, levels: ["Default","High"] },

  { agent: "pi", id: "pi-opus", name: "Anthropic / Opus 5.5", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "pi", id: "pi-sonnet", name: "Anthropic / Sonnet 5.5", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "pi", id: "pi-gemini", name: "Google / Gemini 4 Pro", flagship: false, levels: ["Default","Medium","High"] },
  { agent: "pi", id: "pi-qwen", name: "OpenRouter / Qwen 3.5 Coder", flagship: false, levels: ["Default","Medium"] },
];

const WORKERS = [
  { id: "claude", name: "Claude Code", model: "Opus 5.5", lv: "High", tags: ["writes code", "searches the web"], on: true },
  { id: "codex", name: "Codex", model: "GPT-6.3-Astra", lv: "Extra high", tags: ["writes code", "makes pictures"], on: true },
  { id: "agy", name: "Antigravity", model: "Gemini 4 Neon", lv: "Medium", tags: ["writes code", "writes articles", "writes docs", "analyses data", "reads long files", "makes pictures"], on: true },
  { id: "dsh", name: "DeepSeek Harness", model: "Default", lv: "", tags: ["writes code", "writes tests"], on: true },
  { id: "pi", name: "Pi", model: "", lv: "", tags: [], on: false },
];

function shortLevel(lv) {
  if (!lv || lv === "Default") return "";
  if (lv === "Extra high") return "Extra high";
  return lv;
}

function compactLevel(lv) {
  if (!lv || lv === "Default") return "Def";
  if (lv === "Medium") return "Med";
  if (lv === "Extra high") return "XHigh";
  return lv;
}

function comboKey(c) {
  return `${c.agent}:${c.id}:${c.effort}`;
}

function findModel(agent, id) {
  return ALL_MODELS.find(m => m.agent === agent && m.id === id) || ALL_MODELS[1];
}

function renderRail(sel) {
  const items = ["star", "ruddy", "claude", "codex", "agy", "dsh", "pi"];
  return `<nav class="rail">${items.map(k => {
    const inner = k === "star" ? ic("star", "i solid") : k === "ruddy" ? DUCK_20 : logo(k, 17);
    return `<button type="button" class="r${k === sel ? " sel" : ""}" tabindex="-1">${inner}</button>`;
  }).join("")}</nav>`;
}

function renderWorkers() {
  const head = `<div class="sec"><span class="sec-t">Workers</span><span class="sec-n">4/5</span><span class="sp"></span>
    <button type="button" class="chip sm">Start from${ic("down", "i car")}</button>
    <button type="button" class="chip sm sq" title="Assemble">${ic("wand")}</button></div>`;
  const rows = WORKERS.map(w => {
    const mw = w.on
      ? `<button type="button" class="mw">${w.model}${w.lv ? ` <span class="lv">${w.lv}</span>` : ""}${ic("down", "i car")}</button>`
      : `<span class="mw off">Off</span>`;
    const shelf = w.on
      ? w.tags.map(t => `<span class="tile" data-look="${CAP_GROUP[t] || "code"}" title="${t}">${pix(t)}</span>`).join("")
        + `<span class="tile add">${ic("plus")}</span>`
      : "";
    return `<div class="row wk${w.on ? "" : " off"}"><span class="sw${w.on ? " on" : ""}"></span>
      <span class="face">${logo(w.id, 15)}</span>
      <span class="who"><span class="nm">${w.name}</span>${mw}</span>
      <span class="sp"></span><span class="shelf">${shelf}</span></div>`;
  }).join("");
  return head + rows;
}

function renderFoot(kind) {
  const left = kind === "manager"
    ? `<button type="button" class="chip tog">Only this message</button><button type="button" class="chip">Advanced${ic("up", "i car")}</button>`
    : `<button type="button" class="chip">${ic("bolt")}Fast</button>`;
  return `<div class="foot">${left}<span class="sp"></span><button type="button" class="chip">${ic("ask")}Ask first${ic("up", "i car")}</button></div>`;
}

function renderComposerChip(active) {
  const m = findModel(active.agent, active.id);
  const lv = shortLevel(active.effort);
  return `<div class="mp-chip">
    ${DUCK_20}
    <span>${m.name}${lv ? ` <span class="lv">${lv}</span>` : ""}</span>
    <span class="marks">${logo("claude",12)}${logo("codex",12)}${logo("agy",12)}${logo("dsh",12)}</span>
    ${ic("up", "i car")}
  </div>`;
}

/* =========================== TODAY =========================== */
function renderToday() {
  const el = document.getElementById("today-stage");
  const rows = ALL_MODELS.map((m, i) => {
    const on = m.agent === "agy" && m.id === "gemini-4-neon";
    return `<div class="row${on ? " pick" : ""}">${logo(m.agent, 14)}<span class="nm">${m.name}</span><span class="sp"></span>${on ? ic("check", "i ok") : ""}<kbd>${i < 9 ? `⌘${i+1}` : ""}</kbd></div>`;
  }).join("");
  const lv = ["Default","Low","Medium","High","Extra high"].map(l =>
    `<div class="row${l === "High" ? " pick" : ""}"><span class="nm">${l}</span><span class="sp"></span>${l === "High" ? ic("check", "i ok") : ""}</div>`
  ).join("");
  el.innerHTML = `<div class="mp">
    <div class="body">
      ${renderRail("ruddy")}
      <div class="col">
        <div class="row back"><span class="back-btn">${ic("back")}</span>${DUCK_20}<span class="nm">Manager’s model</span></div>
        <div class="search">${ic("search")}<input type="text" placeholder="Search models" readonly></div>
        <div class="list">${rows}</div>
      </div>
      <div class="col side">
        <div class="sec"><span class="sec-t">Reasoning</span><span class="sp"></span><span class="sec-n">Gemini 4 Neon</span></div>
        <div class="list">${lv}</div>
      </div>
    </div>
    <div class="wall-note"><b>24 flat rows</b> across 5 agents · Gemini 4 Neon is row #13 (scrolled off-screen!) · no ★ stars · reasoning not saved per favorite</div>
  </div>`;
}

/* =========================== CANDIDATE A =========================== */
const stateA = {
  active: { agent: "claude", id: "opus-5.5", effort: "Extra high" },
  pinned: [
    { agent: "claude", id: "opus-5.5", effort: "Extra high" },
    { agent: "agy", id: "gemini-4-neon", effort: "High" },
  ],
  filter: "all",
  query: "",
  showAll: false,
  leftView: "setup", // "setup" | "list"
};

function isPinned(state, combo) {
  return state.pinned.some(p => comboKey(p) === comboKey(combo));
}

function togglePin(state, combo) {
  const k = comboKey(combo);
  const idx = state.pinned.findIndex(p => comboKey(p) === k);
  if (idx >= 0) state.pinned.splice(idx, 1);
  else state.pinned.push({ ...combo });
}

function renderListPanel(state, opts) {
  const activeM = findModel(state.active.agent, state.active.id);
  const q = state.query.trim().toLowerCase();

  // Agent filter tabs: "All" + compact agent logo pills so every agent fits without clipping
  const tabsHtml = `<div class="agent-tabs">
    <button type="button" class="atab${state.filter === "all" ? " on" : ""}" data-act="filter" data-val="all">All</button>
    ${AGENTS.map(a => `<button type="button" class="atab${state.filter === a.id ? " on" : ""}" data-act="filter" data-val="${a.id}" title="${a.name}">${logo(a.id, 14)}</button>`).join("")}
  </div>`;

  let listHtml = "";
  let shortcut = 1;
  let activeShownInPinned = false;

  // Pinned combos section (shown when not searching and filter === all)
  if (!q && state.filter === "all" && state.pinned.length > 0) {
    listHtml += `<div class="sec"><span class="sec-t">Pinned managers</span><span class="sec-n">${state.pinned.length}</span></div>`;
    for (const p of state.pinned) {
      const m = findModel(p.agent, p.id);
      const on = comboKey(p) === comboKey(state.active);
      if (on) activeShownInPinned = true;
      const kbd = shortcut <= 9 ? `⌘${shortcut++}` : "";
      listHtml += `<div class="row btn${on ? " pick" : ""}" data-act="pick-combo" data-agent="${p.agent}" data-id="${p.id}" data-effort="${p.effort}">
        ${logo(p.agent, 14)}
        <span class="nm">${m.name}</span>
        ${shortLevel(p.effort) ? `<span class="lv-pill">${shortLevel(p.effort)}</span>` : ""}
        <span class="sp"></span>
        ${on ? ic("check", "i ok") : ""}
        <button type="button" class="star-btn on" title="Unpin manager combo" data-act="toggle-pin-combo" data-agent="${p.agent}" data-id="${p.id}" data-effort="${p.effort}">${ic("star", "i solid")}</button>
        <kbd>${kbd}</kbd>
      </div>`;
    }
  }

  // Models list
  let models = ALL_MODELS.filter(m => state.filter === "all" || m.agent === state.filter);
  if (q) {
    models = ALL_MODELS.filter(m => `${m.name} ${m.agent}`.toLowerCase().includes(q));
  }
  const shouldFold = !q && state.filter === "all" && !state.showAll;
  const shown = shouldFold ? models.filter(m => m.flagship || (m.agent === state.active.agent && m.id === state.active.id)) : models;
  const hiddenCount = models.length - shown.length;

  listHtml += `<div class="sec"><span class="sec-t">${q ? "Matches" : state.filter === "all" ? "Popular models" : AGENTS.find(a => a.id === state.filter)?.name}</span><span class="sec-n">${models.length}</span></div>`;
  for (const m of shown) {
    const modelSelected = m.agent === state.active.agent && m.id === state.active.id;
    const on = modelSelected && !activeShownInPinned;
    const pinnedNow = isPinned(state, { agent: m.agent, id: m.id, effort: modelSelected ? state.active.effort : (m.levels.includes("High") ? "High" : "Default") });
    const kbd = shortcut <= 9 ? `⌘${shortcut++}` : "";
    listHtml += `<div class="row btn${on ? " pick" : ""}" data-act="pick-model" data-agent="${m.agent}" data-id="${m.id}">
      ${logo(m.agent, 14)}
      <span class="nm">${m.name}</span>
      <span class="sp"></span>
      ${on ? ic("check", "i ok") : ""}
      <button type="button" class="star-btn${pinnedNow ? " on" : ""}" title="${pinnedNow ? "Unpin" : "Pin with current reasoning"}" data-act="star-model" data-agent="${m.agent}" data-id="${m.id}">${ic("star", pinnedNow ? "i solid" : "i")}</button>
      <kbd>${kbd}</kbd>
    </div>`;
  }
  if (hiddenCount > 0 || (state.showAll && state.filter === "all" && !q)) {
    listHtml += `<button type="button" class="fold-btn" data-act="toggle-fold">${ic(state.showAll ? "up" : "down", "i car")}${state.showAll ? "Show fewer models" : `Show ${hiddenCount} more models`}</button>`;
  }

  // Right column: Reasoning + Pin combo button
  const activePinned = isPinned(state, state.active);
  const lvHtml = activeM.levels.map(l => {
    const on = state.active.effort === l;
    return `<button type="button" class="row btn${on ? " pick" : ""}" data-act="pick-effort" data-effort="${l}">
      <span class="nm">${l}</span><span class="sp"></span>${on ? ic("check", "i ok") : ""}
    </button>`;
  }).join("");

  const pinLabel = activePinned ? "Pinned manager" : "Pin this combo";
  const pinSub = shortLevel(state.active.effort) ? `${activeM.name} · ${compactLevel(state.active.effort)}` : activeM.name;

  return `<div class="mp">
    <div class="body">
      ${renderRail("ruddy")}
      <div class="col">
        <div class="row back">
          <button type="button" class="back-btn" data-act="back" title="Back to Manager tab">${ic("back")}</button>
          ${DUCK_20}<span class="nm">Manager’s model</span>
        </div>
        <div class="search">${ic("search")}<input type="text" value="${state.query.replace(/"/g, "&quot;")}" placeholder="Search models" data-act="search"></div>
        ${tabsHtml}
        <div class="list">${listHtml}</div>
      </div>
      <div class="col side">
        <div class="sec"><span class="sec-t">Reasoning</span><span class="sp"></span><span class="sec-n">${activeM.name}</span></div>
        <div class="list">${lvHtml}</div>
        <div class="pin-box">
          <button type="button" class="pin-combo-btn${activePinned ? " on" : ""}" data-act="pin-active" title="${pinSub}">
            ${ic("star", activePinned ? "i solid" : "i")}
            <span>${pinLabel}</span>
          </button>
        </div>
      </div>
    </div>
    ${renderFoot("agent")}
  </div>`;
}

function wireListEvents(container, state, rerender, onBack) {
  container.onclick = (e) => {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    const act = btn.dataset.act;
    if (act === "back" && onBack) { onBack(); return; }
    if (act === "filter") { state.filter = btn.dataset.val; rerender(); return; }
    if (act === "toggle-fold") { state.showAll = !state.showAll; rerender(); return; }
    if (act === "toggle-pin-combo") {
      e.stopPropagation();
      togglePin(state, { agent: btn.dataset.agent, id: btn.dataset.id, effort: btn.dataset.effort });
      rerender();
      return;
    }
    if (act === "star-model") {
      e.stopPropagation();
      const m = findModel(btn.dataset.agent, btn.dataset.id);
      const eff = (state.active.agent === m.agent && state.active.id === m.id) ? state.active.effort : (m.levels.includes("High") ? "High" : "Default");
      togglePin(state, { agent: m.agent, id: m.id, effort: eff });
      rerender();
      return;
    }
    if (act === "pick-combo") {
      state.active = { agent: btn.dataset.agent, id: btn.dataset.id, effort: btn.dataset.effort };
      rerender();
      return;
    }
    if (act === "pick-model") {
      const m = findModel(btn.dataset.agent, btn.dataset.id);
      const eff = m.levels.includes(state.active.effort) ? state.active.effort : (m.levels.includes("High") ? "High" : m.levels[0]);
      state.active = { agent: m.agent, id: m.id, effort: eff };
      rerender();
      return;
    }
    if (act === "pick-effort") {
      state.active = { ...state.active, effort: btn.dataset.effort };
      rerender();
      return;
    }
    if (act === "pin-active") {
      togglePin(state, state.active);
      rerender();
      return;
    }
  };
  const inp = container.querySelector('input[data-act="search"]');
  if (inp) {
    inp.oninput = (e) => {
      state.query = e.target.value;
      const pos = e.target.selectionStart;
      rerender();
      const nextInp = container.querySelector('input[data-act="search"]');
      if (nextInp) { nextInp.focus(); nextInp.setSelectionRange(pos, pos); }
    };
  }
}

function renderA() {
  document.getElementById("a-live").innerHTML = renderComposerChip(stateA.active);

  // Left cell: Manager tab (or flipped to list if user clicked All ▾)
  const left = document.getElementById("a-setup");
  if (stateA.leftView === "list") {
    left.innerHTML = renderListPanel(stateA, {});
    wireListEvents(left, stateA, renderA, () => { stateA.leftView = "setup"; renderA(); });
  } else {
    // Build pills: all pinned combos + if active isn't pinned, show active as a pill too
    const pills = [...stateA.pinned];
    if (!isPinned(stateA, stateA.active)) pills.unshift(stateA.active);

    const pillsHtml = pills.map(c => {
      const m = findModel(c.agent, c.id);
      const on = comboKey(c) === comboKey(stateA.active);
      const lv = shortLevel(c.effort);
      return `<button type="button" class="mgr-pill${on ? " active" : ""}" data-act="pick-pill" data-agent="${c.agent}" data-id="${c.id}" data-effort="${c.effort}">
        ${logo(c.agent, 13)}<span>${m.name}</span>${lv ? `<span class="lv">${lv}</span>` : ""}
      </button>`;
    }).join("");

    left.innerHTML = `<div class="mp">
      <div class="body">
        ${renderRail("ruddy")}
        <div class="col">
          <div class="list">
            <div class="sec"><span class="sec-t">Manager</span><span class="sp"></span><label class="ans"><span class="sw on"></span><span>Answers requests</span></label></div>
            <div class="mgr-strip">
              <span class="face duckface">${DUCK_22}</span>
              <div class="mgr-pills">${pillsHtml}</div>
              <button type="button" class="mgr-more" data-act="open-all" title="Browse all models & manage pinned managers">All${ic("down", "i car")}</button>
            </div>
            ${renderWorkers()}
          </div>
        </div>
      </div>
      ${renderFoot("manager")}
    </div>`;

    left.onclick = (e) => {
      const btn = e.target.closest("[data-act]");
      if (!btn) return;
      if (btn.dataset.act === "pick-pill") {
        stateA.active = { agent: btn.dataset.agent, id: btn.dataset.id, effort: btn.dataset.effort };
        renderA();
      } else if (btn.dataset.act === "open-all") {
        stateA.leftView = "list";
        renderA();
      }
    };
  }

  // Right cell: always shows the All models view in sync so user can pin/unpin and watch left update!
  const right = document.getElementById("a-list");
  right.innerHTML = renderListPanel(stateA, {});
  wireListEvents(right, stateA, renderA, () => { stateA.leftView = "setup"; renderA(); });
}

/* =========================== CANDIDATE B =========================== */
const stateB = {
  active: { agent: "claude", id: "opus-5.5", effort: "Extra high" },
  pinned: [
    { agent: "claude", id: "opus-5.5", effort: "Extra high" },
    { agent: "agy", id: "gemini-4-neon", effort: "High" },
  ],
  recent: [
    { agent: "codex", id: "gpt-6.3-astra", effort: "Extra high" },
  ],
  popOpen: true,
  filter: "all",
  query: "",
  showAll: false,
};

function renderB() {
  document.getElementById("b-live").innerHTML = renderComposerChip(stateB.active);
  const left = document.getElementById("b-setup");
  const activeM = findModel(stateB.active.agent, stateB.active.id);
  const activeLv = shortLevel(stateB.active.effort);

  const items = [
    ...stateB.pinned.map(c => ({ ...c, isPin: true })),
    ...stateB.recent.filter(r => !isPinned(stateB, r)).map(c => ({ ...c, isPin: false })),
  ];
  const activePinned = isPinned(stateB, stateB.active);

  const popRows = items.map((c, idx) => {
    const m = findModel(c.agent, c.id);
    const on = comboKey(c) === comboKey(stateB.active);
    const lv = shortLevel(c.effort);
    return `<div class="pop-row${on ? " pick" : ""}" data-act="pop-pick" data-agent="${c.agent}" data-id="${c.id}" data-effort="${c.effort}">
      ${logo(c.agent, 14)}
      <span class="nm">${m.name}</span>
      ${lv ? `<span class="lv">${lv}</span>` : ""}
      ${!c.isPin ? `<span class="badge-rec">recent</span>` : ""}
      <span class="sp"></span>
      ${on ? ic("check", "i ok") : ""}
      <button type="button" class="star-btn${c.isPin ? " on" : ""}" data-act="pop-star" data-agent="${c.agent}" data-id="${c.id}" data-effort="${c.effort}" title="${c.isPin ? "Unpin" : "Pin"}">${ic("star", c.isPin ? "i solid" : "i")}</button>
      <kbd>⌘${idx + 1}</kbd>
    </div>`;
  }).join("");

  const lvStrip = activeM.levels.map(l => {
    const on = stateB.active.effort === l;
    return `<button type="button" class="pop-lv${on ? " on" : ""}" data-act="pop-effort" data-effort="${l}">${compactLevel(l)}</button>`;
  }).join("");

  const popover = stateB.popOpen ? `<div class="mgr-pop">
    <div class="sec"><span class="sec-t">Your managers</span><span class="sec-n">${items.length}</span></div>
    ${popRows}
    <div class="pop-sep"></div>
    <div class="sec"><span class="sec-t">Reasoning</span><span class="sp"></span><span class="sec-n">${activeM.name}</span></div>
    <div class="pop-levels">${lvStrip}</div>
    <div class="pop-sep"></div>
    <div class="pop-foot">
      <button type="button" class="pop-action${activePinned ? " pin-on" : ""}" data-act="pop-pin-active">
        ${ic("star", activePinned ? "i solid" : "i")}${activePinned ? "Pinned" : "Pin this combo"}
      </button>
      <button type="button" class="pop-action" data-act="pop-all">All models${ic("right", "i car")}</button>
    </div>
  </div>` : "";

  left.innerHTML = `<div class="mp allow-pop">
    <div class="body">
      ${renderRail("ruddy")}
      <div class="col">
        <div class="list" style="overflow:visible">
          <div class="sec"><span class="sec-t">Manager</span></div>
          <div class="row mgr">
            <span class="face duckface">${DUCK_22}</span>
            <span class="nm">Ruddy</span>
            <div class="pop-anchor">
              <button type="button" class="mw" aria-expanded="${stateB.popOpen}" data-act="toggle-pop">
                ${logo(stateB.active.agent, 13)}${activeM.name}${activeLv ? ` <span class="lv">${activeLv}</span>` : ""}${ic("down", "i car")}
              </button>
              ${popover}
            </div>
            <span class="sp"></span>
            <label class="ans"><span class="sw on"></span><span>Answers requests</span></label>
          </div>
          ${renderWorkers()}
        </div>
      </div>
    </div>
    ${renderFoot("manager")}
  </div>`;

  left.onclick = (e) => {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    const act = btn.dataset.act;
    if (act === "toggle-pop") { stateB.popOpen = !stateB.popOpen; renderB(); return; }
    if (act === "pop-star") {
      e.stopPropagation();
      togglePin(stateB, { agent: btn.dataset.agent, id: btn.dataset.id, effort: btn.dataset.effort });
      renderB();
      return;
    }
    if (act === "pop-pick") {
      stateB.active = { agent: btn.dataset.agent, id: btn.dataset.id, effort: btn.dataset.effort };
      renderB();
      return;
    }
    if (act === "pop-effort") {
      stateB.active = { ...stateB.active, effort: btn.dataset.effort };
      renderB();
      return;
    }
    if (act === "pop-pin-active") {
      togglePin(stateB, stateB.active);
      renderB();
      return;
    }
    if (act === "pop-all") {
      document.getElementById("b-list").scrollIntoView({ behavior: "smooth", block: "nearest" });
      return;
    }
  };

  const right = document.getElementById("b-list");
  right.innerHTML = renderListPanel(stateB, {});
  wireListEvents(right, stateB, renderB, () => { stateB.popOpen = true; renderB(); });
}

/* =========================== CANDIDATE C =========================== */
const stateC = {
  active: { agent: "agy", id: "gemini-4-neon", effort: "High" },
  pinned: [
    { agent: "claude", id: "opus-5.5", effort: "Extra high" },
    { agent: "agy", id: "gemini-4-neon", effort: "High" },
  ],
  standaloneStarred: [
    { agent: "claude", id: "sonnet-5.5", effort: "Default" },
    { agent: "codex", id: "gpt-6.3-astra", effort: "Extra high" },
  ],
  filter: "all",
  query: "",
  showAll: false,
};

function renderC() {
  document.getElementById("c-live").innerHTML = renderComposerChip(stateC.active);

  const left = document.getElementById("c-list");
  left.innerHTML = renderListPanel(stateC, {});
  wireListEvents(left, stateC, renderC, null);

  // Right cell: ★ Starred tab on the left rail showing Managers + Standalone models
  const right = document.getElementById("c-starred");
  let k = 1;
  const mgrRows = stateC.pinned.map(p => {
    const m = findModel(p.agent, p.id);
    const on = comboKey(p) === comboKey(stateC.active);
    const lv = shortLevel(p.effort);
    return `<div class="row btn${on ? " pick" : ""}" data-act="star-pick-mgr" data-agent="${p.agent}" data-id="${p.id}" data-effort="${p.effort}">
      ${DUCK_20}
      ${logo(p.agent, 13)}
      <span class="nm">${m.name}</span>
      ${lv ? `<span class="lv-pill">${lv}</span>` : ""}
      <span class="sp"></span>
      ${on ? ic("check", "i ok") : ""}
      <kbd>⌘${k++}</kbd>
    </div>`;
  }).join("");

  const soloRows = stateC.standaloneStarred.map(s => {
    const m = findModel(s.agent, s.id);
    const ag = AGENTS.find(a => a.id === s.agent);
    return `<div class="row btn">
      ${logo(s.agent, 14)}
      <span class="nm">${m.name}</span>
      <span class="sub">${ag?.name || ""}</span>
      <span class="sp"></span>
      <kbd>⌘${k++}</kbd>
    </div>`;
  }).join("");

  const activeM = findModel(stateC.active.agent, stateC.active.id);
  const lvHtml = activeM.levels.map(l => {
    const on = stateC.active.effort === l;
    return `<button type="button" class="row btn${on ? " pick" : ""}" data-act="star-effort" data-effort="${l}">
      <span class="nm">${l}</span><span class="sp"></span>${on ? ic("check", "i ok") : ""}
    </button>`;
  }).join("");

  right.innerHTML = `<div class="mp">
    <div class="body">
      ${renderRail("star")}
      <div class="col">
        <div class="search">${ic("search")}<input type="text" placeholder="Search all models" readonly></div>
        <div class="list">
          <div class="sec"><span class="sec-t">Managers</span><span class="sec-n">${stateC.pinned.length}</span></div>
          ${mgrRows || '<div class="row"><span class="sub">Pin a manager combo to keep it here</span></div>'}
          <div class="sec" style="margin-top:6px"><span class="sec-t">Single agents</span><span class="sec-n">${stateC.standaloneStarred.length}</span></div>
          ${soloRows}
        </div>
      </div>
      <div class="col side">
        <div class="sec"><span class="sec-t">Reasoning</span><span class="sp"></span><span class="sec-n">${activeM.name}</span></div>
        <div class="list">${lvHtml}</div>
      </div>
    </div>
    ${renderFoot("agent")}
  </div>`;

  right.onclick = (e) => {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    if (btn.dataset.act === "star-pick-mgr") {
      stateC.active = { agent: btn.dataset.agent, id: btn.dataset.id, effort: btn.dataset.effort };
      renderC();
    } else if (btn.dataset.act === "star-effort") {
      stateC.active = { ...stateC.active, effort: btn.dataset.effort };
      renderC();
    }
  };
}

/* =========================== THEME & INIT =========================== */
function setTheme(t) {
  document.documentElement.dataset.theme = t;
  document.getElementById("th-light").setAttribute("aria-pressed", String(t === "light"));
  document.getElementById("th-dark").setAttribute("aria-pressed", String(t === "dark"));
}

document.getElementById("th-light").onclick = () => setTheme("light");
document.getElementById("th-dark").onclick = () => setTheme("dark");

renderToday();
renderA();
renderB();
renderC();
"""

HTML = f"""<!DOCTYPE html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Manager Model Quick-Switch · Ruddy Mocks</title>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link href="https://fonts.googleapis.com/css2?family=Baloo+2:wght@600;700;800&display=swap" rel="stylesheet">
<style>{CSS}</style>
</head>
<body>
<header class="topbar">
  <div class="topbar-in">
    <h1>{duck_svg(26)} Manager Model Quick-Switch · Mocks</h1>
    <nav>
      <a href="#today">Today</a>
      <a href="#cand-a">A · Inline pills</a>
      <a href="#cand-b">B · Quick popover</a>
      <a href="#cand-c">C · Clean list + ★</a>
      <button type="button" class="theme-btn" id="th-light" aria-pressed="true">Light</button>
      <button type="button" class="theme-btn" id="th-dark" aria-pressed="false">Dark</button>
    </nav>
  </div>
</header>

<main class="wrap">
  <p class="intro">
    <b>Problem:</b> Picking a manager model currently opens a 24+ model flat list across every agent, has no ★ stars, and does not save <b>model + reasoning</b> pairs (like <b>Opus 5.5 · Extra high</b> or <b>Gemini 4 Neon · High</b>).
    Below are three interactive candidates — <span class="hint-pill">Interactive: click pills, ★ stars, agent tabs, and reasoning levels to try them out</span>.
  </p>

  <section class="cand" id="today">
    <div class="cand-head">
      <span class="key">Today</span>
      <h2>Long flat list, no favorites</h2>
    </div>
    <p class="cand-desc">Every usable agent’s models are stacked into one list. To switch from <b>Opus 5.5 · Extra high</b> to <b>Gemini 4 Neon · High</b>, you open the Manager’s model screen, scroll past Claude + Codex models, click Gemini 4 Neon, then check Reasoning.</p>
    <div class="cells">
      <figure class="cell">
        <figcaption><b>Manager’s model (today)</b><span class="size">600 × 372</span></figcaption>
        <div id="today-stage"></div>
      </figure>
    </div>
  </section>

  <section class="cand" id="cand-a">
    <div class="cand-head">
      <span class="key">A</span>
      <h2>Inline quick-switch pills on the Manager tab</h2>
      <span class="rec">Recommended</span>
    </div>
    <p class="cand-desc">
      Move <b>Answers requests</b> up onto the <b>Manager</b> heading line (mirroring Workers’ right-aligned controls). The Manager row becomes a one-click strip of your pinned <b>model + reasoning</b> combos, with an <b>All ▾</b> button at the end for the full list.
      <b>Switching between Opus 5.5 · Extra high and Gemini 4 Neon · High takes 1 click — without ever opening the long list.</b>
      Try pinning a 3rd combo (e.g. GPT-6.3-Astra · Extra high) in the right panel and watch it appear on the left!
    </p>
    <div class="live-bar">
      <span class="live-lbl">Live composer chip:</span>
      <span id="a-live"></span>
      <span class="clicks-badge">1 click from Manager tab</span>
    </div>
    <div class="cells">
      <figure class="cell">
        <figcaption><b>Manager tab</b><span class="size">600 × 372</span><span class="tag-note">Click pills to switch, or All ▾</span></figcaption>
        <div id="a-setup"></div>
      </figure>
      <figure class="cell">
        <figcaption><b>Manager’s model (when you click All ▾)</b><span class="size">600 × 372</span><span class="tag-note">Synced — try ★ pinning combos</span></figcaption>
        <div id="a-list"></div>
      </figure>
    </div>
  </section>

  <section class="cand" id="cand-b">
    <div class="cand-head">
      <span class="key">B</span>
      <h2>Compact popover on the Manager chip</h2>
    </div>
    <p class="cand-desc">
      Keeps the Manager tab <b>100% visually identical to today</b>. Clicking the manager’s model chip opens a small floating menu (just like a worker’s model popover) listing only your <b>pinned + recent</b> manager combos, a compact Reasoning strip, and <b>All models →</b> at the bottom.
    </p>
    <div class="live-bar">
      <span class="live-lbl">Live composer chip:</span>
      <span id="b-live"></span>
      <span class="clicks-badge">2 clicks, zero scrolling</span>
    </div>
    <div class="cells">
      <figure class="cell">
        <figcaption><b>Manager tab + compact popover</b><span class="size">600 × 372</span><span class="tag-note">Click chip, rows, ★, or reasoning</span></figcaption>
        <div id="b-setup"></div>
      </figure>
      <figure class="cell">
        <figcaption><b>All models (opened via “All models →”)</b><span class="size">600 × 372</span><span class="tag-note">Synced with popover</span></figcaption>
        <div id="b-list"></div>
      </figure>
    </div>
  </section>

  <section class="cand" id="cand-c">
    <div class="cand-head">
      <span class="key">C</span>
      <h2>Clean Manager’s list + ★ Starred rail tab</h2>
    </div>
    <p class="cand-desc">
      Zero new UI on the Manager tab itself — instead fixes the <b>Manager’s model</b> view with <b>Pinned managers</b> on top (<code>⌘1</code>, <code>⌘2</code>), <b>Agent filter tabs</b>, and folded long lists.
      Plus a bonus synergy (compatible with A, B, or C): showing your pinned <b>Managers</b> inside the left rail’s <b>★ Starred</b> tab so you can jump straight to a favorite manager even from a single-agent thread.
    </p>
    <div class="live-bar">
      <span class="live-lbl">Live composer chip:</span>
      <span id="c-live"></span>
      <span class="clicks-badge">1 click in ★ tab, or ⌘1 / ⌘2</span>
    </div>
    <div class="cells">
      <figure class="cell">
        <figcaption><b>Manager’s model (redesigned)</b><span class="size">600 × 372</span><span class="tag-note">Pinned on top + Agent filter + fold</span></figcaption>
        <div id="c-list"></div>
      </figure>
      <figure class="cell">
        <figcaption><b>Bonus: ★ Starred tab on left rail</b><span class="size">600 × 372</span><span class="tag-note">Works alongside A, B, or C</span></figcaption>
        <div id="c-starred"></div>
      </figure>
    </div>
  </section>

  <section class="cand">
    <div class="cand-head"><h2>Quick comparison</h2></div>
    <table class="cmp">
      <thead>
        <tr><th>Candidate</th><th>Clicks to switch between Opus 5.5 XHigh ↔ Neon High</th><th>Saves model + reasoning combo?</th><th>Best if…</th></tr>
      </thead>
      <tbody>
        <tr><td><b>A · Inline pills</b></td><td><b>1 click</b> right when Manager tab opens</td><td>Yes — each pill is a saved combo</td><td>You rotate between 2–4 managers constantly and want zero friction</td></tr>
        <tr><td><b>B · Compact popover</b></td><td><b>2 clicks</b> (chip → favorite row)</td><td>Yes — pinned + recent combos</td><td>You want the Manager tab to stay super minimal and match workers’ popover</td></tr>
        <tr><td><b>C · Clean list + ★ tab</b></td><td><b>2 clicks</b> (or <b>1 click</b> from ★ tab / <code>⌘1</code>)</td><td>Yes — pinned combos at top of list</td><td>You don’t want any new controls on the Manager tab, just a clean list</td></tr>
      </tbody>
    </table>
  </section>
</main>

<script>
{JS.replace("__LOGOS__", json.dumps(LOGOS)).replace("__PIX__", json.dumps(PIX_PATHS)).replace("__DUCK_20__", json.dumps(duck_svg(20))).replace("__DUCK_22__", json.dumps(duck_svg(22)))}
</script>
</body>
</html>
"""

out_path = os.path.join(OUT, "index.html")
open(out_path, "w").write(HTML)
print(f"Wrote {out_path} ({len(HTML):,} bytes)")
