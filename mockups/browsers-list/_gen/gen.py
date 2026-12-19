#!/usr/bin/env python3
"""Generates mockups/browsers-list/index.html: the "Hidden browsers" list, today and three designer-style candidates.
Run from the repo root.
  A  Soft list     Raycast, Arc menus: a lifted card, a status dot on each face, Close only under the pointer.
  B  Memory meter  Activity Monitor, Vercel usage: what they hold as one bar, each browser its own colour.
  C  Page tiles    Arc, Safari's tab overview: a small picture of each page, two to a row.
"""
import json, os

ROOT = os.getcwd()
OUT = os.path.join(ROOT, "mockups/browsers-list")
LOGOS = json.load(open(os.path.join(ROOT, "mockups/sidebar/round3/_gen/logos.json")))
CSS = open(os.path.join(OUT, "_gen/mock.css")).read()


def logo(agent, size=14):
    l = LOGOS[agent]
    return (f'<svg viewBox="{l["vb"]}" width="{size}" height="{size}" aria-hidden="true">'
            f'<path d="{l["d"]}" fill="{l["fill"]}"/></svg>')


P = {
    "globe": '<circle cx="12" cy="12" r="9.4"/><path d="M2.8 12h18.4M12 2.7c-5.2 4-5.2 14.6 0 18.6 5.2-4 5.2-14.6 0-18.6Z"/>',
    "x": '<path d="M7 7l10 10M17 7 7 17"/>',
    "clock": '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
    "up": '<path d="m6 15 6-6 6 6"/>',
    "down": '<path d="m7 10 5 5 5-5"/>',
}


def ic(name, cls="i"):
    return f'<svg class="{cls}" viewBox="0 0 24 24" aria-hidden="true">{P[name]}</svg>'


def mem(mb):
    return f"{mb} MB" if mb < 1000 else f"{mb/1024:.1f} GB"


ROWS = [
    dict(agent="claude", name="Any idea how to deal with the error in the build?", at="localhost:1562/settings",
         host="localhost:1562", how="idle", since="2 min", mb=364, page="settings", hue="#e9b949"),
    dict(agent="claude", name="Can you make the you know the gallery calmer", at="127.0.0.1:1493/mockups/composer",
         host="127.0.0.1:1493", how="now", mb=242, page="mock", hue="#e98a6b"),
    dict(agent="claude", name="code-b03", at="localhost:5199/?m=b03&cp=1", host="localhost:5199", how="now", mb=1843,
         page="code", hue="#7aa3c9"),
]
ASK = dict(agent="codex", name="Book the demo room for Friday", at="calendar.google.com/r/week", host="calendar.google.com",
           how="ask", mb=410, page="cal", hue="#8fb48a")


def rows_for(state):
    if state == "ask":
        return [ROWS[0], ASK, ROWS[2]]
    return ROWS


def total(rows):
    return mem(sum(r["mb"] for r in rows))


def unused(rows):
    return [r for r in rows if r["how"] == "idle"]


def words(r):
    """Today's words for how one stands (lib/browsers.ts standing)."""
    return {"idle": f"not used for {r.get('since')}", "now": "in use", "ask": "waiting for you"}[r["how"]]


def line(cls, rows, extra=""):
    n = len(rows)
    return (f'<button class="{cls}">{ic("globe")}<span class="words">{n} browsers</span>{extra}'
            f'<span class="mem">{total(rows)}</span></button>')

# ---------------------------------------------------------------- Today (copied from src/browsers.css)


def today(state):
    rows = rows_for(state)
    out = []
    for i, r in enumerate(rows):
        face = f'<span class="face">{logo(r["agent"])}</span>'
        if state == "ask" and r["how"] == "ask":
            out.append(f'<li class="hb-row">{face}<span class="hb-names"><b>{r["name"]}</b><span class="hb-sub">It asks you about this page</span></span>'
                       f'<button class="hb-close quiet">Keep</button><button class="hb-close sure">Close anyway</button></li>')
            continue
        tone = {"now": " now", "ask": " ask"}.get(r["how"], "")
        out.append(f'<li class="hb-row">{face}<span class="hb-names"><b>{r["name"]}</b><span class="hb-sub"><span class="at">{r["at"]}</span>'
                   f'<span class="how{tone}">{words(r)}</span></span></span><span class="hb-mem">{mem(r["mb"])}</span>'
                   f'<button class="hb-close">Close</button></li>')
    un = unused(rows)
    foot = (f'<div class="hb-foot"><span>Unused ones close after 5 min</span>'
            + (f'<button class="hb-close">Close {len(un)} unused</button>' if un else "") + '</div>')
    pop = f'<div class="hb-pop"><div class="hb-head">Hidden browsers</div><ul class="hb-list">{"".join(out)}</ul>{foot}</div>'
    return pop + line("hb-line on", rows)

