#!/usr/bin/env python3
"""Generates mockups/manager-picker/index.html: the model picker's agent tab and its Manager tab, side by side,
today and three candidates that give both one size and one look. Run from the repo root.
  A  One frame        both tabs 600 wide, height from the content; every row, chip and heading drawn one way.
  B  Two columns      the Manager tab built like an agent tab: a list in the middle, the picked one on the right.
  C  Compact          A's look at today's agent width (556); a worker's capabilities fold into a count.
"""
import json, os, re

ROOT = os.getcwd()
OUT = os.path.join(ROOT, "mockups/manager-picker")
LOGOS = json.load(open(os.path.join(ROOT, "mockups/sidebar/round3/_gen/logos.json")))
PIX = json.load(open(os.path.join(ROOT, "mockups/team-panel/_gen/pix.json")))
CSS = open(os.path.join(OUT, "_gen/mock.css")).read()
DUCK = re.search(r'<svg class="duck".*?</svg>', open(os.path.join(ROOT, "mockups/sidebar/d-spaces.html")).read(), re.S).group(0)


def duck(size=22):
    return DUCK.replace('class="duck"', 'class="dk"').replace('width="40" height="32"', f'width="{size}" height="{round(size*0.8)}"', 1)


def logo(agent, size=16):
    l = LOGOS[agent]
    return (f'<svg class="lg" viewBox="{l["vb"]}" width="{size}" height="{size}" aria-hidden="true">'
            f'<path d="{l["d"]}" fill="{l["fill"]}"/></svg>')


def pix(name, size=12):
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
            d += f"M{x} {y}h{e-x}v1h{x-e}z"
            x = e
    return f'<svg class="px" viewBox="0 0 8 8" width="{size}" height="{size}" aria-hidden="true"><path d="{d}" fill="currentColor"/></svg>'


P = {
    "down": '<path d="m7 10 5 5 5-5"/>',
    "up": '<path d="m7 14 5-5 5 5"/>',
    "right": '<path d="m10 7 5 5-5 5"/>',
    "back": '<path d="M19 12H5M11 6l-6 6 6 6"/>',
    "plus": '<path d="M12 5v14M5 12h14"/>',
    "check": '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
    "wand": '<path d="M4 20 15 9M18 3v4M16 5h4M20 11v3M18.5 12.5h3"/>',
    "search": '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4 4"/>',
    "ask": '<path d="M12 20a8 8 0 1 0-7-4.2L4 20l4.2-1A8 8 0 0 0 12 20z"/><path d="M10 10a2 2 0 1 1 2.6 1.9c-.4.2-.6.5-.6.9v.4M12 15.5v.1"/>',
    "bolt": '<path d="M13 3 6 13.5h5L10 21l7-10.5h-5z" fill="currentColor"/>',
    "gauge": '<path d="M4.5 17a8 8 0 1 1 15 0"/><path d="m12 14 3.5-4"/>',
    "star": '<path d="m12 3.5 2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.8l-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z" fill="currentColor"/>',
    "dots": '<path d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="3.2"/>',
}


def ic(name, cls="i"):
    return f'<svg class="{cls}" viewBox="0 0 24 24" aria-hidden="true">{P[name]}</svg>'


GROUP = {
    "writes code": "code", "writes tests": "code", "fixes bugs": "code",
    "makes pictures": "make", "makes sound": "make",
    "searches the web": "lookup", "reads long files": "lookup", "analyses data": "lookup",
    "writes articles": "words", "writes docs": "words", "translates": "words",
}

# The sample data the app's own demo shows (Duck Dash, "Pause key").
AGY_MODELS = [("Gemini", [("Gemini 4 Neon", True), ("Gemini 4 Carbon", False), ("Gemini 4 Hydrogen", False)]),
              ("Claude", [("Claude Opus 5.5", False), ("Claude Sonnet 5.5", False)]),
              ("Orchestrator", [("Orchestrator (Neon)", False)])]
LEAD_MODELS = [("claude", "Opus 5.5"), ("claude", "Sonnet 5.5"), ("claude", "Fable 5.1"),
               ("codex", "GPT-6.3-Astra"), ("codex", "GPT-6.2-Sol"), ("agy", "Gemini 4 Neon"), ("dsh", "DeepSeek V5")]
