#!/usr/bin/env python3
"""Generates mockups/sidebar/round2/*.html. Run from the repo root."""
import json, re, os, html

ROOT = os.getcwd()
OUT = os.path.join(ROOT, "mockups/sidebar/round2")
os.makedirs(OUT, exist_ok=True)
LOGOS = json.load(open(os.path.join(os.path.dirname(__file__), "logos.json")))
r1 = open(os.path.join(ROOT, "mockups/sidebar/d-spaces.html")).read()
DUCK = re.search(r'<svg class="duck".*?</svg>', r1).group(0)


def logo(agent, size=14):
    l = LOGOS[agent]
    return (f'<svg class="agent-logo" viewBox="{l["vb"]}" width="{size}" height="{size}" '
            f'aria-hidden="true"><path d="{l["d"]}" fill="{l["fill"]}"/></svg>')


ICONS = {
    "compose": '<path d="M11 4H6.5A2.5 2.5 0 0 0 4 6.5v11A2.5 2.5 0 0 0 6.5 20h11a2.5 2.5 0 0 0 2.5-2.5V13"/><path d="M17.6 3.6a2 2 0 0 1 2.8 2.8L12 14.8l-3.5.7.7-3.5z"/>',
    "panel": '<rect x="3" y="4" width="18" height="16" rx="4"/><path d="M9 4v16"/>',
    "plus": '<path d="M12 5v14M5 12h14"/>',
    "fork": '<path d="M3 12h4c3.5 0 4.5-6 8-6h5"/><path d="M7 12c3.5 0 4.5 6 8 6h5"/><path d="m17 3 3 3-3 3"/><path d="m17 15 3 3-3 3"/>',
    "team": '<circle cx="9" cy="8" r="3.2"/><path d="M3 19c.6-3.2 3-5 6-5s5.4 1.8 6 5"/><path d="M16 5.2a3.2 3.2 0 0 1 0 5.6M18 14.5c1.7.7 2.7 2.3 3 4.5"/>',
    "phone": '<rect x="7" y="3" width="10" height="18" rx="2.5"/><path d="M11 17.5h2"/>',
    "terminal": '<path d="m4 17 6-6-6-6"/><path d="M12 19h8"/>',
    "draft": '<path d="M17.6 3.6a2 2 0 0 1 2.8 2.8L8 18.8 4 20l1.2-4z"/>',
    "sliders": '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2.2"/><circle cx="9" cy="17" r="2.2"/>',
    "moon": '<path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/>',
    "more": '<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
    "shield": '<path d="M12 3l7 2.6v5.4c0 4.5-3 7.7-7 9-4-1.3-7-4.5-7-9V5.6z"/>',
    "up": '<path d="m6 15 6-6 6 6"/>',
    "down": '<path d="m6 9 6 6 6-6"/>',
    "mic": '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21"/>',
    "send": '<path d="M12 19V5"/><path d="m5 12 7-7 7 7"/>',
}


def ic(name, cls="i"):
    return f'<svg class="{cls}" viewBox="0 0 24 24" aria-hidden="true">{ICONS[name]}</svg>'


CARET = '<svg class="caret" viewBox="0 0 12 12" aria-hidden="true"><path d="M4 2.2 8.6 6 4 9.8z"/></svg>'

FONTS = "".join(
    f'@font-face{{font-family:"Baloo 2";font-weight:{w};font-display:swap;'
    f'src:url("../../../node_modules/@fontsource/baloo-2/files/baloo-2-latin-{w}-normal.woff2") format("woff2");}}\n'
    for w in (600, 700, 800))

