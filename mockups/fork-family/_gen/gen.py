#!/usr/bin/env python3
"""Forks of a manager thread and their workers in the sidebar: today and three candidates.

Run from the repo root: python3 -I mockups/fork-family/_gen/gen.py
Writes mockups/fork-family/index.html (all side by side) and one page per candidate.
"""
import html, json, os

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.dirname(HERE)
LOGOS = json.load(open(os.path.join(HERE, "logos.json")))


def logo(agent, size=14):
    l = LOGOS[agent]
    return (f'<svg class="agent-logo" viewBox="{l["vb"]}" width="{size}" height="{size}" aria-hidden="true">'
            f'<path d="{l["d"]}" fill="{l["fill"]}"/></svg>')


FORK = ('<svg class="i fk" viewBox="0 0 24 24" aria-hidden="true"><path d="M2.8 12h3.5C10.5 12 10 6 15 6h5M6.3 12C10.5 12 10 18 15 18h5'
        'M17.4 2.8 20.8 6l-3.4 3.2M17.4 14.8l3.4 3.2-3.4 3.2"/></svg>')
TEAM = ('<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><circle cx="9" cy="8" r="3.2"/><path d="M3 19c.6-3.2 3-5 6-5s5.4 1.8 6 5"/>'
        '<path d="M16 5.2a3.2 3.2 0 0 1 0 5.6M18 14.5c1.7.7 2.7 2.3 3 4.5"/></svg>')
CARET = '<svg class="caret" viewBox="0 0 12 12" aria-hidden="true"><path d="M4 2.2 8.6 6 4 9.8z"/></svg>'
FOLDER = ('<svg class="folder" viewBox="0 0 24 24" aria-hidden="true"><path d="M2.4 8.6c0-3.3 1.5-4.8 4.8-4.8H9c1.6 0 2.3.7 3.2 1.9l.8 1h3.8'
          'c3.3 0 4.8 1.6 4.8 4.8v3.9c0 3.3-1.6 4.9-4.9 4.9H7.3c-3.3 0-4.9-1.6-4.9-4.9Z"/></svg>')
MORE = '<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/></svg>'

# --- sample data: the user's own Ruddy App sidebar of 2026-12-20, one fork added -------------

def W(name, agent, state="idle", time="", unread=False):
    return {"kind": "worker", "title": name, "agent": agent, "state": state, "time": time, "unread": unread}


LEADS = [
    {"title": "How do you display the fork I'm in and its workers", "state": "work", "time": "",
     "workers": [W("forkstd", "agy", "work", "3 min")], "forks": []},
    {"title": "你给我讲讲现在 Ruddy 这个 manager。管理…", "state": "idle", "time": "40 min",
     "workers": [W("delete-mock", "claude", time="52 min"), W("delete-impl", "claude", time="45 min")],
     "forks": [
         {"title": "你给我看看二和三有没有什么好的处理方法", "state": "work", "time": "", "cur": True,
          "workers": [W("team-noclone", "claude", "idle", "6 min", unread=True), W("review-two", "codex", "wait")]},
         {"title": "那第三种呢？", "state": "idle", "time": "2 h", "workers": []},
     ]},
    {"title": "现在有一个问题就是我感觉我感觉就是除了…", "state": "idle", "time": "1 h",
     "workers": [W("codex-think", "codex", time="58 min")] + [W(f"claude-p{i}", "claude", time="1 h", unread=i in (5, 7)) for i in range(1, 8)],
     "forks": [], "shut": True},
    {"title": "Can you continue working on the website…", "state": "idle", "time": "3 h",
     "workers": [W("team-agy", "agy", time="3 h"), W("usecase-icons", "codex", time="3 h"), W("site-zh", "agy", time="3 h")],
     "forks": [], "shut": True},
]

# --- pieces ------------------------------------------------------------------------------------


def dot(state):
    return {"idle": '<span class="dot off"></span>', "work": '<span class="dot good live"></span>',
            "wait": '<span class="dot bad live"></span>'}[state]


def needs(t):
    return t["state"] == "wait"


def row(t, lead_mark="", tail="", extra=""):
    """One row: state dot, a mark (agent logo or fork), the title, then what goes at its end."""
    cls = ["row"]
    if t.get("cur"): cls.append("cur")
    if t.get("unread"): cls.append("unread")
    if needs(t): cls.append("waits")
    if t["kind"] == "worker": cls.append("worker")
    mark = logo(t["agent"]) if t["kind"] == "worker" else lead_mark
    if t["kind"] == "worker" and needs(t):
        end = '<span class="badge" title="Waiting on you">1</span>'
    elif t["state"] == "work" and t["kind"] != "worker":
        end = ""
    else:
        end = f'<span class="when">{t["time"]}</span>' if t["time"] else ""
    tip = html.escape(t["title"])
    return (f'<button class="{" ".join(cls)}" title="{tip}">{dot(t["state"])}{mark}'
            f'<span class="title">{tip}</span>{extra}{tail}{end}</button>')


