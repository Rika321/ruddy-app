#!/usr/bin/env python3
"""Generates mockups/team-panel/index.html: the Team panel (picker's Ruddy tab), today and three designer-style candidates.
Run from the repo root.
  A  Soft cards    Linear, Raycast: each worker a lifted card; model as quiet text, switch at the end, × only under the pointer.
  B  Icon shelf    Figma avatars, a game's inventory: one line per worker, capabilities as pixel tiles, words in tooltips.
  C  Party cards   a party-select screen: the workers side by side as three cards, capabilities as a list.
"""
import json, os, re

ROOT = os.getcwd()
OUT = os.path.join(ROOT, "mockups/team-panel")
LOGOS = json.load(open(os.path.join(ROOT, "mockups/sidebar/round3/_gen/logos.json")))
PIX = json.load(open(os.path.join(OUT, "_gen/pix.json")))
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
    "x": '<path d="M7 7l10 10M17 7 7 17"/>',
    "plus": '<path d="M12 5v14M5 12h14"/>',
    "wand": '<path d="M4 20 15 9M18 3v4M16 5h4M20 11v3M18.5 12.5h3"/>',
    "game": '<path d="M7 8h10a4 4 0 0 1 4 4v1.5a2.5 2.5 0 0 1-4.6 1.4L15 13H9l-1.4 1.9A2.5 2.5 0 0 1 3 13.5V12a4 4 0 0 1 4-4zM8 10.5v3M6.5 12h3M15.5 11.2v.1M17.5 12.8v.1"/>',
    "reset": '<path d="M4 12a8 8 0 1 0 2.4-5.7M4 4v4h4"/>',
    "lock": '<rect x="5" y="11" width="14" height="10" rx="2.5"/><path d="M8 11V8a4 4 0 0 1 7.6-1.7"/>',
    "star": '<path d="m12 3.5 2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.8l-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z" fill="currentColor"/>',
}


def ic(name, cls="i"):
    return f'<svg class="{cls}" viewBox="0 0 24 24" aria-hidden="true">{P[name]}</svg>'


GROUP = {
    "writes code": "code",
    "makes pictures": "make", "makes sound": "make", "makes 3D models": "make",
    "uses the computer": "computer", "uses apps": "computer", "uses a browser": "computer",
    "clicks and types": "computer", "takes screenshots": "computer",
    "writes articles": "words", "writes docs": "words", "plans the work": "words", "translates": "words",
    "searches the web": "lookup", "reads long files": "lookup", "analyses data": "lookup",
}

MANAGER = dict(agent="agy", model="Gemini Neon", level="High")
WORKERS = [
    dict(id="claude", name="Claude Code", model="Opus 5.5", level="High",
         tags=[("writes code", 0), ("plans the work", 0), ("makes sound", 1)], sugg=None),
    dict(id="codex", name="Codex", model="GPT-6.3-Astra", level="Extra high",
         tags=[("makes pictures", 0), ("makes sound", 1), ("makes 3D models", 1), ("uses the computer", 1), ("uses apps", 0),
               ("uses a browser", 0), ("clicks and types", 0), ("takes screenshots", 0)], sugg="writes code"),
    dict(id="agy", name="Antigravity", model="Gemini Neon", level="Medium",
         tags=[("uses a browser", 1), ("writes articles", 0), ("writes docs", 0), ("translates", 1), ("searches the web", 0),
               ("reads long files", 0), ("analyses data", 1)], sugg="writes code"),
]


def sw(on, cls="sw"):
    return f'<button class="{cls}{" on" if on else ""}" role="switch"></button>'


def rail(look):
    items = [f'<i class="r">{ic("star")}</i>', f'<i class="r sel">{duck(22)}</i>'] + [f'<i class="r">{logo(a, 20)}</i>' for a in ("claude", "codex", "agy")]
    return f'<div class="rail {look}">{"".join(items)}</div>'


def foot(look):
    if look == "today":
        return (f'<div class="foot today">{sw(False, "t-sw")}<span>Only this turn</span>{sw(False, "t-sw")}<span>Advanced</span>'
                f'<span class="sp"></span><button class="t-full">{ic("lock")}Full access{ic("up")}</button></div>')
    return (f'<div class="foot soft">{sw(False)}<span>Only this turn</span>{sw(False)}<span>Advanced</span>'
            f'<span class="sp"></span><button class="s-full">{ic("lock")}Full access{ic("up")}</button></div>')