# Tokens and today's sidebar rules, copied from src/styles.css and src/sections.css.
BASE_CSS = FONTS + """
:root{--page:#fff8e8;--surface:#fffdf7;--band1:#e9b949;--band2:#f8e9bf;--band3:#faf1dc;--active:#f8e9bf;
--line:#9a825f;--line-soft:#decfaf;--text:#33271b;--text-1:#4c3d2c;--text-2:#725f48;
--good:#48905d;--good-text:#2f6b42;--bad:#d8523e;--bad-text:#b43c2a;
--tile-b:#c5dce4;--tile-c:#d6cdde;--tile-d:#ccdecc;
--sans:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;
--display:"Baloo 2","Arial Rounded MT Bold",system-ui,sans-serif;
--mono:ui-monospace,"SF Mono","JetBrains Mono",Menlo,monospace}
*{box-sizing:border-box}
html,body{margin:0}
body{font-family:var(--sans);color:var(--text);-webkit-font-smoothing:antialiased}
button{font:inherit;color:inherit;cursor:pointer}
.i{width:18px;height:18px;flex:none;fill:none;stroke:currentColor;stroke-width:2;stroke-linecap:round;stroke-linejoin:round}
.i.s{width:13px;height:13px}
.agent-logo{flex:none;display:block}
.dot{flex:none;width:7px;height:7px;background:var(--text);border-radius:50%}
.dot.good{background:var(--good)}
.dot.bad{background:var(--bad)}
.dot.off{background:transparent;border:2px solid var(--line)}
.dot.draft{background:transparent;border:2px solid var(--line)}
.dot.live{animation:pulse 1.6s ease-in-out infinite}
@keyframes pulse{50%{opacity:.45}}
/* the column */
.side{display:flex;flex-direction:column;min-height:0;min-width:0}
.side-top{display:flex;flex:none;align-items:center;gap:8px;min-height:52px;padding:0 6px 0 12px}
.side-toggle{display:grid;place-items:center;width:28px;height:28px;border:0;background:none;border-radius:8px;color:var(--text-1)}
.side-brand{display:flex;flex:1;align-items:center;gap:6px}
.side-brand .duck{width:36px;height:29px;shape-rendering:crispEdges}
.side-brand .word{font-family:var(--display);font-size:21px;font-weight:700;line-height:1;margin-top:3px}
.side-new{flex:none;padding:2px 8px 0}
.new-thread{display:flex;align-items:center;gap:9px;width:100%;min-height:38px;padding:0 7px 0 11px;background:var(--surface);border:2px solid var(--line-soft);border-radius:12px;font-size:13.5px;font-weight:600;text-align:left}
.new-thread:hover{border-color:var(--line)}
.new-thread .word{flex:1}
kbd{flex:none;padding:1px 6px;border:1.5px solid var(--line-soft);border-radius:6px;color:var(--text-2);font-family:inherit;font-size:11.5px;font-weight:600;line-height:16px}
.side-body{display:flex;flex:1;flex-direction:column;gap:2px;min-height:0;padding:10px 8px 12px;overflow-y:auto}
.side-head{display:flex;align-items:center;min-height:34px;padding:0 0 2px 12px}
.label{flex:1;color:var(--text-2);font-size:12px;font-weight:600}
.rb{display:grid;place-items:center;width:28px;height:28px;padding:0;border:0;background:none;border-radius:8px;color:var(--text-1)}
.rb:hover{background:color-mix(in srgb,var(--text) 6%,transparent)}
.side-badge{display:grid;flex:none;place-items:center;min-width:18px;height:18px;padding:0 5px;background:var(--bad-text);border-radius:999px;color:var(--surface);font-size:11.5px;font-weight:700;line-height:1}
.side-work{display:inline-flex;flex:none;align-items:center;gap:3px;padding:0 2px}
.side-work i{width:5px;height:5px;background:var(--good);border-radius:50%;animation:bob 1.2s ease-in-out infinite}
.side-work i:nth-child(2){animation-delay:.15s}.side-work i:nth-child(3){animation-delay:.3s}
@keyframes bob{0%,70%,100%{opacity:.55;transform:none}35%{opacity:1;transform:translateY(-3px)}}
.side-sec{display:flex;flex:none;flex-direction:column;margin-top:4px}
.side-sec-line{display:flex;align-items:center;gap:2px;border-radius:8px}
.side-sec-line:hover{background:color-mix(in srgb,var(--text) 6%,transparent)}
.side-sec-line.here{background:var(--active)}
.side-sec-head{display:flex;flex:1;align-items:center;gap:7px;min-width:0;min-height:30px;padding:0 8px 0 9px;background:transparent;border:0;border-radius:8px;color:var(--text-2);font-size:12.5px;font-weight:600;text-align:left}
.side-sec-line.here .side-sec-head{color:var(--text)}
.caret{flex:none;width:10px;height:10px;fill:currentColor;transform:rotate(90deg)}
.side-sec-head .name{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.side-sec-rows{display:flex;flex-direction:column;gap:1px;padding:1px 0 5px}
.side-line{position:relative}
.side-fold{position:absolute;top:50%;left:6px;z-index:1;display:grid;place-items:center;width:19px;height:19px;margin-top:-9.5px;padding:0;background:transparent;border:0;border-radius:6px;color:var(--text-1);opacity:0}
.side-fold .caret{width:9px;height:9px}
.side-fold.shut .caret{transform:none}
.side-line:hover .side-fold{opacity:1}
.side-line.has-forks:hover .side-thread>.dot{visibility:hidden}
.side-thread{display:flex;align-items:center;gap:9px;width:100%;min-height:31px;padding:0 10px 0 12px;background:transparent;border:0;border-radius:10px;font-size:13.5px;text-align:left}
.side-thread:hover{background:color-mix(in srgb,var(--text) 6%,transparent)}
.side-thread.cur{background:var(--active)}
.side-thread.asked{gap:8px}
.side-thread .title{flex:1;min-width:0;overflow:hidden;font-weight:500;text-overflow:ellipsis;white-space:nowrap}
.side-thread.cur .title,.side-thread.waits .title{font-weight:600}
.side-thread.draft .title{font-style:italic;font-weight:600}
.when{flex:none;color:var(--text-2);font-size:12px;font-variant-numeric:tabular-nums;white-space:nowrap}
.side-pen{display:inline-flex;color:var(--text-1)}
.mk{display:inline-flex;flex:none;align-items:center;gap:3px;color:var(--text-2);font-size:12px}
.side-fork-count{display:inline-flex;flex:none;align-items:center;gap:3px;color:var(--text-2);font-size:12px;font-variant-numeric:tabular-nums}
.side-fork-count .i{width:12px;height:12px}
.side-fork-count.bad{color:var(--bad-text);font-weight:600}
.side-forks{position:relative;display:flex;flex-direction:column;gap:1px;padding-left:20px}
.side-forks::before{position:absolute;top:1px;bottom:6px;left:14.5px;width:2px;background:var(--line-soft);border-radius:1px;content:""}
.side-more{display:inline-flex;align-self:flex-start;align-items:center;gap:5px;min-height:28px;padding:0 10px 0 12px;background:transparent;border:0;border-radius:10px;color:var(--text-2);font-size:12.5px}
.side-more .i{width:12px;height:12px}
.side-foot{display:flex;flex:none;align-items:center;gap:2px;padding:6px 6px 8px}
.side-agents{display:flex;flex:1;align-items:center;gap:7px;min-width:0;min-height:34px;padding:0 8px;background:transparent;border:0;border-radius:12px;color:var(--text-1);font-size:13px;text-align:left}
.side-agents:hover{background:color-mix(in srgb,var(--text) 6%,transparent)}
.side-agents .dot{width:8px;height:8px}
.side-agents .name{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.side-foot .rb.phone{color:var(--good-text)}
"""

