#!/usr/bin/env python3
"""Generates mockups/sidebar/round3/*.html: project folders that read as folders. Run from the repo root.

Today, then three candidates after what other apps do with a project in a sidebar:
  A  Folder   Codex app, VS Code, Finder, T3 Code: a folder icon in the project's colour, threads indented under it.
  B  Heading  Linear, Slack, Notion, Claude Code: no icon, the name as a heading, a rule between projects.
  C  Card     Arc spaces, Things areas: a letter tile, the project's threads inside a soft card.
"""
import os, sys
sys.path.insert(0, os.path.dirname(__file__))
from base import *  # noqa: F401,F403  (BASE_CSS, S1_CSS, S3_CSS, WIN_CSS, DATA, PROJECTS, CARD, family, ic, logo, CARET, DUCK, page, OUT)

FOLDER = ('<svg class="fd" viewBox="0 0 24 24" aria-hidden="true">'
          '<path d="M3 7.6A2.6 2.6 0 0 1 5.6 5h3.7c.7 0 1.3.3 1.7.8l1.4 1.7h5.9A2.7 2.7 0 0 1 21 10.2v6.7a2.6 2.6 0 0 1-2.6 2.6H5.6A2.6 2.6 0 0 1 3 16.9z"/>'
          '<path class="lip" d="M3 10h18"/></svg>')
FOLDER_OPEN = ('<svg class="fd open" viewBox="0 0 24 24" aria-hidden="true">'
               '<path class="back" d="M3 16.8V7.6A2.6 2.6 0 0 1 5.6 5h3.7c.7 0 1.3.3 1.7.8l1.4 1.7h5.2A2.6 2.6 0 0 1 20.2 10v.4"/>'
               '<path d="M3.3 18.2 6 11.9a2 2 0 0 1 1.8-1.2h13a1.2 1.2 0 0 1 1.1 1.7l-2.5 5.6a2.4 2.4 0 0 1-2.2 1.5H4.4a1.2 1.2 0 0 1-1.1-1.3z"/></svg>')

FOLDED = {"infra-scripts"}  # one project shown folded in every option

# A · Folder. The icon is the project's colour; under the pointer it turns into the arrow (Codex).
A_CSS = """
.side-sec{margin-top:6px}
.side-head+.side-sec{margin-top:2px}
.side-sec-head{gap:8px;min-height:34px;padding:0 8px 0 7px;color:var(--text);font-size:13.5px;font-weight:650}
.side-sec-head .lead{position:relative;display:grid;place-items:center;width:20px;height:20px;flex:none}
.fd{width:20px;height:20px;fill:var(--pc);stroke:var(--line);stroke-width:1.6;stroke-linejoin:round;stroke-linecap:round}
.fd .lip{fill:none;stroke:color-mix(in srgb,var(--line) 55%,transparent)}
.fd.open .back{fill:color-mix(in srgb,var(--pc) 70%,var(--line))}
.side-sec-head .lead .caret{position:absolute;width:9px;height:9px;opacity:0;color:var(--text-1)}
.side-sec-line:hover .lead .fd{opacity:0}
.side-sec-line:hover .lead .caret{opacity:1}
.side-sec-head[aria-expanded="false"] .lead .caret{transform:none}
.side-sec-head .count{color:var(--text-2);font-size:12px}
.side-sec-rows{position:relative;padding:1px 0 4px 14px}
.side-sec-rows::before{content:"";position:absolute;top:0;bottom:8px;left:16px;width:1.5px;border-radius:1px;background:var(--line-soft)}
.side-thread{padding-left:12px}
"""