LEVELS = ["Default", "Low", "Medium", "High", "Extra high"]
WORKERS = [
    dict(id="claude", name="Claude Code", model="Opus 5.5", lv="High", tags=["writes code", "searches the web"], on=True),
    dict(id="codex", name="Codex", model="GPT-6.3-Astra", lv="Extra high", tags=["writes code", "makes pictures"], on=True),
    dict(id="agy", name="Antigravity", model="Gemini 4 Neon", lv="Medium",
         tags=["writes code", "writes articles", "writes docs", "analyses data", "reads long files", "makes pictures"], on=True),
    dict(id="dsh", name="DeepSeek Harness", model="Default", lv="", tags=["writes code", "writes tests"], on=True),
    dict(id="pi", name="Pi", model="", lv="", tags=[], on=False),
]


def sw(on):
    return f'<span class="sw{" on" if on else ""}" role="switch"></span>'


def chip(label, icon=None, caret="down", cls=""):
    return (f'<button class="chip {cls}">{ic(icon) if icon else ""}{label}'
            f'{ic(caret, "i car") if caret else ""}</button>')


def rail(sel):
    items = [("star", None), ("ruddy", None), ("claude", None), ("codex", None), ("agy", None), ("dsh", None), ("pi", None)]
    out = []
    for k, _ in items:
        inner = ic("star") if k == "star" else duck(20) if k == "ruddy" else logo(k, 18)
        out.append(f'<i class="r{" sel" if k == sel else ""}">{inner}</i>')
    return f'<nav class="rail">{"".join(out)}</nav>'


def tile(t, size=24):
    return f'<span class="tile" data-look="{GROUP.get(t, "code")}" title="{t}">{pix(t, 12)}</span>'


def foot(kind, compact=False):
    """One foot for every tab: the run's chips on the left, access on the right."""
    if kind == "agent":
        left = chip("Default", "gauge", "up") + chip("Fast", "bolt", None)
    else:
        left = chip("Only this message", None, None, "tog") + chip("Advanced", None, "up")
    return f'<div class="foot">{left}<span class="sp"></span>{chip("Ask first", "ask", "up")}</div>'


def sec(title, count="", extra=""):
    return f'<div class="sec"><span class="sec-t">{title}</span><span class="sec-n">{count}</span><span class="sp"></span>{extra}</div>'


# ---------------------------------------------------------------- the agent tab, shared by A, B and C


def agent_tab(width):
    rows = []
    n = 1
    for head, models in AGY_MODELS:
        rows.append(sec(head, str(len(models))))
        for name, on in models:
            rows.append(f'<div class="row{" pick" if on else ""}"><span class="nm">{name}</span><span class="sp"></span>'
                        f'{ic("check", "i ok") if on else ""}<kbd>⌘{n}</kbd></div>')
            n += 1
    lv = "".join(f'<div class="row{" pick" if l == "Default" else ""}"><span class="nm">{l}</span><span class="sp"></span>'
                 f'{ic("check", "i ok") if l == "Default" else ""}</div>' for l in LEVELS)
    mid = (f'<div class="col"><div class="search">{ic("search")}<span>Search 8 Antigravity models</span></div>'
           f'<div class="list">{"".join(rows)}</div></div>')
    right = f'<div class="col side">{sec("Reasoning", "", "<span class=sec-n>Gemini 4 Neon</span>")}<div class="list">{lv}</div></div>'
    return frame(width, "agy", mid + right, foot("agent"))


def lead_tab(width):
    rows = []
    for i, (a, m) in enumerate(LEAD_MODELS):
        on = m == "Gemini 4 Neon"
        rows.append(f'<div class="row{" pick" if on else ""}">{logo(a, 15)}<span class="nm">{m}</span><span class="sp"></span>'
                    f'{ic("check", "i ok") if on else ""}<kbd>⌘{i+1}</kbd></div>')
    lv = "".join(f'<div class="row{" pick" if l == "High" else ""}"><span class="nm">{l}</span><span class="sp"></span>'
                 f'{ic("check", "i ok") if l == "High" else ""}</div>' for l in LEVELS)
    top = (f'<div class="row back">{ic("back")}<span class="mface">{duck(20)}</span><span class="nm">Manager’s model</span></div>')
    mid = (f'<div class="col">{top}<div class="search">{ic("search")}<span>Search models</span></div>'
           f'<div class="list">{"".join(rows)}</div></div>')
    right = f'<div class="col side">{sec("Reasoning", "", "<span class=sec-n>Gemini 4 Neon</span>")}<div class="list">{lv}</div></div>'
    return frame(width, "ruddy", mid + right, foot("agent"))