# s1: display names with a colour square, "2 min", round agent logos in the foot.
S1_CSS = """
.sq{flex:none;width:12px;height:12px;border-radius:4px;background:var(--pc);box-shadow:inset 0 0 0 1.5px color-mix(in srgb,var(--line) 45%,transparent)}
.side-sec-head .caret{width:8px;height:8px;margin-right:-2px}
.agent-faces{display:flex;align-items:center}
.agent-faces{gap:4px}
.face{display:grid;place-items:center;width:22px;height:22px;background:var(--surface);border:2px solid var(--line-soft);border-radius:50%}
.face .agent-logo{width:12px;height:12px}
.face.pi .agent-logo,.face.agy .agent-logo{width:10px;height:10px}
"""

# s2: the current row as a pill with New thread's outline, rings for states, quiet headers.
S2_CSS = """
.side-thread.cur{background:var(--surface);box-shadow:inset 0 0 0 2px var(--line-soft);border-radius:999px}
.ring{flex:none;position:relative;width:10px;height:10px;border-radius:50%;border:2px solid var(--line)}
.ring.done{background:var(--good);border-color:var(--good)}
.ring.wait{border-color:var(--bad)}
.ring.wait::after{content:"";position:absolute;inset:1px;border-radius:50%;background:var(--bad)}
.ring.work{border:2px dashed var(--good);animation:spin 2.4s linear infinite}
@keyframes spin{to{transform:rotate(360deg)}}
.side-line.has-forks:hover .side-thread>.ring{visibility:hidden}
.side-forks::before{left:16px}
.side-sec-line.here{background:transparent}
.side-sec-head{font-size:12px;color:var(--text-2)}
.side-sec-line.here .side-sec-head{color:var(--text-1)}
.side-sec-head .caret{opacity:0}
.side-sec-line:hover .caret{opacity:1}
.side-sec-head .side-badge{min-width:16px;height:16px;font-size:10.5px;padding:0 4px}
"""