# B · Heading. No icon: the name carries it, in the display face, with a rule between projects.
B_CSS = """
.side-sec{margin-top:10px;padding-top:10px;border-top:1.5px solid var(--line-soft)}
.side-head+.side-sec{margin-top:0;padding-top:0;border-top:0}
.side-sec-head{gap:6px;min-height:32px;padding:0 8px 0 12px;color:var(--text);font-family:var(--display);font-size:16px;font-weight:700;letter-spacing:.1px}
.side-sec-head .name{line-height:1;padding-top:3px}
.side-sec-head .caret{order:3;width:9px;height:9px;margin:0;color:var(--text-2);opacity:0}
.side-sec-line:hover .caret,.side-sec-head[aria-expanded="false"] .caret{opacity:1}
.side-sec-head .count{order:2;font-family:var(--sans);font-size:12px;color:var(--text-2)}
.side-sec-line:hover{background:transparent}
"""

# C · Card. A letter tile in the project's colour; its threads sit inside a soft card.
C_CSS = """
.side-sec{margin-top:8px;background:var(--surface);border:2px solid var(--line-soft);border-radius:14px;padding:3px}
.side-head+.side-sec{margin-top:2px}
.side-sec-head{gap:9px;min-height:36px;padding:0 8px 0 6px;color:var(--text);font-size:13.5px;font-weight:650}
.tile{display:grid;place-items:center;flex:none;width:24px;height:24px;border-radius:8px;background:var(--pc);box-shadow:inset 0 0 0 1.5px color-mix(in srgb,var(--line) 50%,transparent);font-family:var(--display);font-size:14px;font-weight:800;line-height:1;padding-top:2px;color:var(--text)}
.side-sec-head .caret{order:3;width:9px;height:9px;margin:0;color:var(--text-2);opacity:0}
.side-sec-line:hover .caret,.side-sec-head[aria-expanded="false"] .caret{opacity:1}
.side-sec-head .count{order:2;color:var(--text-2);font-size:12px;font-weight:500}
.side-sec-rows{padding:0 0 2px;border-top:1.5px dashed var(--line-soft);margin:0 4px;padding-top:3px}
.side-sec-rows .side-thread{padding-left:8px;border-radius:9px}
.side-sec-line:hover{background:transparent}
.side-forks::before{left:10.5px}
"""

# Designer round (asked for "a designer flavor one"): D–G, after design-led apps.

# D · Spine (Notion Calendar, Apple Reminders lists): a strip in the project's colour runs down its threads.
D_CSS = """
.side-sec{position:relative;margin-top:10px}
.side-head+.side-sec{margin-top:4px}
.side-sec::before{content:"";position:absolute;left:3px;top:6px;bottom:6px;width:4px;border-radius:4px;background:color-mix(in srgb,var(--pc) 75%,var(--line))}
.side-sec-head{gap:6px;min-height:32px;padding:0 8px 0 16px;color:var(--text);font-size:13.5px;font-weight:700}
.side-sec-head .caret{order:3;width:9px;height:9px;margin:0;color:var(--text-2);opacity:0}
.side-sec-line:hover .caret,.side-sec-head[aria-expanded="false"] .caret{opacity:1}
.side-sec-head .count{order:2;color:var(--text-2);font-size:12px;font-weight:500}
.side-sec-rows{padding-left:6px}
.side-sec-line:hover{background:transparent}
"""

# E · Tag (Arc, Raycast, Craft): the name sits in a sticker pill of the project's colour.
E_CSS = """
.side-sec{margin-top:12px}
.side-head+.side-sec{margin-top:4px}
.side-sec-head{gap:6px;min-height:34px;padding:0 8px 0 6px}
.pilltag{display:inline-flex;align-items:center;gap:6px;max-width:100%;min-width:0;height:26px;padding:0 11px 0 9px;border-radius:999px;background:var(--pc);border:2px solid color-mix(in srgb,var(--pc) 55%,var(--line));box-shadow:0 2px 0 color-mix(in srgb,var(--pc) 45%,var(--line));color:var(--text);font-family:var(--display);font-size:14.5px;font-weight:700;line-height:1}
.pilltag .name{padding-top:3px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pilltag .caret{width:8px;height:8px;color:var(--text-1)}
.side-sec-head .sp{flex:1}
.side-sec-head .count{color:var(--text-2);font-size:12px;font-weight:500}
.side-sec-line:hover{background:transparent}
.side-sec-line:hover .pilltag{filter:brightness(1.03) saturate(1.1)}
"""