# ---------------------------------------------------------------- A · Soft list


def head(rows, cls):
    return (f'<div class="{cls}"><span class="ttl">Browsers</span><span class="n">{len(rows)}</span><span class="sp"></span>'
            f'<span class="sum">{total(rows)}</span></div>')


def dot(r):
    return f'<i class="dot {r["how"]}"></i>'


def a(state):
    rows = rows_for(state)
    out = []
    for i, r in enumerate(rows):
        face = f'<span class="face">{logo(r["agent"])}{dot(r)}</span>'
        sub = f'<span class="at">{r["at"]}</span>'
        if r["how"] == "idle":
            sub += f'<span class="how">{r.get("since")}</span>'
        if r["how"] == "ask":
            sub = '<span class="how ask">Waiting for you</span>'
        hover = state == "open" and i == 0
        asking = state == "ask" and r["how"] == "ask"
        if asking:
            right = '<button class="a-keep">Keep</button><button class="a-sure">Close</button>'
        else:
            right = f'<span class="a-mem">{mem(r["mb"])}</span><button class="a-x" title="Close">{ic("x")}</button>'
        cls = "a-row" + (" hover" if hover else "") + (" asking" if asking else "")
        out.append(f'<li class="{cls}">{face}<span class="a-names"><b>{r["name"]}</b><span class="a-sub">{sub}</span></span>{right}</li>')
    un = unused(rows)
    foot = (f'<div class="a-foot"><button class="a-chip" title="Unused ones close after 5 min">{ic("clock")}5 min</button><span class="sp"></span>'
            + (f'<button class="a-all">Close {len(un)} unused</button>' if un else "") + '</div>')
    pop = f'<div class="a-pop">{head(rows, "a-head")}<ul class="a-list">{"".join(out)}</ul>{foot}</div>'
    dots = '<span class="a-dots">' + "".join(dot(r) for r in rows) + '</span>'
    return pop + line("a-line on", rows, dots)

# ---------------------------------------------------------------- B · Memory meter


def b(state):
    rows = rows_for(state)
    whole = sum(r["mb"] for r in rows)
    segs = "".join(
        f'<i class="seg{" idle" if r["how"] == "idle" else ""}{" hot" if state == "open" and i == 0 else ""}{" ask" if r["how"] == "ask" else ""}" '
        f'style="flex:{r["mb"]};--hue:{r["hue"]}" title="{r["name"]} · {mem(r["mb"])}"></i>' for i, r in enumerate(rows))
    out = []
    for i, r in enumerate(rows):
        face = f'<span class="face" style="--hue:{r["hue"]}">{logo(r["agent"])}</span>'
        tone = {"now": " now", "ask": " ask"}.get(r["how"], "")
        how = {"idle": f"idle {r.get('since')}", "now": "in use", "ask": "waiting for you"}[r["how"]]
        hover = state == "open" and i == 0
        asking = state == "ask" and r["how"] == "ask"
        pct = round(100 * r["mb"] / whole)
        right = (f'<span class="b-mem">{mem(r["mb"])}<small>{pct}%</small></span>'
                 f'<button class="b-x" title="Close">{ic("x")}</button>')
        conf = ('<div class="b-conf"><button class="b-keep">Keep</button><button class="b-sure">Close anyway</button></div>' if asking else "")
        cls = "b-row" + (" hover" if hover else "") + (" asking" if asking else "")
        out.append(f'<li class="{cls}"><div class="b-main">{face}<span class="b-names"><b>{r["name"]}</b><span class="b-sub"><span class="at">{r["host"]}</span>'
                   f'<span class="how{tone}">{how}</span></span></span>{right}</div>{conf}</li>')
    un = unused(rows)
    free = mem(sum(r["mb"] for r in un))
    top = (f'<div class="b-top"><div class="b-big"><span class="num">{total(rows)}</span><span class="of">in {len(rows)} browsers</span><span class="sp"></span>'
           f'<button class="b-chip" title="Unused ones close after 5 min">{ic("clock")}5 min</button></div>'
           f'<div class="b-bar">{segs}</div></div>')
    foot = (f'<div class="b-foot"><button class="b-free"><i class="sw"></i>Free {free}</button></div>' if un else "")
    pop = f'<div class="b-pop">{top}<ul class="b-list">{"".join(out)}</ul>{foot}</div>'
    mini = '<span class="b-mini">' + "".join(f'<i style="flex:{r["mb"]};background:{r["hue"]}"></i>' for r in rows) + '</span>'
    return pop + line("b-line on", rows, mini)