# s3: meta only on hover or on the open row; waiting badges stay; more air between projects.
S3_CSS = """
.side-sec{margin-top:12px}
.side-sec:first-of-type{margin-top:4px}
.side-thread .when,.side-thread .mk{opacity:0;transition:opacity .12s}
.side-thread:hover .when,.side-thread:hover .mk,.side-thread.cur .when,.side-thread.cur .mk{opacity:1}
"""

# --- the window around the column (as round 1) ---
WIN_CSS = """
body{display:flex;align-items:center;justify-content:center;min-height:625px;background:#efe5cf}
.win{width:1000px;height:625px;flex:none;display:grid;grid-template-columns:280px 1fr;background:var(--page);overflow:hidden;border-radius:12px}
.card{margin:8px 8px 8px 4px;background:var(--surface);border:2px solid var(--line-soft);border-radius:16px;display:flex;flex-direction:column;min-width:0}
.card-top{display:flex;justify-content:flex-end;align-items:center;gap:10px;padding:12px 14px}
.pill{display:inline-flex;align-items:center;gap:6px;height:30px;padding:0 13px;background:var(--surface);border:2px solid var(--line-soft);border-radius:999px;font-size:13px;font-weight:600}
.pill .i{width:15px;height:15px}
.hero{flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;padding-bottom:60px}
.ask{display:flex;align-items:flex-end;gap:10px;width:560px;margin-bottom:12px}
.ask .duck{width:40px;height:32px;shape-rendering:crispEdges}
.bubble{font-family:var(--display);font-weight:700;font-size:21px;line-height:1;padding:12px 18px 9px;background:var(--band3);border:2px solid var(--line-soft);border-radius:16px}
.composer{width:580px;border:2px solid var(--line);border-radius:14px;background:var(--surface);padding:12px 12px 8px}
.ph{font-family:var(--mono);font-size:13px;color:var(--text-2);padding:2px 4px 16px}
.tools{display:flex;align-items:center;gap:8px;color:var(--text-1);font-size:12.5px;font-weight:600}
.tools .sp{flex:1}
.tools .i{width:16px;height:16px}
.tchip{display:inline-flex;align-items:center;gap:5px;padding:4px 6px}
.tchip .i.s{width:11px;height:11px}
.send{display:grid;place-items:center;width:32px;height:32px;border-radius:50%;background:var(--band1);border:2px solid #d9a82e}
.waiting{width:580px;margin-top:22px;border:2px solid var(--line-soft);border-radius:14px;background:var(--band3);padding:6px 12px 10px}
.waiting .wl{font-size:11.5px;font-weight:600;color:var(--text-2);margin-bottom:8px}
.wrow{display:flex;align-items:center;gap:10px}
.wrow .dot{width:8px;height:8px}
.wrow .tx{flex:1;min-width:0}
.wrow b{display:block;font-size:13px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.wrow small{display:block;font-size:12px;color:var(--text-2);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
"""

PROJECTS = {
    "dev-movie": ("Dev Movie", "#f6c9b4"),
    "ruddy-app": ("Ruddy App", "#f3dcab"),
    "api-gateway": ("API Gateway", "#ccdecc"),
    "docs-site": ("Docs Site", "#d6cdde"),
    "infra-scripts": ("Infra Scripts", "#c5dce4"),
}


def when(t, style):
    """style 0 = today's '2m', 1 = '2 min'."""
    if style == 0:
        return t
    n, u = re.match(r"(\d+)(\w+)", t).groups()
    return f"{n} " + {"m": "min", "h": "h", "d": "days" if n != "1" else "day"}[u]


def state_mark(state, mode):
    """state: idle | work | wait | done. mode 'dot' (today) or 'ring' (s2)."""
    if mode == "ring":
        return f'<span class="ring {state}" aria-hidden="true"></span>'
    return {"idle": '<span class="dot off"></span>', "done": '<span class="dot off"></span>',
            "work": '<span class="dot good live"></span>', "wait": '<span class="dot bad live"></span>'}[state]


