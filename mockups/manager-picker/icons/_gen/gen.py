#!/usr/bin/env python3
"""Rebuild icons.html, a-p.html and a-s.html with Python 3, from the repo root.

Edit shapes.json to change the drawings. Each vector value is an ordered list
of React <path> props. P has the same keys and grid format as CapIcon's PIX.
All inputs outside icons/ are read-only. All three pages work offline.
"""
from pathlib import Path
import json
import re

ROOT = Path.cwd()
OUT = ROOT / "mockups/manager-picker/icons"
CSS = (OUT / "_gen/mock.css").read_text()
SHAPES = json.loads((OUT / "shapes.json").read_text())
ICON = (ROOT / "src/components/Icon.tsx").read_text()
CAP = (ROOT / "src/components/CapIcon.tsx").read_text()

# Reuse A's actual brand artwork, including its different duck sizes.
A = (OUT.parent / "index.html").read_text().split('id="A"', 1)[1].split("</section>", 1)[0]
RAIL = A.split("</nav>", 1)[0]
LOGOS = dict(zip(("claude", "codex", "agy", "dsh", "pi"),
                 re.findall(r'<svg class="lg".*?</svg>', RAIL, re.S)))


def duck(size=22):
    return re.search(fr'<svg class="dk" [^>]*width="{size}".*?</svg>', A, re.S)[0]


def logo(agent, size=16):
    return LOGOS[agent].replace('width="18" height="18"', f'width="{size}" height="{size}"')


# Extract the current single- and multi-element SHAPES entries used here.
def existing(name):
    entry = re.search(rf"^  {name}: (.*?)(?:,\n)(?=  \w+:|  //|\}})", ICON, re.S | re.M)[1]
    return "".join(re.findall(r'<(?:path|circle|rect) [^>]+/>', entry)).replace(
        "className=", "class=").replace("strokeWidth=", "stroke-width=")


TODAY_PIX = {name: json.loads(rows) for name, rows in re.findall(
    r'^  "?([\w ]+)"?: (\[[.#", ]+\]),', CAP, re.M)}
# Controls missing from Icon.tsx use the originals in the picker mock.
MOCK = dict(re.findall(r'^    "(\w+)": \'(.*?)\',', (OUT.parent / "_gen/gen.py").read_text(), re.M))
REFERENCE = {"reset": "refresh", "dots": "more"}
LABELS = {
    "search": "Search", "back": "Back", "check": "Selected", "down": "Caret down",
    "up": "Caret up", "right": "Chevron right", "plus": "Add", "close": "Close",
    "star": "Favourites", "gauge": "Reasoning", "bolt": "Fast", "ask": "Ask first",
    "lock": "Full access", "wand": "Assemble", "reset": "Reset / undo", "dots": "Start from",
}
GROUPS = {
    "Code": ["writes code", "fixes bugs", "writes tests", "reviews code", "refactors"],
    "Make": ["makes pictures", "makes diagrams", "makes video", "makes 3D models", "makes sound"],
    "Look up": ["searches the web", "reads long files", "analyses data"],
    "Computer": ["uses the computer", "uses apps", "uses a browser", "takes screenshots", "clicks and types"],
    "Words": ["writes articles", "writes docs", "plans the work", "translates"],
    "Manner": ["fast", "cheap", "careful"],
    "Custom": ["yours"],
    "Team notes": ["model", "off", "on", "edited"],
}
CATEGORY = {name: group for group, names in GROUPS.items() for name in names}
GROUP = {name: "yours" if g in ("Custom", "Team notes") else g.lower().replace(" ", "")
         for name, g in CATEGORY.items()}

assert LABELS.keys() == SHAPES["buttons"].keys()
assert CATEGORY.keys() == TODAY_PIX.keys() == SHAPES["P"].keys() == SHAPES["S"].keys()
for key, grid in SHAPES["P"].items():
    assert grid != TODAY_PIX[key] and len(grid) == 8 and all(re.fullmatch("[.#]{8}", r) for r in grid), key


def pix(name, size, today=False):
    rows = (TODAY_PIX if today else SHAPES["P"])[name]
    d = "".join(f"M{run.start()} {y}h{len(run[0])}v1h-{len(run[0])}z"
                for y, row in enumerate(rows) for run in re.finditer("#+", row))
    return (f'<svg class="px" viewBox="{SHAPES["pixelViewBox"]}" width="{size}" height="{size}" '
            f'aria-hidden="true"><path d="{d}" fill="currentColor"/></svg>')


def vector(paths):
    attrs = {"className": "class", "strokeWidth": "stroke-width"}
    return "".join("<path " + " ".join(f'{attrs.get(k, k)}="{v}"' for k, v in path.items()) + "/>"
                   for path in paths)