def off(st, w):
    return st == "edit" and w["id"] == "codex"


# ---------------------------------------------------------------- Today (src/team.css)


def today(st):
    rows = []
    for w in WORKERS:
        on = not off(st, w)
        line = (f'<div class="t-line">{sw(on, "t-sw")}{logo(w["id"])}<span class="t-name">{w["name"]}</span>'
                + (f'<button class="t-model">{w["model"]} · {w["level"]}{ic("down")}</button>' if on else "") + '</div>')
        tags = ""
        if on:
            tags = "".join(f'<span class="t-tag{" new" if n else ""}" data-look="{GROUP[t]}">{pix(t)}{t}<i class="t-x">{ic("x")}</i></span>' for t, n in w["tags"])
            if w["sugg"]:
                tags += f'<span class="t-sugg" data-look="{GROUP[w["sugg"]]}">{ic("plus")}{pix(w["sugg"])}{w["sugg"]}</span>'
            tags += f'<button class="t-more">{ic("plus")}</button>'
            tags = f'<div class="t-tags">{tags}</div>'
        rows.append(f'<div class="lm-row{"" if on else " off"}">{line}{tags}</div>')
    n = sum(1 for w in WORKERS if not off(st, w))
    man = (f'<div class="t-man"><div class="t-line"><span class="t-lab">Manager</span>{duck(22)}<b class="t-mname">Ruddy</b>'
           f'<button class="t-model big">{logo("agy")}Gemini Neon <span class="lv">High</span>{ic("down")}</button></div>'
           f'<div class="t-line">{sw(True, "t-sw")}<span>Answers requests</span></div></div>')
    head = (f'<div class="t-head"><span class="t-lab">Workers</span><span class="t-count">{n} of 3</span>'
            f'<button class="t-pill">{ic("game")}Game maker{ic("down")}</button><button class="t-pill ic">{ic("wand")}</button>'
            f'<span class="sp"></span><button class="t-reset">Reset</button><button class="t-pill">Save{ic("down")}</button></div>')
    return rail("today") + f'<div class="panel today">{man}{head}<div class="lm-rows">{"".join(rows)}</div></div>' + foot("today")


# ---------------------------------------------------------------- shared head for A, B, C


def head(st, cls):
    n = sum(1 for w in WORKERS if not off(st, w))
    changed = st == "edit"
    reset = f'<button class="h-icon" title="Reset">{ic("reset")}</button>' if changed else ""
    return (f'<div class="{cls}"><span class="h-title">Workers</span><span class="h-count">{n}/3</span>'
            f'<span class="h-kind"><button class="h-kindname">{ic("game")}Game maker{ic("down")}</button>'
            f'<button class="h-wand" title="Assemble">{ic("wand")}</button></span>'
            f'<span class="sp"></span>{reset}<button class="h-save{" dirty" if changed else ""}">Save{ic("down")}</button></div>')


def manager(cls):
    return (f'<div class="{cls}"><span class="m-face">{duck(26)}</span><span class="m-names"><small>Manager</small><b>Ruddy</b></span>'
            f'<span class="sp"></span><button class="m-model">{logo("agy", 14)}<span>Gemini Neon</span><span class="lv">High</span>{ic("down")}</button>'
            f'<label class="m-ans" title="Ruddy answers the workers’ requests">{sw(True)}<span>Answers requests</span></label></div>')


# ---------------------------------------------------------------- A · Soft cards