# F · Editorial (Things, Bear, a magazine's contents): big display names, a short colour rule, lots of air.
F_CSS = """
.side-sec{margin-top:18px}
.side-head+.side-sec{margin-top:4px}
.side-sec-head{flex-direction:column;align-items:flex-start;gap:5px;min-height:0;padding:4px 8px 6px 12px;color:var(--text)}
.ed{display:flex;align-items:baseline;gap:5px;width:100%;min-width:0}
.ed .name{flex:0 1 auto;font-family:var(--display);font-size:20px;font-weight:800;line-height:1;letter-spacing:-.2px}
.ed sup{color:var(--text-2);font-size:11px;font-weight:600;font-variant-numeric:tabular-nums}
.ed .sp{flex:1}
.ed .side-badge,.ed .side-work{align-self:center}
.rule{width:26px;height:4px;border-radius:4px;background:color-mix(in srgb,var(--pc) 75%,var(--line))}
.side-sec-head[aria-expanded="false"] .ed .name{color:var(--text-2)}
.side-sec-line:hover{background:transparent}
"""

# G · Band (Linear's teams, Figma's sections): the header is a soft band of the project's colour.
G_CSS = """
.side-sec{margin-top:8px}
.side-head+.side-sec{margin-top:2px}
.side-sec-line{background:color-mix(in srgb,var(--pc) 55%,transparent);border-radius:10px}
.side-sec-line:hover{background:color-mix(in srgb,var(--pc) 80%,transparent)}
.side-sec-head{gap:8px;min-height:32px;padding:0 8px 0 10px;color:var(--text);font-size:13px;font-weight:700;letter-spacing:.1px}
.side-sec-head .caret{width:8px;height:8px;color:var(--text-1)}
.side-sec-head .count{color:var(--text-1);font-size:12px;font-weight:600}
.side-sec-rows{padding-top:3px}
"""

# More of C, simpler (the user liked C and asked for simple): one card per project, fewer marks.
C_BASE = """
.side-sec{margin-top:8px;border-radius:14px;padding:3px}
.side-head+.side-sec{margin-top:2px}
.side-sec-head{gap:8px;min-height:34px;padding:0 8px 0 9px;color:var(--text);font-size:13.5px;font-weight:650}
.side-sec-head .caret{order:3;width:9px;height:9px;margin:0;color:var(--text-2);opacity:0}
.side-sec-line:hover .caret,.side-sec-head[aria-expanded="false"] .caret{opacity:1}
.side-sec-head .count{order:2;color:var(--text-2);font-size:12px;font-weight:500}
.side-sec-rows{padding:0 0 2px}
.side-sec-rows .side-thread{padding-left:9px;border-radius:10px}
.side-sec-line:hover{background:transparent}
.side-forks::before{left:11.5px}
"""
# C1 · Plain: a white card with a thin edge and the name. Nothing else.
C1_CSS = C_BASE + ".side-sec{background:var(--surface);border:1.5px solid var(--line-soft)}\n"
# C2 · Dot: the same card without an edge, lifted by a soft shadow; a small dot in the project's colour.
C2_CSS = C_BASE + """.side-sec{background:var(--surface);box-shadow:0 1px 0 color-mix(in srgb,var(--line) 18%,transparent),0 4px 14px -6px color-mix(in srgb,var(--line) 35%,transparent)}
.pdot{flex:none;width:9px;height:9px;border-radius:50%;background:color-mix(in srgb,var(--pc) 70%,var(--line))}
"""
# C3 · Tint: the card itself is a light wash of the project's colour. No edge, no mark.
C3_CSS = C_BASE + """.side-sec{background:color-mix(in srgb,var(--pc) 30%,var(--surface))}
.side-thread.cur{background:var(--surface)}
"""
# C4 · Tile: C as it was, with the dashed line gone and a smaller tile.
C4_CSS = C_BASE + """.side-sec{background:var(--surface);border:1.5px solid var(--line-soft)}
.tile{display:grid;place-items:center;flex:none;width:20px;height:20px;border-radius:7px;background:var(--pc);font-family:var(--display);font-size:12.5px;font-weight:800;line-height:1;padding-top:2px;color:var(--text)}
.side-sec-head{padding-left:6px}
"""