def ic(name, cls="i", *, today=False, size=14, cap=False):
    if today:
        if name in {"star", "gauge", "bolt", "wand"}:
            body = MOCK[name]
            cls += " original"
        else:
            body = existing(REFERENCE.get(name, name))
    else:
        body = vector(SHAPES["S" if cap else "buttons"][name])
    return (f'<svg class="{cls}" viewBox="{SHAPES["viewBox"]}" width="{size}" height="{size}" '
            f'aria-hidden="true">{body}</svg>')


def tile(t, style, scale=1):
    size = 12 * scale
    art = ic(t, "i sticker", cap=True, size=size) if style == "S" else pix(t, size, style == "Today")
    return f'<span class="tile" data-look="{GROUP[t]}" title="{t}">{art}</span>'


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
    return f'<span class="sw{" on" if on else ""}" aria-hidden="true"></span>'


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


def foot(kind):
    """One foot for every tab: the run's chips on the left, access on the right."""
    if kind == "agent":
        left = chip("Default", "gauge", "up") + chip("Fast", "bolt", None)
    else:
        left = chip("Only this message", None, None, "tog") + chip("Advanced", None, "up")
    return f'<div class="foot">{left}<span class="sp"></span>{chip("Ask first", "ask", "up")}</div>'


def sec(title, count="", extra=""):
    return f'<div class="sec"><span class="sec-t">{title}</span><span class="sec-n">{count}</span><span class="sp"></span>{extra}</div>'


# ---------------------------------------------------------------- shared picker columns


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


def a_manager(width, style):
    rows = [sec("Manager"), manager_row(), workers_head()]
    for w in WORKERS:
        shelf = ("".join(tile(t, style) for t in w["tags"]) + f'<span class="tile add">{ic("plus")}</span>') if w["on"] else ""
        rows.append(f'<div class="row wk{"" if w["on"] else " off"}">{sw(w["on"])}<span class="face">{logo(w["id"], 15)}</span>'
                    f'<span class="who"><span class="nm">{w["name"]}</span>{model_words(w)}</span>'
                    f'<span class="shelf">{shelf}</span></div>')
    body = f'<div class="col wide"><div class="list">{"".join(rows)}</div></div>'
    return frame(width, "ruddy", body, foot("manager"))


# ---------------------------------------------------------------- review pages


def theme_label(theme):
    name = "moon" if theme == "dark" else "sun"
    return f'<span class="theme">{ic(name, today=True)}{theme.title()}</span>'


DIRECTIONS = {"P": "P · Pixel", "S": "S · Sticker"}


def toolbar(style):
    prefix = "icons.html" if style else ""
    current = ' aria-current="page"' if style else ""
    layout = f"a-{(style or 'S').lower()}.html"
    if style:
        key = "Capability style"
        links = "".join(f'<a href="a-{k.lower()}.html"{current if k == style else ""}>{label}</a>'
                        for k, label in DIRECTIONS.items())
    else:
        key = "Icon size"
        options = [("both", "Both sizes"), ("small", "1×"), ("large", "4×")]
        links = "".join(f'<button type="button" data-value="{v}">{text}</button>' for v, text in options)
    return (f'<header class="top"><div class="bar"><h1>{duck(22)}Picker icons</h1>'
            f'<nav><a href="{prefix}#buttons">Buttons &amp; rows</a>'
            f'<a href="{prefix}#capabilities">Capabilities</a>'
            f'<a href="{layout}"{current}>A · One frame</a></nav>'
            f'<div class="toggle" role="group" aria-label="{key}">{links}</div></div></header>')


def sample(key, name, cap):
    def draw(scale):
        if cap:
            return tile(name, key, scale)
        glyph = ic(name, today=key == "Today", size=14*scale)
        return f'<span class="chip">{glyph}</span>' if scale == 1 else glyph
    return (f'<div class="pair" aria-label="{key}"><span class="small">{draw(1)}</span>'
            f'<span class="large">{draw(4)}</span></div>')