def a(st):
    cards = []
    for w in WORKERS:
        on = not off(st, w)
        top = (f'<div class="a-top"><span class="a-face">{logo(w["id"], 16)}</span><span class="a-name">{w["name"]}</span>'
               + (f'<button class="a-model">{w["model"]} · {w["level"]}{ic("down")}</button>' if on else "")
               + f'<span class="sp"></span>{sw(on)}</div>')
        tags = ""
        if on:
            for t, n in w["tags"]:
                hov = st == "edit" and w["id"] == "claude" and t == "makes sound"
                tags += (f'<span class="a-tag{" new" if n else ""}{" hover" if hov else ""}" data-look="{GROUP[t]}">{pix(t)}{t}'
                         f'<i class="a-x">{ic("x")}</i></span>')
            if w["sugg"]:
                tags += f'<button class="a-sugg" data-look="{GROUP[w["sugg"]]}" title="Add back">{ic("plus")}{w["sugg"]}</button>'
            tags += f'<button class="a-more" title="More">{ic("plus")}</button>'
            tags = f'<div class="a-tags">{tags}</div>'
        cards.append(f'<div class="a-card{"" if on else " off"}">{top}{tags}</div>')
    return rail("soft") + f'<div class="panel soft">{manager("a-man")}{head(st, "a-head")}<div class="a-cards">{"".join(cards)}</div></div>' + foot("soft")


# ---------------------------------------------------------------- B · Icon shelf


def b(st):
    rows = []
    for w in WORKERS:
        on = not off(st, w)
        tiles = ""
        if on:
            for t, n in w["tags"]:
                hov = st == "edit" and w["id"] == "claude" and t == "makes sound"
                tip = f'<span class="b-tip">{t}<i class="b-tx">{ic("x")}</i></span>' if hov else ""
                tiles += f'<span class="b-tile{" new" if n else ""}{" hover" if hov else ""}" data-look="{GROUP[t]}" title="{t}">{pix(t, 14)}{tip}</span>'
            if w["sugg"]:
                tiles += f'<span class="b-tile sugg" data-look="{GROUP[w["sugg"]]}" title="Add back: {w["sugg"]}">{pix(w["sugg"], 14)}</span>'
            tiles += f'<button class="b-tile more" title="More">{ic("plus")}</button>'
        model = (f'<button class="b-model">{w["model"]} · {w["level"]}{ic("down")}</button>' if on else '<span class="b-model offw">Off</span>')
        rows.append(f'<div class="b-row{"" if on else " off"}">{sw(on)}<span class="b-face">{logo(w["id"], 18)}</span>'
                    f'<span class="b-names"><b>{w["name"]}</b>{model}</span><span class="b-shelf">{tiles}</span></div>')
    return rail("soft") + f'<div class="panel soft">{manager("b-man")}{head(st, "a-head")}<div class="b-rows">{"".join(rows)}</div></div>' + foot("soft")


# ---------------------------------------------------------------- B variants: B1 grouped, B2 under the name, B3 stickers, B4 slots


def hovered(st, w, t):
    return st == "edit" and w["id"] == "claude" and t == "makes sound"


def tip(t):
    return f'<span class="b-tip">{t}<i class="b-tx">{ic("x")}</i></span>'


def tile(st, w, t, n, cls="b-tile", size=14):
    hov = hovered(st, w, t)
    return (f'<span class="{cls}{" new" if n else ""}{" hover" if hov else ""}" data-look="{GROUP[t]}" title="{t}">{pix(t, size)}'
            f'{tip(t) if hov else ""}</span>')


def extras(w, cls="b-tile", size=14):
    out = ""
    if w["sugg"]:
        out += f'<span class="{cls} sugg" data-look="{GROUP[w["sugg"]]}" title="Add back: {w["sugg"]}">{pix(w["sugg"], size)}</span>'
    return out + f'<button class="{cls} more" title="More">{ic("plus")}</button>'


def names(w, on):
    model = (f'<button class="b-model">{w["model"]} · {w["level"]}{ic("down")}</button>' if on else '<span class="b-model offw">Off</span>')
    return f'<span class="b-names"><b>{w["name"]}</b>{model}</span>'


def b_shell(st, rows, cls=""):
    return rail("soft") + f'<div class="panel soft">{manager("b-man")}{head(st, "a-head")}<div class="b-rows {cls}">{"".join(rows)}</div></div>' + foot("soft")