def count(icon, n, bad=False, tip=""):
    return f'<span class="cnt{" bad" if bad else ""}" title="{tip}">{icon}{n}</span>'


def line(inner, fold=False, shut=False, cls=""):
    f = f'<span class="fold{" shut" if shut else ""}">{CARET}</span>' if fold else ""
    return f'<div class="line{" has-kids" if fold else ""}{" " + cls if cls else ""}">{f}{inner}</div>'


def group(rows, cls=""):
    return f'<div class="kids{" " + cls if cls else ""}">{"".join(rows)}</div>'


def project(body, name="Ruddy App"):
    return (f'<section class="proj"><div class="proj-head">{FOLDER}<span class="name">{name}</span>'
            f'<span class="more">{MORE}</span></div><div class="proj-rows">{body}</div></section>')


def column(body, label):
    return (f'<aside class="side" aria-label="{label}"><div class="side-label">Projects</div>{project(body)}</aside>')


# --- Today: a fork and the fork's workers all hang under the root, workers first -----------


def today(folded):
    out = []
    for L in LEADS:
        all_workers = L["workers"] + [w for f in L["forks"] for w in f["workers"]]
        forks = L["forks"]
        kids = all_workers + forks
        shut = L.get("shut") or (folded and forks)
        if not kids:
            out.append(line(row({**L, "kind": "lead"})))
            continue
        if shut:
            tail = count(TEAM, len(all_workers), any(map(needs, all_workers)), "agents")
            if forks: tail += count(FORK, len(forks), any(map(needs, forks)), "forks")
            out.append(line(row({**L, "kind": "lead", "cur": False}, tail=tail), True, True))
            continue
        out.append(line(row({**L, "kind": "lead"}), True))
        out.append(group([row(k if k.get("kind") == "worker" else {**k, "kind": "fork"}) for k in kids]))
    return "".join(out)


# --- A Tree: each thread keeps its own; a fork carries the fork mark and its workers step in --


def tree(folded):
    out = []
    for L in LEADS:
        ws, forks = L["workers"], L["forks"]
        if not ws and not forks:
            out.append(line(row({**L, "kind": "lead"})))
            continue
        shut = L.get("shut") or (folded and forks)
        if shut:
            tail = count(TEAM, len(ws), any(map(needs, ws)), "agents") if ws else ""
            fork_waits = any(needs(w) for f in forks for w in f["workers"]) or any(map(needs, forks))
            if forks: tail += count(FORK, len(forks), fork_waits, "forks")
            out.append(line(row({**L, "kind": "lead"}, tail=tail), True, True))
            continue
        out.append(line(row({**L, "kind": "lead"}), True))
        kids = [row(w) for w in ws]
        for f in forks:
            fk = {**f, "kind": "fork"}
            if f["workers"]:
                kids.append(line(row(fk, FORK), True))
                kids.append(group([row(w) for w in f["workers"]], "step"))
            else:
                kids.append(line(row(fk, FORK)))
        out.append(group(kids))
    return "".join(out)


# --- B Lane: a fork is a thread of its own, right under its parent, joined by a branch lane ----


def lane(folded):
    out = []
    for L in LEADS:
        ws, forks = L["workers"], L["forks"]
        fam = []
        shut = L.get("shut")
        if ws and not shut and not (folded and forks):
            fam.append(line(row({**L, "kind": "lead"}), True))
            fam.append(group([row(w) for w in ws]))
        elif ws:
            fam.append(line(row({**L, "kind": "lead"}, tail=count(TEAM, len(ws), any(map(needs, ws)), "agents")), True, True))
        else:
            fam.append(line(row({**L, "kind": "lead"})))
        for f in forks:
            fk = {**f, "kind": "fork"}
            fshut = folded and f["workers"]
            if f["workers"] and not fshut:
                fam.append(line(row(fk, FORK), True, cls="branch"))
                fam.append(group([row(w) for w in f["workers"]]))
            elif f["workers"]:
                fam.append(line(row(fk, FORK, tail=count(TEAM, len(f["workers"]), any(map(needs, f["workers"])), "agents")), True, True, cls="branch"))
            else:
                fam.append(line(row(fk, FORK), cls="branch"))
        out.append(f'<div class="lane{" with" if forks else ""}">{"".join(fam)}</div>')
    return "".join(out)


# --- C Faces: workers ride on their thread's row as a stack of agent faces; only forks nest ---