def section(cap):
    title = "Capabilities" if cap else "Buttons &amp; rows"
    sub = "12 px in 22 px tiles" if cap else "14 px in chips"
    anchor = "capabilities" if cap else "buttons"
    keys = ["Today", "P", "S"] if cap else ["Today", "New"]
    data = CATEGORY if cap else LABELS
    caption = {k: f'<a href="a-{k.lower()}.html" title="View in layout A">{label}</a>'
               for k, label in DIRECTIONS.items()}
    themes = ("light", "dark")
    columns = "".join(f'<b>{caption.get(k,k)}</b>' for k in keys)
    heads = "".join(f'<div class="band {t}">{theme_label(t)}<div class="series">{columns}</div></div>'
                    for t in themes)
    out = [f'<section id="{anchor}"><div class="strip legend"><div class="label">'
           f'<h2>{title} <small>{len(data)}</small></h2><span>{sub}</span></div>{heads}</div>']
    for name in data:
        label = name[0].upper() + name[1:] if cap else data[name]
        detail = f'<span data-look="{GROUP[name]}">{data[name]}</span>' if cap else f'<code>{name}</code>'
        pairs = "".join(sample(k, name, cap) for k in keys)
        cells = "".join(f'<div class="band {t}"><div class="series">{pairs}</div></div>' for t in themes)
        out.append(f'<div class="strip"><div class="label"><strong>{label}</strong>{detail}</div>{cells}</div>')
    out.append("</section>")
    return "\n".join(out)


def sheet_page():
    return (section(False) + '<p class="note"><b>Today</b> uses the app’s sticker set, including '
            'Refresh for reset and More for menu dots. The star, gauge, bolt and wand come from '
            'the original picker mock.</p>' + section(True) +
            '<p class="note"><b>Today</b> uses the current 8 × 8 grids. '
            'Compare the new sets in the Manager tab with <a href="a-p.html">P · Pixel</a> or '
            '<a href="a-s.html">S · Sticker</a>.</p>')


def frame_page(style):
    extras = (chip("Full access", "lock", "up") + chip("Reset", "reset", None)
              + chip("Start from", "dots", None) + chip("More", None, "right")
              + f'<span class="chip sq">{ic("close")}</span>')
    groups = "".join(f'<div><span>{g}</span><div class="shelf">{"".join(tile(n, style) for n in names)}</div></div>'
                     for g, names in GROUPS.items())
    scenes = [
        ("Manager tab", a_manager(600, style)),
        ("Agent tab", agent_tab(600)),
        ("Manager’s model", lead_tab(600)),
        ("Other controls", f'<div class="tray">{extras}</div>'),
        ("All 30 tiles", f'<div class="tray all">{groups}</div>'),
    ]
    out = []
    for label, panel in scenes:
        size = '<small>600 × 372</small>' if 'class="mp ' in panel else ""
        for t in ("light", "dark"):
            out.append(f'<figure class="{t}"><figcaption>{label}{size}{theme_label(t)}</figcaption>'
                       f'<div class="stage">{panel}</div></figure>')
    return "\n".join(out)


SHEET_SCRIPT = """
const nav = document.querySelectorAll('.bar nav a');
const controls = document.querySelectorAll('.toggle button');
function select(value) {
  document.body.dataset.view = value;
  controls.forEach(el => el.setAttribute('aria-pressed', el.dataset.value === value));
}
for (const el of controls) el.onclick = () => {
  const top = document.querySelector('.top').offsetHeight + document.querySelector('.legend').offsetHeight;
  const row = Array.from(document.querySelectorAll('.strip:not(.legend)'))
    .find(item => item.getBoundingClientRect().bottom > top);
  const y = row?.getBoundingClientRect().top;
  select(el.dataset.value);
  if (row) window.scrollBy(0, row.getBoundingClientRect().top - Math.max(y, top - row.offsetHeight / 3));
};
function highlight() {
  const active = Number(document.querySelector('#capabilities').getBoundingClientRect().top <=
    document.querySelector('.top').offsetHeight + 32);
  nav.forEach((link, i) => {
    if (i === active) link.setAttribute('aria-current', 'location');
    else link.removeAttribute('aria-current');
  });
}
select('both');
addEventListener('scroll', highlight, {passive:true});
highlight();
"""

FRAME_SCRIPT = """
const stages = document.querySelectorAll('.stage');
function fit() {
  for (const stage of stages) stage.firstElementChild.style.zoom = Math.min(1, stage.clientWidth / 600);
}
fit();
addEventListener('resize', fit);
"""


def render(style=None):
    title = f"A · One frame · {DIRECTIONS[style]}" if style else "Icon sheet"
    body = frame_page(style) if style else sheet_page()
    filename = f"a-{style.lower()}.html" if style else "icons.html"
    html = f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · Model picker</title><link rel="icon" href="data:,">
<style>{CSS}</style></head>
<body class="{'frames' if style else 'sheet'}">{toolbar(style)}
<main>{body}</main>
<script>{FRAME_SCRIPT if style else SHEET_SCRIPT}</script>
</body></html>
"""
    (OUT / filename).write_text(html)


if __name__ == "__main__":
    render()
    for direction in DIRECTIONS:
        render(direction)