def b1(st):
    rows = []
    for w in WORKERS:
        on = not off(st, w)
        shelf = ""
        if on:
            groups = []
            for t, n in w["tags"]:
                g = GROUP[t]
                if not groups or groups[-1][0] != g:
                    groups.append((g, []))
                groups[-1][1].append((t, n))
            for g, ts in groups:
                shelf += f'<span class="g-cap" data-look="{g}">' + "".join(tile(st, w, t, n, "g-ic") for t, n in ts) + '</span>'
            shelf += f'<span class="x-pair">{extras(w)}</span>'
        rows.append(f'<div class="b-row{"" if on else " off"}">{sw(on)}<span class="b-face">{logo(w["id"], 18)}</span>{names(w, on)}<span class="b-shelf">{shelf}</span></div>')
    return b_shell(st, rows, "g")


def b2(st):
    rows = []
    for w in WORKERS:
        on = not off(st, w)
        shelf = "".join(tile(st, w, t, n) for t, n in w["tags"]) + extras(w) if on else ""
        model = (f'<button class="b-model">{w["model"]} · {w["level"]}{ic("down")}</button>' if on else '<span class="b-model offw">Off</span>')
        rows.append(f'<div class="u-row{"" if on else " off"}"><div class="u-top">{sw(on)}<span class="b-face">{logo(w["id"], 18)}</span>'
                    f'<b class="u-name">{w["name"]}</b>{model}</div>' + (f'<div class="u-shelf">{shelf}</div>' if on else "") + '</div>')
    return b_shell(st, rows)


def b3(st):
    rows = []
    for w in WORKERS:
        on = not off(st, w)
        shelf = "".join(tile(st, w, t, n, "k-tile", 16) for t, n in w["tags"]) + extras(w, "k-tile", 16) if on else ""
        rows.append(f'<div class="b-row{"" if on else " off"}">{sw(on)}<span class="b-face">{logo(w["id"], 18)}</span>{names(w, on)}<span class="b-shelf k">{shelf}</span></div>')
    return b_shell(st, rows)