def faces(ws, limit=3):
    if not ws:
        return ""
    shown = ws[:limit]
    bits = []
    for w in shown:
        st = " work" if w["state"] == "work" else " wait" if needs(w) else ""
        bits.append(f'<span class="face{st}" title="{html.escape(w["title"])}">{logo(w["agent"], 10)}</span>')
    if len(ws) > limit:
        bits.append(f'<span class="face plus">+{len(ws) - limit}</span>')
    bad = any(map(needs, ws))
    return f'<span class="faces{" bad" if bad else ""}" title="{len(ws)} agents">{"".join(bits)}</span>'


def face_rows(folded):
    out = []
    for L in LEADS:
        ws, forks = L["workers"], L["forks"]
        lead = {**L, "kind": "lead", "time": "" if ws else L["time"]}
        if not forks:
            out.append(line(row(lead, tail=faces(ws))))
            continue
        if folded:
            fork_waits = any(needs(w) for f in forks for w in f["workers"])
            out.append(line(row(lead, tail=faces(ws) + count(FORK, len(forks), fork_waits, "forks")), True, True))
            continue
        out.append(line(row(lead, tail=faces(ws)), True))
        kids = []
        for f in forks:
            fk = {**f, "kind": "fork", "time": "" if f["workers"] else f["time"]}
            if f.get("cur") and not folded:
                # the thread on screen: its stack is open and its workers show under it
                kids.append(line(row(fk, FORK, tail=faces(f["workers"]).replace('class="faces', 'class="faces open')), True))
                kids.append(group([row(w) for w in f["workers"]], "step"))
            else:
                kids.append(line(row(fk, FORK, tail=faces(f["workers"]))))
        out.append(group(kids))
    return "".join(out)


CANDIDATES = [
    ("today", "Today", "The fork and its workers both hang under the root: team-noclone and review-two read as the parent's.", today),
    ("a-tree", "A · Tree", "Claude Code nested sessions, VS Code and Finder outlines: each thread keeps its own; forks step in.", tree),
    ("b-lane", "B · Branch lane", "ChatGPT branches, Git graphs: a fork is a thread of its own beside its parent, joined by a lane.", lane),
    ("c-faces", "C · Faces", "Slack replies, Linear sub-issues: workers as faces on their thread's row; only forks nest.", face_rows),
]