def frame(width, sel, body, ft, cls=""):
    return f'<div class="mp {cls}" style="width:{width}px">' + f'<div class="body">{rail(sel)}{body}</div>{ft}</div>'


# ---------------------------------------------------------------- A · One frame


def model_words(w):
    if not w["on"]:
        return '<span class="mw off">Off</span>'
    lv = f' <span class="lv">{w["lv"]}</span>' if w["lv"] else ""
    return f'<button class="mw">{w["model"]}{lv}{ic("down", "i car")}</button>'


def manager_row():
    return (f'<div class="row mgr"><span class="face duckface">{duck(22)}</span><span class="nm">Ruddy</span>'
            f'<button class="mw">{logo("agy", 13)}Gemini 4 Neon <span class="lv">High</span>{ic("down", "i car")}</button>'
            f'<span class="sp"></span><label class="ans">{sw(True)}<span>Answers requests</span></label></div>')


def workers_head():
    extra = chip("Start from", None, "down", "sm") + f'<button class="chip sm sq" title="Assemble">{ic("wand")}</button>'
    return sec("Workers", "4/5", extra)


def a_manager(width, fold=False):
    rows = [sec("Manager"), manager_row(), workers_head()]
    for w in WORKERS:
        if fold:
            shelf = (f'<span class="fold" title="{", ".join(w["tags"])}">{tile(w["tags"][0])}'
                     f'<b>{len(w["tags"])}</b>{ic("down", "i car")}</span>') if w["on"] else ""
        else:
            shelf = ("".join(tile(t) for t in w["tags"]) + f'<span class="tile add">{ic("plus")}</span>') if w["on"] else ""
        rows.append(f'<div class="row wk{"" if w["on"] else " off"}">{sw(w["on"])}<span class="face">{logo(w["id"], 15)}</span>'
                    f'<span class="who"><span class="nm">{w["name"]}</span>{model_words(w)}</span><span class="sp"></span>'
                    f'<span class="shelf">{shelf}</span></div>')
    body = f'<div class="col wide"><div class="list">{"".join(rows)}</div></div>'
    return frame(width, "ruddy", body, foot("manager"))


# ---------------------------------------------------------------- B · Two columns


def b_manager(width, picked="codex"):
    rows = [sec("Manager"),
            f'<div class="row{" pick" if picked == "ruddy" else ""}"><span class="face duckface">{duck(20)}</span><span class="nm">Ruddy</span>'
            f'<span class="sp"></span><span class="sub">Gemini 4 Neon</span>{ic("right", "i car")}</div>',
            sec("Workers", "4/5", f'<button class="chip sm sq" title="Start from">{ic("dots")}</button>'
                f'<button class="chip sm sq" title="Assemble">{ic("wand")}</button>')]
    for w in WORKERS:
        rows.append(f'<div class="row wk{" pick" if picked == w["id"] else ""}{"" if w["on"] else " off"}">{sw(w["on"])}'
                    f'<span class="face">{logo(w["id"], 15)}</span><span class="nm">{w["name"]}</span><span class="sp"></span>'
                    f'{ic("right", "i car")}</div>')
    w = next((x for x in WORKERS if x["id"] == picked), WORKERS[0])
    caps = "".join(f'<div class="row cap">{tile(t)}<span class="nm">{t}</span></div>' for t in w["tags"])
    caps += f'<div class="row cap add">{ic("plus")}<span class="nm">Add</span></div>'
    side = (f'<div class="col side">{sec(w["name"])}'
            f'<div class="list"><div class="row">{logo(w["id"], 15)}<span class="nm">{w["model"]}</span><span class="sp"></span>{ic("down", "i car")}</div>'
            f'<div class="row">{ic("gauge")}<span class="nm">{w["lv"]}</span><span class="sp"></span>{ic("down", "i car")}</div>{sec("Can do", str(len(w["tags"])))}{caps}</div></div>')
    mid = f'<div class="col"><div class="list">{"".join(rows)}</div></div>'
    return frame(width, "ruddy", mid + side, foot("manager"))