def b4(st):
    rows = []
    for w in WORKERS:
        on = not off(st, w)
        shelf = ""
        if on:
            used = len(w["tags"]) + (1 if w["sugg"] else 0)
            total = ((used + 1 + 5) // 6) * 6
            shelf = "".join(f'<span class="slot">{tile(st, w, t, n)}</span>' for t, n in w["tags"])
            if w["sugg"]:
                shelf += f'<span class="slot"><span class="b-tile sugg" data-look="{GROUP[w["sugg"]]}" title="Add back: {w["sugg"]}">{pix(w["sugg"], 14)}</span></span>'
            shelf += f'<button class="slot add" title="More">{ic("plus")}</button>'
            shelf += '<span class="slot"></span>' * (total - used - 1)
        rows.append(f'<div class="b-row top{"" if on else " off"}">{sw(on)}<span class="b-face">{logo(w["id"], 18)}</span>{names(w, on)}<span class="b-slots">{shelf}</span></div>')
    return b_shell(st, rows)


# ---------------------------------------------------------------- C · Party cards


def c(st):
    cards = []
    for w in WORKERS:
        on = not off(st, w)
        lines = ""
        if on:
            for t, n in w["tags"]:
                hov = st == "edit" and w["id"] == "claude" and t == "makes sound"
                lines += (f'<li class="c-cap{" hover" if hov else ""}" data-look="{GROUP[t]}"><span class="c-ic">{pix(t, 10)}</span>'
                          f'<span class="c-w">{t}</span>{"<i class=c-new></i>" if n else ""}<i class="c-x">{ic("x")}</i></li>')
            if w["sugg"]:
                lines += f'<li class="c-cap sugg" data-look="{GROUP[w["sugg"]]}"><span class="c-ic">{ic("plus")}</span><span class="c-w">{w["sugg"]}</span></li>'
            lines += f'<li class="c-cap more"><span class="c-ic">{ic("plus")}</span><span class="c-w">More</span></li>'
        body = (f'<ul class="c-caps">{lines}</ul>' if on else '<div class="c-off">Off</div>')
        model = f'<button class="c-model">{w["model"]}<span class="lv">{w["level"]}</span>{ic("down")}</button>' if on else ""
        cards.append(f'<div class="c-card{"" if on else " off"}" data-agent="{w["id"]}"><div class="c-band">{sw(on)}<span class="c-face">{logo(w["id"], 24)}</span></div>'
                     f'<div class="c-name">{w["name"]}</div>{model}{body}</div>')
    return rail("soft") + f'<div class="panel soft">{manager("c-man")}{head(st, "a-head")}<div class="c-cards">{"".join(cards)}</div></div>' + foot("soft")


# ---------------------------------------------------------------- page


STATES = [("dark", "Dark · as in your screenshot"), ("light", "Light"), ("edit", "Light · Codex off, pointer on “makes sound”, unsaved")]


def count(look):
    return {"today": "36 controls", "a": "21 controls · × under the pointer", "b": "22 controls · words in tooltips", "c": "21 controls · × under the pointer", "b1": "group capsules", "b2": "shelf under the name", "b3": "sticker tiles", "b4": "inventory slots", "br1": "B, recoloured", "br2": "B, recoloured", "br3": "B, recoloured"}[look]


COLS = [
    ("today", "Today", today, ""),
    ("a", "A · Soft cards", a, "Linear, Raycast"),
    ("b", "B · Icon shelf", b, "Figma avatars, a game’s inventory"),
    ("br1", "B · Butter buttons", b, "white fills → today’s butter yellow, no rims"),
    ("br2", "B · Tinted buttons", b, "each button in its owner’s colour: Gemini blue, wand yellow, duck red"),
    ("br3", "B · Clear buttons", b, "no fill: a soft rim, filled only under the pointer"),
    ("b1", "B1 · Grouped shelf", b1, "one tinted capsule per kind of work"),
    ("b2", "B2 · Shelf under the name", b2, "name and model on one line, tiles below, left-aligned"),
    ("b3", "B3 · Sticker shelf", b3, "solid colour, ink rim, a little drop: cuter, louder"),
    ("b4", "B4 · Inventory slots", b4, "rows of six slots, empty ones show what’s free"),
    ("c", "C · Party cards", c, "a party-select screen"),
]

sections = []
for key, title, fn, ref in COLS:
    cells = ""
    for st, tag in STATES:
        dark = st == "dark"
        body = fn("open" if st != "edit" else "edit")
        cells += f'<figure><div class="tag">{tag}</div><div class="pick{" dark" if dark else ""}{" " + key if key.startswith("br") else ""}">{body}</div></figure>'
    refs = f'<span class="ref">{ref}</span>' if ref else ""
    sections.append(f'<section id="{key}"><h2>{title}<span class="cnt">{count(key)}</span>{refs}</h2><div class="cells">{cells}</div></section>')

html = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Team panel · mocks</title><style>{CSS}</style></head><body>
<h1>Team panel</h1>
{"".join(sections)}
</body></html>'''
open(os.path.join(OUT, "index.html"), "w").write(html)
print("wrote", os.path.join(OUT, "index.html"))


# ================================================================ buttons.html: one button system for B, three choices


def sheet(dark):
    """Every kind of button B uses, labelled, in one system."""
    cells = [
        ("Words", f'<button class="h-kindname">{ic("game")}Game maker{ic("down")}</button>'),
        ("Model", f'<button class="m-model">{logo("agy", 14)}<span>Gemini Neon</span><span class="lv">High</span>{ic("down")}</button>'),
        ("Icon", f'<button class="h-wand">{ic("wand")}</button><button class="h-icon">{ic("reset")}</button>'),
        ("Main", f'<button class="h-save">Save{ic("down")}</button><button class="h-save dirty">Save{ic("down")}</button>'),
        ("Risky", f'<button class="s-full">{ic("lock")}Full access{ic("up")}</button>'),
        ("Switch", f'{sw(True)}{sw(False)}'),
        ("Tab", f'<span class="rail soft mini"><i class="r sel">{duck(20)}</i><i class="r">{logo("claude", 18)}</i></span>'),
        ("Tiles", f'<span class="b-tile" data-look="make">{pix("makes sound", 14)}</span>'
                  f'<span class="b-tile new" data-look="computer">{pix("uses apps", 14)}</span>'
                  f'<span class="b-tile sugg" data-look="code">{pix("writes code", 14)}</span>'
                  f'<button class="b-tile more">{ic("plus")}</button>'),
    ]
    body = "".join(f'<div class="sh-cell"><span class="sh-lab">{lab}</span><span class="sh-items">{items}</span></div>' for lab, items in cells)
    return f'<div class="sheet">{body}</div>'


SYSTEMS = [
    ("sys-pill", "P · Rimmed pills", "Ruddy’s pills and round buttons today: 2px rim, cream fill, fully round; the main button yellow like Send"),
    ("sys-square", "S · Soft squares", "the new reply box: rounded squares, quiet fill and no rim; the main button yellow with the ink rim like Send"),
    ("sys-sticker", "K · Ink stickers", "Send and the sticker icons taken all the way: ink rim, solid fill, a little drop under each"),
]

bsections = []
for key, title, ref in SYSTEMS:
    cells = ""
    for dark in (False, True):
        cells += f'<figure><div class="tag">Buttons · {"dark" if dark else "light"}</div><div class="pick sheetwrap {key}{" dark" if dark else ""}">{sheet(dark)}</div></figure>'
    for st, tag in STATES:
        dark = st == "dark"
        body = b("open" if st != "edit" else "edit")
        cells += f'<figure><div class="tag">{tag}</div><div class="pick {key}{" dark" if dark else ""}">{body}</div></figure>'
    bsections.append(f'<section id="{key}"><h2>{title}<span class="ref">{ref}</span></h2><div class="cells">{cells}</div></section>')

bhtml = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Team panel · B buttons</title><style>{CSS}</style></head><body>
<h1>B · one button style</h1>
{"".join(bsections)}
</body></html>'''
open(os.path.join(OUT, "buttons.html"), "w").write(bhtml)
print("wrote", os.path.join(OUT, "buttons.html"))


# ================================================================ today-style.html: B in the app's own buttons


def mochi(cls, text):
    return f'<span class="mochi {cls}"><b>{text}</b></span>'


def sheet_today():
    menu = (f'<div class="lm-menu"><button class="lm-row">{mochi("system", "◍")}<span>System language</span></button>'
            f'<button class="lm-row on"><span class="lm">{mochi("zh", "中")}{mochi("en", "A")}</span><span>中文 + English</span><svg class="i ck" viewBox="0 0 24 24"><path d="m5 12 4.5 4.5L19 7"/></svg></button>'
            f'<button class="lm-row">{mochi("en", "A")}<span>English (US)</span></button></div>')
    return sheet(False).replace('<div class="sheet">', f'<div class="sheet"><div class="sh-cell wide"><span class="sh-lab">From the app: the language menu</span><span class="sh-items">{menu}</span></div>', 1)


TODAY = [
    ("sys-t1", "T1 · Today’s buttons", "picker chips (2px soft rim, round), picked = butter + 2px rim, quiet icons that turn butter, today’s switch and Full access; tiles stay tinted squares"),
    ("sys-t1 sys-t2", "T2 · Today’s buttons + mochi tiles", "as T1, and each capability is a mochi like the language marks: soft blob, blush, its pixel icon"),
    ("sys-t1 sys-t2 sys-t3", "T3 · Workers as picked rows", "as T2, and a worker that’s on looks like the picked row of a menu: butter fill, 2px rim"),
]

tsections = []
for key, title, ref in TODAY:
    cells = ""
    for dark in (False, True):
        cells += f'<figure><div class="tag">Buttons · {"dark" if dark else "light"}</div><div class="pick sheetwrap {key}{" dark" if dark else ""}">{sheet_today()}</div></figure>'
    for st, tag in STATES:
        dark = st == "dark"
        body = b("open" if st != "edit" else "edit")
        cells += f'<figure><div class="tag">{tag}</div><div class="pick {key}{" dark" if dark else ""}">{body}</div></figure>'
    tsections.append(f'<section id="{key.split()[-1]}"><h2>{title}</h2><p class="ref2">{ref}</p><div class="cells">{cells}</div></section>')

thtml = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Team panel · B in today’s buttons</title><style>{CSS}</style></head><body>
<h1>B · in today’s buttons</h1>
{"".join(tsections)}
</body></html>'''
open(os.path.join(OUT, "today-style.html"), "w").write(thtml)
print("wrote", os.path.join(OUT, "today-style.html"))