CSS = """
@font-face{font-family:"Baloo 2";font-weight:700;src:url("../../node_modules/@fontsource/baloo-2/files/baloo-2-latin-700-normal.woff2") format("woff2")}
:root{--page:#fff8e8;--surface:#fffdf7;--band1:#e9b949;--band2:#f8e9bf;--band3:#faf1dc;--active:#f3e7c2;
--line:#9a825f;--line-soft:#decfaf;--text:#33271b;--text-1:#4c3d2c;--text-2:#725f48;
--good:#48905d;--bad:#d8523e;--bad-text:#b43c2a;
--sans:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;--display:"Baloo 2","Arial Rounded MT Bold",system-ui,sans-serif}
*{box-sizing:border-box}
html,body{margin:0}
body{font-family:var(--sans);color:var(--text);background:#efe5cf;-webkit-font-smoothing:antialiased;padding:28px 32px 48px}
button{font:inherit;color:inherit;cursor:pointer}
h1{font-family:var(--display);font-size:28px;margin:0 0 2px}
.sub{color:var(--text-2);font-size:13px;margin:0 0 22px}
.scene{font-family:var(--display);font-size:18px;margin:26px 0 10px}
.grid{display:grid;grid-template-columns:repeat(4,300px);gap:22px;align-items:start}
.cand h2{font-family:var(--display);font-size:19px;margin:0}
.cand p{margin:2px 0 10px;color:var(--text-2);font-size:12px;line-height:1.4;min-height:34px}
.i{width:13px;height:13px;flex:none;fill:none;stroke:currentColor;stroke-width:2;stroke-linecap:round;stroke-linejoin:round}
.agent-logo{flex:none;display:block}
/* the column */
.side{width:300px;background:var(--page);border-radius:14px;padding:8px 8px 12px}
.side-label{color:var(--text-2);font-size:12px;font-weight:600;padding:8px 12px 8px}
.proj{background:var(--surface);border:1.5px solid var(--line-soft);border-radius:14px;padding:3px}
.proj-head{display:flex;align-items:center;gap:8px;min-height:34px;padding:0 8px 0 9px;font-size:13.5px;font-weight:650}
.proj-head .name{flex:1}
.proj-head .more{color:var(--text-2);display:grid}
.folder{width:19px;height:19px;fill:#f4d9d2;stroke:var(--text-1);stroke-width:2.2;stroke-linejoin:round}
.proj-rows{display:flex;flex-direction:column;gap:1px;padding-bottom:2px}
.dot{flex:none;width:7px;height:7px;border-radius:50%}
.dot.good{background:var(--good)}
.dot.bad{background:var(--bad)}
.dot.off{border:2px solid var(--line)}
.dot.live{animation:pulse 1.6s ease-in-out infinite}
@keyframes pulse{50%{opacity:.45}}
.line{position:relative}
.fold{position:absolute;top:50%;left:6px;z-index:1;display:grid;place-items:center;width:19px;height:19px;margin-top:-9.5px;color:var(--text-1);opacity:0}
.fold .caret{width:9px;height:9px;fill:currentColor;transform:rotate(90deg)}
.fold.shut .caret{transform:none}
.line.has-kids:hover .fold{opacity:1}
.line.has-kids:hover>.row>.dot{visibility:hidden}
.row{display:flex;align-items:center;gap:9px;width:100%;min-height:31px;padding:0 10px 0 12px;background:transparent;border:0;border-radius:10px;font-size:13.5px;text-align:left}
.row:hover{background:color-mix(in srgb,var(--text) 6%,transparent)}
.row.cur{background:var(--active)}
.row.worker{gap:8px}
.row .title{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-weight:500}
.row.cur .title,.row.unread .title,.row.waits .title{font-weight:650}
.when{flex:none;color:var(--text-2);font-size:12px;font-variant-numeric:tabular-nums}
.badge{display:grid;place-items:center;min-width:18px;height:18px;padding:0 5px;background:var(--bad-text);border-radius:999px;color:var(--surface);font-size:11.5px;font-weight:700}
.cnt{display:inline-flex;flex:none;align-items:center;gap:3px;color:var(--text-2);font-size:12px;font-variant-numeric:tabular-nums}
.cnt.bad{color:var(--bad-text);font-weight:650}
.kids{position:relative;display:flex;flex-direction:column;gap:1px;padding-left:20px}
.kids::before{position:absolute;top:1px;bottom:6px;left:14.5px;width:2px;background:var(--line-soft);border-radius:1px;content:""}
/* a fork's mark where a worker has its agent */
.fk{width:14px;height:14px;color:var(--text-2);stroke-width:2.4}
.row.cur .fk{color:var(--text-1)}
/* B: the lane from a thread down to its forks */
.lane{position:relative}
.lane.with::before{position:absolute;top:15px;bottom:15px;left:4px;width:2px;background:var(--band1);border-radius:1px;content:"";opacity:.8}
.lane .line.branch::before{position:absolute;top:0;left:4px;width:10px;height:15.5px;border:2px solid var(--band1);border-top:0;border-right:0;border-bottom-left-radius:8px;content:"";opacity:.8}
.lane .line.branch:last-of-type{}
.lane.with>.line:first-child .row>.dot{box-shadow:0 0 0 2px var(--surface)}
/* C: faces */
.faces{display:inline-flex;flex:none;align-items:center;padding:1px 3px 1px 1px;border-radius:999px}
.faces.open{background:var(--band2)}
.face{display:grid;place-items:center;width:20px;height:20px;margin-left:-6px;background:var(--surface);border:1.5px solid var(--line-soft);border-radius:50%;position:relative}
.face:first-child{margin-left:0}
.face.work{border-color:var(--good)}
.face.wait{border-color:var(--bad)}
.face.wait::after{position:absolute;top:-3px;right:-3px;width:7px;height:7px;background:var(--bad);border:1.5px solid var(--surface);border-radius:50%;content:""}
.face.plus{font-size:10px;font-weight:700;color:var(--text-2);width:auto;min-width:20px;padding:0 4px;border-radius:999px}
.kids.step{}
"""


def page(title, body):
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<!-- Mockup only. Generated by _gen/gen.py; agent marks from src/components/AgentLogo.tsx. -->
<style>{CSS}</style></head><body>
{body}
</body></html>
"""


def cards(folded):
    out = []
    for key, name, note, fn in CANDIDATES:
        out.append(f'<div class="cand"><h2>{name}</h2><p>{html.escape(note)}</p>{column(fn(folded), name)}</div>')
    return f'<div class="grid">{"".join(out)}</div>'


index = (f'<h1>A fork and its workers</h1><p class="sub">Ruddy App as it stood on 20 Dec, with one more fork. '
         f'You are in the fork 你给我看看二和三…; team-noclone and review-two are its workers.</p>'
         f'<div class="scene">Open</div>{cards(False)}'
         f'<div class="scene">Folded</div>{cards(True)}')
open(os.path.join(OUT, "index.html"), "w").write(page("A fork and its workers", index))
for key, name, note, fn in CANDIDATES:
    body = (f'<div class="grid" style="grid-template-columns:repeat(2,300px)">'
            f'<div class="cand"><h2>{name} · open</h2><p>{html.escape(note)}</p>{column(fn(False), name)}</div>'
            f'<div class="cand"><h2>{name} · folded</h2><p>&nbsp;</p>{column(fn(True), name)}</div></div>')
    open(os.path.join(OUT, f"{key}.html"), "w").write(page(name, body))
print("wrote", OUT)