def row(t, opt, kids=None):
    """One thread row. t: dict(title, state, time, agent, marks, cur, draft)."""
    cls = ["side-thread"]
    if t.get("agent"): cls.append("asked")
    if t.get("cur"): cls.append("cur")
    if t["state"] == "wait": cls.append("waits")
    if t.get("draft"): cls.append("draft")
    parts = []
    parts.append('<span class="dot draft"></span>' if t.get("draft") else state_mark(t["state"], opt["dots"]))
    if t.get("agent"): parts.append(logo(t["agent"]))
    parts.append(f'<span class="title">{html.escape(t["title"])}</span>')
    for m in t.get("marks", []):
        parts.append(f'<span class="mk {m}" title="{m}">{ic(m, "i s")}</span>')
    if t["state"] == "wait" and t.get("agent"):
        parts.append('<span class="side-badge" title="Waiting on you">1</span>')
    elif t.get("draft"):
        parts.append('<span class="when">draft</span>')
    elif t["state"] in ("idle", "done") or t.get("agent"):
        if t.get("time"): parts.append(f'<span class="when">{when(t["time"], opt["time"])}</span>')
    return f'<button class="{" ".join(cls)}" title="{html.escape(t["title"])}">{"".join(parts)}</button>'


def family(t, opt):
    kids = t.get("kids", [])
    if not kids:
        return f'<div class="side-line">{row(t, opt)}</div>'
    fold = f'<button class="side-fold" title="Hide agents and forks">{CARET}</button>'
    return (f'<div class="side-line has-forks">{fold}{row(t, opt)}</div>'
            f'<div class="side-forks">{"".join(row(k, opt) for k in kids)}</div>')


DATA = [
    ("dev-movie", "badge1", [
        {"title": "Dev movie: how Ruddy works", "state": "idle", "time": "2m", "cur": True, "kids": [
            {"title": "voice", "state": "work", "time": "6m", "agent": "claude"},
            {"title": "frames", "state": "idle", "time": "4m", "agent": "codex"},
            {"title": "render", "state": "wait", "agent": "claude"}]}], None),
    ("ruddy-app", "badge6", [
        {"title": "Per-project resume window", "state": "wait"},
        {"title": "Tidy the changelog", "state": "work", "marks": ["phone"]},
        {"title": "Remote P2P explainer", "state": "idle", "time": "2m", "s2": "done"},
        {"title": "Router rules", "state": "idle", "time": "12m", "kids": [
            {"title": "Router rules · 10 min window", "state": "wait"}]},
        {"title": "Plan a cache for the model list", "state": "wait"}], "Show all 13"),
    ("api-gateway", "work", [
        {"title": "Rate limit headers", "state": "work"},
        {"title": "Load test the limiter", "state": "idle", "time": "12m", "marks": ["terminal"]},
        {"title": "Seed the staging database", "state": "idle", "time": "50m"}], None),
    ("docs-site", "badge1", [
        {"title": "Check the walkthrough video", "state": "wait"},
        {"title": "Fix broken anchors", "state": "idle", "time": "3d"}], None),
    ("infra-scripts", None, [
        {"title": "Back up the deploy keys", "state": "idle", "time": "2d"},
        {"title": "Bump Node in CI", "state": "idle", "time": "5d"}], None),
]