# C with Codex's sticker icons (mockups/sidebar/round3/icons/icons.json), each project an icon.
import json as _json
_IC = os.path.join(OUT, "icons", "icons.json")
PICONS = _json.load(open(_IC))["icons"] if os.path.exists(_IC) else {}
PICON_OF = {"dev-movie": "film", "ruddy-app": "duck", "api-gateway": "plug", "docs-site": "book", "infra-scripts": "wrench"}


def picon(key, cls="pi"):
    inner = PICONS.get(PICON_OF.get(key, "folder"), PICONS.get("folder", '<rect x="4" y="6" width="16" height="12" rx="3"/>'))
    return f'<svg class="i {cls}" viewBox="0 0 24 24" aria-hidden="true">{inner}</svg>'


STICKER = """
.pi{width:18px;height:18px;fill:none;stroke:var(--text);stroke-width:2.45;stroke-linecap:round;stroke-linejoin:round}
.pi .f{fill:var(--icon-fill);stroke:var(--text)}
"""
# I1 · Icon tile: C1's plain card; the icon on a small tile in the project's colour.
I1_CSS = C1_CSS + STICKER + """.ptile{display:grid;place-items:center;flex:none;width:26px;height:26px;border-radius:8px;background:var(--pc);box-shadow:inset 0 0 0 1.5px color-mix(in srgb,var(--line) 40%,transparent);--icon-fill:var(--surface)}
.side-sec-head{padding-left:5px}
"""
# I2 · Icon only: C1's card; the icon alone, filled with the project's colour.
I2_CSS = C1_CSS + STICKER + ".side-sec-head{padding-left:7px;gap:8px}.side-sec-head .pi{--icon-fill:color-mix(in srgb,var(--pc) 72%,var(--line));width:20px;height:20px}\n"
# I3 · Tint + icon: C3's tinted card; the icon filled white on it.
I3_CSS = C3_CSS + STICKER + ".side-sec-head{padding-left:7px;gap:8px}.side-sec-head .pi{--icon-fill:var(--surface);width:20px;height:20px}\n"
# I4 · Picking an icon: I1 with the menu that opens from the project's tile.
I4_CSS = I1_CSS + """
.side{position:relative}
.ipick{position:absolute;left:22px;top:366px;--icon-fill:#f3dcab;z-index:5;width:236px;padding:10px;background:var(--surface);border:2px solid var(--line-soft);border-radius:14px;box-shadow:0 10px 28px -10px color-mix(in srgb,var(--line) 70%,transparent)}
.ipick .lbl{font-size:12px;font-weight:600;color:var(--text-2);margin:0 2px 7px}
.ipick .grid{display:grid;grid-template-columns:repeat(6,1fr);gap:4px}
.ipick .cell{display:grid;place-items:center;height:32px;border-radius:9px}
.ipick .cell:hover{background:color-mix(in srgb,var(--text) 6%,transparent)}
.ipick .cell.on{background:var(--active);box-shadow:inset 0 0 0 2px var(--band1)}
.ipick .sw{display:flex;gap:7px;margin:10px 2px 2px}
.ipick .sw i{width:18px;height:18px;border-radius:50%;box-shadow:inset 0 0 0 1.5px color-mix(in srgb,var(--line) 45%,transparent)}
.ipick .sw i.on{outline:2px solid var(--band1);outline-offset:2px}
"""

# One icon for every project (the user: "not an icon for each project … a unified icon … for a concept in Ruddy").
_CJ = os.path.join(OUT, "icons", "concept.json")
CICONS = _json.load(open(_CJ))["icons"] if os.path.exists(_CJ) else {}
U_CSS = C1_CSS + STICKER + ".side-sec-head{padding-left:7px;gap:8px}.side-sec-head .pi{--icon-fill:#f8e9bf;width:20px;height:20px}\n"
U_NAMES = ["folder", "folder2", "nest", "pond", "coop", "basket"]