# ---------------------------------------------------------------- C · Page tiles


def page(kind):
    if kind == "settings":
        return ('<div class="pg pg-set"><div class="sb"><i></i><i></i><i class="on"></i><i></i></div><div class="bd">'
                '<i class="h"></i><i></i><i class="s"></i><i class="err"></i><i></i><i class="s"></i></div></div>')
    if kind == "mock":
        return ('<div class="pg pg-mock"><i class="h"></i><div class="cards"><i></i><i class="y"></i><i></i></div>'
                '<div class="box"><i></i><b></b></div></div>')
    if kind == "code":
        return ('<div class="pg pg-code">' + "".join(f'<i style="width:{w}%;margin-left:{m}px;background:{c}"></i>' for w, m, c in [
            (40, 0, "#c792ea"), (62, 10, "#82aaff"), (48, 20, "#c3e88d"), (70, 20, "#89ddff"), (30, 10, "#f78c6c"),
            (54, 10, "#82aaff"), (36, 0, "#c792ea"), (58, 0, "#c3e88d")]) + '</div>')
    return ('<div class="pg pg-cal"><div class="hd"></div><div class="gr">' + "".join(
        f'<i{" class=ev" if n in (3, 9, 16) else ""}{" class=evg" if n == 12 else ""}></i>' for n in range(21)) + '</div></div>')


def c(state):
    rows = rows_for(state)
    out = []
    for i, r in enumerate(rows):
        pill = {"now": '<span class="c-st now"><i></i>In use</span>', "idle": f'<span class="c-st">{r.get("since")}</span>',
                "ask": '<span class="c-st ask"><i></i>Waiting</span>'}[r["how"]]
        hover = state == "open" and i == 0
        asking = state == "ask" and r["how"] == "ask"
        over = ('<div class="c-ov"><button class="c-keep">Keep</button><button class="c-sure">Close</button></div>' if asking else "")
        cls = "c-tile" + (" hover" if hover else "") + (" asking" if asking else "")
        out.append(f'<li class="{cls}"><div class="c-pic">{page(r["page"])}{pill}<button class="c-x" title="Close">{ic("x")}</button>{over}</div>'
                   f'<div class="c-cap"><b>{logo(r["agent"], 12)}<span>{r["name"]}</span></b>'
                   f'<span class="c-sub"><span class="at">{r["host"]}</span><span class="mb">{mem(r["mb"])}</span></span></div></li>')
    un = unused(rows)
    foot = (f'<div class="a-foot"><button class="a-chip" title="Unused ones close after 5 min">{ic("clock")}5 min</button><span class="sp"></span>'
            + (f'<button class="a-all">Close {len(un)} unused</button>' if un else "") + '</div>')
    pop = f'<div class="c-pop">{head(rows, "a-head")}<ul class="c-grid">{"".join(out)}</ul>{foot}</div>'
    dots = '<span class="a-dots">' + "".join(dot(r) for r in rows) + '</span>'
    return pop + line("a-line on", rows, dots)

# ---------------------------------------------------------------- page


STATES = [("open", "3 open · pointer on the first"), ("ask", "One waits for you · its Close pressed"), ("dark", "Dark")]
COLS = [
    ("today", "Today", today, "4 buttons", ""),
    ("a", "A · Soft list", a, "2 buttons", "Raycast, Arc menus"),
    ("b", "B · Memory meter", b, "1 button", "Activity Monitor, Vercel usage"),
    ("c", "C · Page tiles", c, "2 buttons", "Arc, Safari tab overview"),
]

sections = []
for key, title, fn, count, ref in COLS:
    cells = ""
    for st, tag in STATES:
        dark = st == "dark"
        body = fn("open" if dark else st)
        cells += f'<figure><div class="tag">{tag}</div><div class="pane{" dark" if dark else ""}"><div class="col">{body}</div></div></figure>'
    refs = f'<span class="ref">{ref}</span>' if ref else ""
    sections.append(f'<section><h2>{title}<span class="cnt">{count}</span>{refs}</h2><div class="cells">{cells}</div></section>')

html = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Hidden browsers · mocks</title><style>{CSS}</style></head><body>
<h1>Hidden browsers</h1>
{"".join(sections)}
</body></html>'''
open(os.path.join(OUT, "index.html"), "w").write(html)
print("wrote", os.path.join(OUT, "index.html"))