def column(opt):
    secs = []
    for key, state, threads, more in DATA:
        label, color = PROJECTS[key]
        name = (f'<span class="sq" style="--pc:{color}"></span><span class="name">{label}</span>'
                if opt["names"] else f'<span class="name">{key}</span>')
        end = ""
        if state and state.startswith("badge"):
            end = f'<span class="side-badge" title="{state[5:]} waiting on you">{state[5:]}</span>'
        elif state == "work":
            end = '<span class="side-work" title="Working"><i></i><i></i><i></i></span>'
        here = " here" if (key == "dev-movie" and opt.get("home")) else ""
        rows = []
        for t in threads:
            t = dict(t)
            if opt["dots"] == "ring" and t.get("s2"): t["state"] = t["s2"]
            if not opt.get("home") and t.get("cur"): t["cur"] = True
            elif t.get("cur"): t["cur"] = False
            rows.append(family(t, opt))
        if more:
            rows.append(f'<button class="side-more">{more} {ic("down")}</button>')
        secs.append(f'<div class="side-sec"><div class="side-sec-line{here}"><button class="side-sec-head">{CARET}{name}{end}</button></div>'
                    f'<div class="side-sec-rows">{"".join(rows)}</div></div>')
    if opt["foot"] == "faces":
        faces = "".join(f'<span class="face {a}" title="{n} · ready">{logo(a, 12)}</span>' for a, n in
                        [("claude", "Claude Code"), ("codex", "Codex"), ("dsh", "DeepSeek Harness"), ("pi", "Pi"), ("agy", "Antigravity")])
        agents = f'<button class="side-agents" title="Claude Code, Codex, DeepSeek Harness, Pi, Antigravity · ready"><span class="agent-faces">{faces}</span></button>'
    else:
        agents = '<button class="side-agents"><span class="dot good"></span><span class="name">Claude Code, Codex +3</span></button>'
    return f"""<aside class="side">
  <div class="side-top"><button class="side-toggle" title="Hide projects">{ic("panel")}</button><span class="side-brand">{DUCK}<span class="word">ruddy</span></span></div>
  <div class="side-new"><button class="new-thread">{ic("compose")}<span class="word">New thread</span><kbd>⌘N</kbd></button></div>
  <div class="side-body">
    <div class="side-head"><span class="label">Projects</span><button class="rb" title="Add a project">{ic("plus")}</button></div>
    {"".join(secs)}
  </div>
  <div class="side-foot">{agents}<button class="rb phone" title="Phone">{ic("phone")}</button><button class="rb" title="Settings">{ic("sliders")}</button><button class="rb" title="Dark">{ic("moon")}</button></div>
</aside>"""


CARD = f"""<main class="card">
  <div class="card-top"><button class="pill">{ic("panel")} Review</button><button class="rb">{ic("more")}</button></div>
  <div class="hero">
    <div class="ask">{DUCK}<div class="bubble">What’s next in dev-movie?</div></div>
    <div class="composer">
      <div class="ph">&gt; Ask anything in dev-movie</div>
      <div class="tools"><span class="rb">{ic("plus")}</span><span class="rb">/</span>
        <span class="tchip">{ic("shield")} Ask first {ic("up", "i s")}</span><span class="sp"></span>
        <span class="tchip">{logo("claude", 15)} Default model {ic("up", "i s")}</span>
        <span class="rb">{ic("mic")}</span><span class="send">{ic("send")}</span></div>
    </div>
    <div class="waiting"><div class="wl">Waiting on you</div>
      <div class="wrow"><span class="dot bad"></span><div class="tx"><b>Render frames/ and the voice-over into out/dev-movie.mp4</b><small>Render frames/ and the voice-over into out/dev-movie.mp4, 1080p, with …</small></div><button class="pill">Open</button></div>
    </div>
  </div>
</main>"""


def page(title, css, body, note):
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<!-- Mockup only (round 2). {note}
     Self-contained: inline CSS; duck from src/assets/duck.json, agent marks from src/components/AgentLogo.tsx;
     Baloo 2 from the repo's node_modules. -->
<style>
{css}
</style>
</head>
<body>
{body}
</body>
</html>
"""


def window(opt, extra_css, title, note):
    body = f'<div class="win">\n{column(opt)}\n{CARD}\n</div>'
    open(os.path.join(OUT, opt["file"]), "w").write(page(title, BASE_CSS + S1_CSS + extra_css + WIN_CSS, body, note))


window({"file": "s1-tidy.html", "names": True, "time": 1, "dots": "dot", "foot": "faces"}, "",
       "Ruddy sidebar · S1 整理 Tidy", "Today's sidebar with display names, '2 min' times and agent faces in the foot.")
window({"file": "s2-soft.html", "names": True, "time": 1, "dots": "ring", "foot": "faces"}, S2_CSS,
       "Ruddy sidebar · S2 柔和 Soft", "S1 + the open thread as an outlined pill, rings for states, quieter project headers. 'Remote P2P explainer' shown as done (filled) to show that ring.")
window({"file": "s3-quiet.html", "names": True, "time": 1, "dots": "dot", "foot": "faces"}, S3_CSS,
       "Ruddy sidebar · S3 安静 Quiet", "S1 + times and marks only on hover or on the open row; waiting badges always; more air between projects.")