def head(opt, key, label, color, end, folded, n):
    count = f'<span class="count">{n}</span>' if folded else ""
    exp = "false" if folded else "true"
    if opt == "a":
        lead = f'<span class="lead">{FOLDER if folded else FOLDER_OPEN}{CARET}</span>'
        inner = f'{lead}<span class="name">{label}</span>{count}{end}'
    elif opt == "b":
        inner = f'<span class="name">{label}</span>{count}{CARET}{end}'
    elif opt == "c":
        inner = f'<span class="tile">{label[0]}</span><span class="name">{label}</span>{count}{CARET}{end}'
    elif opt == "d":
        inner = f'<span class="name">{label}</span>{count}{CARET}{end}'
    elif opt == "e":
        inner = f'<span class="pilltag">{CARET}<span class="name">{label}</span></span><span class="sp"></span>{count}{end}'
    elif opt == "f":
        sup = f'<sup>{n}</sup>' if folded else ""
        inner = f'<span class="ed"><span class="name">{label}</span>{sup}<span class="sp"></span>{end}</span><span class="rule"></span>'
    elif opt == "g":
        inner = f'{CARET}<span class="name">{label}</span>{count}{end}'
    elif opt in ("c1", "c3"):
        inner = f'<span class="name">{label}</span>{count}{CARET}{end}'
    elif opt == "c2":
        inner = f'<span class="pdot"></span><span class="name">{label}</span>{count}{CARET}{end}'
    elif opt == "c4":
        inner = f'<span class="tile">{label[0]}</span><span class="name">{label}</span>{count}{CARET}{end}'
    elif opt in ("i1", "i4"):
        inner = f'<span class="ptile">{picon(key)}</span><span class="name">{label}</span>{count}{CARET}{end}'
    elif opt in ("i2", "i3"):
        inner = f'{picon(key)}<span class="name">{label}</span>{count}{CARET}{end}'
    elif opt.startswith("u:"):
        inner = f'<svg class="i pi" viewBox="0 0 24 24" aria-hidden="true">{CICONS.get(opt[2:], "")}</svg><span class="name">{label}</span>{count}{CARET}{end}'
    else:  # today
        inner = f'{CARET}<span class="sq" style="--pc:{color}"></span><span class="name">{label}</span>{count}{end}'
    return f'<button class="side-sec-head" aria-expanded="{exp}" style="--pc:{color}">{inner}</button>'


def column(opt):
    o = {"names": True, "time": 1, "dots": "dot"}
    secs = []
    for key, state, threads, more in DATA:
        label, color = PROJECTS[key]
        end = ""
        if state and state.startswith("badge"):
            end = f'<span class="side-badge" title="{state[5:]} waiting on you">{state[5:]}</span>'
        elif state == "work":
            end = '<span class="side-work" title="Working"><i></i><i></i><i></i></span>'
        folded = key in FOLDED
        rows = "" if folded else "".join(family(dict(t), o) for t in threads) + (
            f'<button class="side-more">{more} {ic("down")}</button>' if more else "")
        n = 13 if more else len(threads)
        body = f'<div class="side-sec-rows">{rows}</div>' if rows else ""
        secs.append(f'<div class="side-sec" style="--pc:{color}"><div class="side-sec-line">{head(opt, key, label, color, end, folded, n)}</div>{body}</div>')
    faces = "".join(f'<span class="face {a}" title="{n} · ready">{logo(a, 12)}</span>' for a, n in
                    [("claude", "Claude Code"), ("codex", "Codex"), ("agy", "Antigravity")])
    return f"""<aside class="side">
  <div class="side-top"><button class="side-toggle" title="Hide projects">{ic("panel")}</button><span class="side-brand">{DUCK}<span class="word">ruddy</span></span></div>
  <div class="side-new"><button class="new-thread">{ic("compose")}<span class="word">New thread</span><kbd>⌘N</kbd></button></div>
  <div class="side-body">
    <div class="side-head"><span class="label">Projects</span><button class="rb" title="Add a project">{ic("plus")}</button></div>
    {"".join(secs)}
  </div>
  {PICKER if opt == "i4" else ""}
  <div class="side-foot"><button class="side-agents"><span class="agent-faces">{faces}</span></button><button class="rb" title="Settings">{ic("sliders")}</button><button class="rb" title="Dark">{ic("moon")}</button></div>
</aside>"""