# ---------------------------------------------------------------- page


TODAY = [("today-agent.png", "Agent tab", "556 × 375"), ("today-manager.png", "Manager tab", "620 × 540"),
         ("today-lead.png", "Manager’s model", "620 × 540")]


def card(label, size, inner, note=""):
    return (f'<figure class="cell"><figcaption><b>{label}</b><span class="size">{size}</span>{note}</figcaption>'
            f'<div class="stage">{inner}</div></figure>')


def row(key, title, sub, cells, rec=False):
    badge = '<span class="rec">Recommended</span>' if rec else ""
    return (f'<section class="cand" id="{key}"><header><span class="key">{key}</span><h2>{title}</h2>{badge}<p>{sub}</p></header>'
            f'<div class="cells">{"".join(cells)}</div></section>')


def page():
    today = [card(l, s, f'<img src="{f}" width="{"556" if "agent" in f else "620"}" alt="{l}, today">') for f, l, s in TODAY]
    a = [card("Agent tab", "600 × 372", agent_tab(600)), card("Manager tab", "600 × 372", a_manager(600)),
         card("Manager’s model", "600 × 372", lead_tab(600))]
    b = [card("Agent tab", "556 × 372", agent_tab(556)), card("Manager tab", "556 × 372", b_manager(556, "codex")),
         card("Manager tab · Ruddy picked", "556 × 372", b_ruddy(556))]
    c = [card("Agent tab", "556 × 372", agent_tab(556)), card("Manager tab", "556 × 372", a_manager(556, fold=True)),
         card("Manager’s model", "556 × 372", lead_tab(556))]
    dark = [card("Agent tab", "600 × 372", agent_tab(600)), card("Manager tab", "600 × 372", a_manager(600))]
    body = (row("Today", "Two sizes, two looks", "", today)
            + row("A", "One frame", "", a, rec=True)
            + row("B", "Two columns", "", b)
            + row("C", "Compact", "", c)
            + f'<div class="dark">{row("A", "One frame · dark", "", dark)}</div>')
    html = (f'<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>Model picker and Manager tab · mocks</title>'
            f'<meta name="claude:search" content="Interface mocks of a model picker panel in a cream, cute desktop app: the agent tab with models and reasoning levels next to a Manager tab with a manager and worker agents. Today versus three candidates that give both tabs one size and one look, with pill chips, switches and small capability tiles.">'
            f'<meta name="viewport" content="width=device-width,initial-scale=1">'
            f'<link rel="preconnect" href="https://fonts.googleapis.com">'
            f'<link href="https://fonts.googleapis.com/css2?family=Baloo+2:wght@600;700;800&display=swap" rel="stylesheet">'
            f'<style>{CSS}</style></head><body><h1>Model picker · agent tab and Manager tab</h1><p class="icons-link">Icons redrawn by Codex: <a href="icons/icons.html">icon sheet</a> · <a href="icons/a-s.html">A with S · Sticker</a> · <a href="icons/a-p.html">A with P · Pixel</a></p>{body}</body></html>')
    open(os.path.join(OUT, "index.html"), "w").write(html)


def b_ruddy(width):
    html = b_manager(width, "ruddy")
    start = html.index('<div class="col side">')
    end = html.index('<div class="foot">')
    lv = "".join(f'<div class="row{" pick" if l == "High" else ""}"><span class="nm">{l}</span><span class="sp"></span>'
                 f'{ic("check", "i ok") if l == "High" else ""}</div>' for l in LEVELS[1:])
    models = "".join(f'<div class="row{" pick" if m == "Gemini 4 Neon" else ""}">{logo(a, 15)}<span class="nm">{m}</span><span class="sp"></span>'
                     f'{ic("check", "i ok") if m == "Gemini 4 Neon" else ""}</div>' for a, m in LEAD_MODELS[3:6])
    side = (f'<div class="col side">{sec("Ruddy")}<div class="list">'
            f'<div class="row"><label class="ans">{sw(True)}<span>Answers requests</span></label></div>'
            f'{sec("Model")}{models}{sec("Reasoning")}{lv}</div></div></div>')
    return html[:start] + side + html[end:]


if __name__ == "__main__":
    page()