def _picker():
    names = list(PICONS) or ["folder"]
    cells = "".join('<span class="cell%s" title="%s"><svg class="i pi" viewBox="0 0 24 24">%s</svg></span>' % (" on" if n == "duck" else "", n, PICONS.get(n, "")) for n in names[:24])
    sw = "".join(f'<i class="{"on" if c == "#f3dcab" else ""}" style="background:{c}"></i>' for c in ["#f6c9b4", "#f3dcab", "#ccdecc", "#d6cdde", "#c5dce4"])
    return f'<div class="ipick"><div class="lbl">Ruddy App</div><div class="grid">{cells}</div><div class="sw">{sw}</div></div>'


PICKER = _picker()

SQ = ".sq{flex:none;width:12px;height:12px;border-radius:4px;background:var(--pc);box-shadow:inset 0 0 0 1.5px color-mix(in srgb,var(--line) 45%,transparent)}\n"
FOLD_CSS = ".side-sec-head[aria-expanded=\"false\"] .caret{transform:none}\n.side-body{overflow:hidden}\n"
TALL = "body{min-height:960px}.win{height:960px}\n"

UNI = [("u:" + n, f"u-{n}.html", U_CSS, f"Ruddy sidebar · U {n}") for n in U_NAMES if n in CICONS]

for opt, file, css, title in UNI + [
    ("today", "today.html", "", "Ruddy sidebar · 现在 Today"),
    ("a", "a-folder.html", A_CSS, "Ruddy sidebar · A 文件夹 Folder"),
    ("b", "b-heading.html", B_CSS, "Ruddy sidebar · B 标题 Heading"),
    ("c", "c-card.html", C_CSS, "Ruddy sidebar · C 卡片 Card"),
    ("c1", "c1-plain.html", C1_CSS, "Ruddy sidebar · C1 素卡 Plain"),
    ("c2", "c2-dot.html", C2_CSS, "Ruddy sidebar · C2 圆点 Dot"),
    ("c3", "c3-tint.html", C3_CSS, "Ruddy sidebar · C3 淡色 Tint"),
    ("c4", "c4-tile.html", C4_CSS, "Ruddy sidebar · C4 字块 Tile"),
    ("i1", "i1-icon-tile.html", I1_CSS, "Ruddy sidebar · I1 图标块 Icon tile"),
    ("i2", "i2-icon.html", I2_CSS, "Ruddy sidebar · I2 图标 Icon"),
    ("i3", "i3-tint-icon.html", I3_CSS, "Ruddy sidebar · I3 淡色+图标 Tint + icon"),
    ("i4", "i4-pick.html", I4_CSS, "Ruddy sidebar · I4 选图标 Picking an icon"),
    ("d", "d-spine.html", D_CSS, "Ruddy sidebar · D 色条 Spine"),
    ("e", "e-tag.html", E_CSS, "Ruddy sidebar · E 贴纸 Tag"),
    ("f", "f-editorial.html", F_CSS, "Ruddy sidebar · F 杂志 Editorial"),
    ("g", "g-band.html", G_CSS, "Ruddy sidebar · G 色带 Band"),
]:
    body = f'<div class="win">\n{column(opt)}\n{CARD}\n</div>'
    open(os.path.join(OUT, file), "w").write(
        page(title, BASE_CSS + S1_CSS + S3_CSS + SQ + FOLD_CSS + css + WIN_CSS + TALL, body,
             "Project folders: " + title.split("· ")[1] + ". Infra Scripts is shown folded."))
print("ok")
