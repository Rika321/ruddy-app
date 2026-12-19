#!/usr/bin/env python3
"""Generates mockups/composer/index.html: the reply box, today and three designer-style candidates.
Run from the repo root.
  A  Soft card   Claude, ChatGPT: a lifted card, sans text, one quiet row of plain words.
  B  Tray        Linear, Raycast, Notion AI: text on top, a tinted tray of labelled pills below.
  C  Capsule     Messages, Arc, Perplexity: one rounded capsule; the duck holds model, level, access and team.
"""
import json, os, re

ROOT = os.getcwd()
OUT = os.path.join(ROOT, "mockups/composer")
LOGOS = json.load(open(os.path.join(ROOT, "mockups/sidebar/round3/_gen/logos.json")))
DUCK = re.search(r'<svg class="duck".*?</svg>', open(os.path.join(ROOT, "mockups/sidebar/d-spaces.html")).read()).group(0)


def duck(size=22, cls="dk"):
    return DUCK.replace('class="duck"', f'class="{cls}"').replace('width="40" height="32"', f'width="{size}" height="{round(size*0.8)}"', 1)


def logo(agent, size=12):
    l = LOGOS[agent]
    return (f'<svg viewBox="{l["vb"]}" width="{size}" height="{size}" aria-hidden="true">'
            f'<path d="{l["d"]}" fill="{l["fill"]}"/></svg>')


P = {
    "plus": '<path d="M12 5v14M5 12h14"/>',
    "lock": '<rect x="5" y="10.5" width="14" height="10" rx="2.6"/><path d="M8.5 10.5V7.8a3.5 3.5 0 0 1 6.8-1.2"/>',
    "shield": '<path d="M12 3l7 2.6v5.4c0 4.5-3 7.7-7 9-4-1.3-7-4.5-7-9V5.6z"/>',
    "mic": '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21"/>',
    "send": '<path d="M12 19V5"/><path d="m5 12 7-7 7 7"/>',
    "up": '<path d="m6 15 6-6 6 6"/>',
    "down": '<path d="m7 10 5 5 5-5"/>',
    "clip": '<path d="m20 11.5-8.2 8.2a5 5 0 0 1-7.1-7.1l8.5-8.5a3.3 3.3 0 0 1 4.7 4.7l-8.4 8.4a1.7 1.7 0 0 1-2.4-2.4l7.7-7.7"/>',
    "x": '<path d="M7 7l10 10M17 7 7 17"/>',
    "chev": '<path d="m9 6 6 6-6 6"/>',
}


def ic(name, cls="i"):
    return f'<svg class="{cls}" viewBox="0 0 24 24" aria-hidden="true">{P[name]}</svg>'


STOP = '<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><rect x="7" y="7" width="10" height="10" rx="2.2" fill="currentColor" stroke="none"/></svg>'


def ring(pct, size=18, sw=2.4):
    r = (size - sw) / 2
    c = 2 * 3.14159 * r
    return (f'<svg class="ring" viewBox="0 0 {size} {size}" width="{size}" height="{size}" aria-hidden="true">'
            f'<circle cx="{size/2}" cy="{size/2}" r="{r}" fill="none" stroke="var(--line-soft)" stroke-width="{sw}"/>'
            f'<circle cx="{size/2}" cy="{size/2}" r="{r}" fill="none" stroke="var(--text-2)" stroke-width="{sw}" stroke-linecap="round" '
            f'stroke-dasharray="{c*pct:.1f} {c:.1f}" transform="rotate(-90 {size/2} {size/2})"/></svg>')


def faces(team=("claude", "codex", "agy"), cls="faces"):
    return f'<span class="{cls}">' + "".join(f'<span class="face">{logo(a, 11)}</span>' for a in team) + "</span>"


TEXT = "Make the gallery calmer: fewer borders, bigger pictures, and keep the duck."
SHORT = "also check the dark theme"
THUMB = '<span class="thumb"><span class="pic"></span><span class="nm">frame-12.png</span><button class="x">' + ic("x") + '</button></span>'


def txt(state, ph="Reply to Ruddy"):
    if state == "typing":
        return f'<div class="tx">{TEXT}</div>'
    if state == "working":
        return f'<div class="tx">{SHORT}</div>'
    return f'<div class="tx ph">{ph}</div>'

# ---------------------------------------------------------------- Today


def today(state):
    sendbtn = (f'<button class="t-btn t-stop">{STOP}</button><button class="t-btn t-send">{ic("send")}</button>'
               if state == "working" else f'<button class="t-btn t-send">{ic("send")}</button>')
    att = f'<div class="t-att">{THUMB}</div>' if state == "typing" else ""
    return f'''<div class="t-box">{att}<div class="t-entry"><span class="t-caret">&gt;</span>{txt(state)}</div>
<div class="t-row"><button class="t-btn">{ic("plus")}</button><button class="t-btn t-mode">{ic("lock")}{ic("up","i s")}</button>
<span class="t-chip">{duck(20)}<span class="t-lab">O</span></span><span class="t-team">{logo("claude",13)}<span>+2</span>{ic("up","i s")}</span>
<span class="t-ring">{ring(0.64 if state=="working" else 0.38)}</span><button class="t-btn">{ic("mic")}</button>{sendbtn}</div></div>'''

# ---------------------------------------------------------------- A · Soft card


def a(state):
    empty = state == "empty" or state == "dark"
    send = (f'<button class="a-stop" title="Stop">{STOP}</button><button class="a-send">{ic("send")}</button>'
            if state == "working" else f'<button class="a-send{" off" if empty else ""}">{ic("send")}</button>')
    att = f'<div class="a-att">{THUMB}</div>' if state == "typing" else ""
    narrow = state == "working"
    model = (f'<button class="a-model">{duck(18)}<span>Opus 5.5</span>' + ("" if narrow else '<span class="lv">Max</span>')
             + f'{faces()}{ic("down","i s")}</button>')
    return f'''<div class="a-box">{att}{txt(state)}
<div class="a-row"><button class="a-ghost">{ic("plus")}</button><button class="a-ghost a-risky" title="Full access">{ic("lock")}</button>
<span class="sp"></span>{model}<span class="a-ring" title="38% of the context">{ring(0.64 if narrow else 0.38, 16, 2.2)}</span>
<button class="a-ghost">{ic("mic")}</button>{send}</div></div>'''

# ---------------------------------------------------------------- A with today's icons (src/components/Icon.tsx, sticker set)
ST = {
    "plus": '<path d="M4.5 12h15M12 4.5v15" stroke-width="2.9"/>',
    "lock": '<path d="M7.4 10V7.3a4.6 4.6 0 0 1 9.2 0V10"/><rect class="f" x="4.2" y="10" width="15.6" height="11.4" rx="3.8"/><path d="M12 14.5v2.4" stroke-width="2.7"/>',
    "mic": '<rect class="f" x="8.3" y="2.3" width="7.4" height="11.3" rx="3.7" stroke-width="2.3"/><path d="M4.3 10.2a7.7 7.7 0 0 0 15.4 0M12 18v3.6" stroke-width="2.35"/>',
    "send": '<path class="f" d="M9 18.6v-6.1H5.6c-1.7 0-2.5-1.7-1.3-3l5.8-6a2.6 2.6 0 0 1 3.8 0l5.8 6c1.2 1.3.4 3-1.3 3H15v6.1c0 1.7-1.2 2.6-3 2.6s-3-.9-3-2.6Z"/>',
    "stop": '<rect class="f" x="5" y="5" width="14" height="14" rx="4.2" stroke-width="2.8"/>',
    "down": '<path d="m5.8 9 4.9 5a1.8 1.8 0 0 0 2.6 0l4.9-5" stroke-width="2.9"/>',
}


def st(name, small=False):
    return f'<svg class="st{" small" if small else ""}" viewBox="0 0 24 24" aria-hidden="true">{ST[name]}</svg>'


def a2(state, v=""):
    empty = state == "empty" or state == "dark"
    narrow = state == "working"
    send = (f'<button class="a2-stop" title="Stop">{st("stop")}</button><button class="a2-send">{st("send")}</button>'
            if narrow else f'<button class="a2-send{" off" if empty else ""}">{st("send")}</button>')
    att = f'<div class="a-att">{THUMB}</div>' if state == "typing" else ""
    model = (f'<button class="a-model">{duck(18)}<span>Opus 5.5</span>' + ("" if narrow else '<span class="lv">Max</span>')
             + f'{faces()}{st("down", True)}</button>')
    return f'''<div class="a-box a2{(" v-" + v) if v else ""}">{att}{txt(state)}
<div class="a-row"><button class="a-ghost">{st("plus")}</button><button class="a-ghost a-risky" title="Full access">{st("lock")}</button>
<span class="sp"></span>{model}<span class="a-ring" title="38% of the context">{ring(0.64 if narrow else 0.38, 16, 2.2)}</span>
<button class="a-ghost">{st("mic")}</button>{send}</div></div>'''

# ---------------------------------------------------------------- B · Tray


def b(state):
    empty = state == "empty" or state == "dark"
    narrow = state == "working"
    send = (f'<button class="b-stop">{STOP}<span>Stop</span></button><button class="b-send">{ic("send")}</button>'
            if narrow else f'<button class="b-send{" off" if empty else ""}">{ic("send")}</button>')
    att = f'<div class="b-att">{THUMB}</div>' if state == "typing" else ""
    model = (f'<button class="b-pill">{duck(18)}<b>Opus 5.5</b>' + ("" if narrow else '<span class="lv">Max</span>') + '</button>')
    team = f'<button class="b-pill b-team">{faces()}</button>'
    mode = ('' if narrow else f'<button class="b-pill b-risky">{ic("lock")}<span>Full access</span></button>')
    return f'''<div class="b-box"><div class="b-top">{att}{txt(state)}<button class="b-clip">{ic("clip")}</button></div>
<div class="b-tray">{model}{team}{mode}<span class="sp"></span><span class="b-ring">{ring(0.64 if narrow else 0.38, 16, 2.2)}</span>
<button class="b-ghost">{ic("mic")}</button>{send}</div></div>'''

# ---------------------------------------------------------------- C · Capsule


def c(state, sheet=False):
    empty = state == "empty" or state == "dark"
    tall = state == "typing"
    pct = 0.64 if state == "working" else 0.38
    if state == "working":
        right = f'<button class="c-mic">{ic("mic")}</button><button class="c-send c-stopb">{STOP}{ring(pct, 40, 2.6)}</button><button class="c-send">{ic("send")}</button>'
    else:
        right = f'<button class="c-mic">{ic("mic")}</button><button class="c-send{" off" if empty else ""}">{ic("send")}{ring(pct, 40, 2.6)}</button>'
    att = f'<div class="c-att">{THUMB}</div>' if tall else ""
    sh = ""
    if sheet:
        sh = f'''<div class="c-sheet"><div class="c-sh-row"><span class="k">Model</span><span class="v">{duck(16)} Opus 5.5</span>{ic("chev","i s")}</div>
<div class="c-sh-row"><span class="k">Level</span><span class="seg"><span>Low</span><span>High</span><span class="on">Max</span></span></div>
<div class="c-sh-row"><span class="k">Access</span><span class="v risky">{ic("lock","i s")} Full access</span>{ic("chev","i s")}</div>
<div class="c-sh-row"><span class="k">Team</span>{faces(cls="faces big")}{ic("chev","i s")}</div>
<div class="c-sh-sep"></div><div class="c-sh-row"><span class="k">{ic("clip","i s")} Files and images</span><kbd>⌘U</kbd></div></div>'''
    return f'''<div class="c-wrap">{sh}<div class="c-box{" tall" if tall else ""}">
<button class="c-duck{" on" if sheet else ""}">{duck(24)}<span class="c-badge">{ic("lock")}</span></button>
<div class="c-mid">{att}{txt(state, "Reply to Ruddy")}</div>{right}</div>
<div class="c-under">Opus 5.5 Max · {faces(cls="faces tiny")}</div></div>'''


CSS = open(os.path.join(os.path.dirname(__file__), "mock.css")).read()

STATES = [("empty", "空 Empty", 560), ("typing", "输入中 Typing", 560), ("working", "运行中 · 窄 Working · narrow", 380), ("dark", "深色 Dark", 560)]
COLS = [
    ("today", "现在 Today", "等宽字 “>”，七个小图标挤一行；窄时模型名只剩 “O”。 · Mono “>”, seven small marks in one row; narrow, the model shrinks to “O”.", today),
    ("a", "A 柔卡片 Soft card", "浮起的白卡片，正文用无衬线；底部一行：模型和团队合成一个字样按钮。像 Claude、ChatGPT。 · A lifted card; one row with model + team as plain words. Claude, ChatGPT.", a),
    ("a2", "A + 今天的图标 Today's icons", "A 的布局，图标换回现在 app 里的贴纸图标（加号、锁、麦克风、发送箭头）；发送仍是黄色圆按钮加墨色描边。 · A's layout with the app's sticker icons; Send keeps today's yellow button with the ink rim.", a2),
    ("a3", "A3 奶油 Cream", "和现在输入框同一个奶油底色 #fff8e8，浅金描边。 · Today's cream #fff8e8 with a soft gold rim.", lambda st: a2(st, "cream")),
    ("a4", "A4 黄油 Butter", "更暖一点的黄油色 #faf1dc（侧栏选中那种），无阴影描边更淡。 · Warmer butter #faf1dc, a faint rim.", lambda st: a2(st, "butter")),
    ("a5", "A5 蜂蜜 Honey", "最黄的一款：蜂蜜色 #f8e9bf（气泡的颜色），没有描边，只有柔影。 · The yellowest: honey #f8e9bf like your message bubble, no rim, a soft shadow.", lambda st: a2(st, "honey")),
    ("a6", "A6 今天的描边 Today's rim", "奶油底 + 现在的 2px 墨棕描边，只把布局换成 A。最接近现在。 · Cream with today's 2px ink rim; only the layout changes. Closest to today.", lambda st: a2(st, "rim")),
    ("a7", "A7 阳光 Sunny", "上浅下深的奶油到蜂蜜渐变，金色描边，像一块小黄油。 · Cream-to-honey wash with a gold rim.", lambda st: a2(st, "sunny")),
    ("b", "B 托盘 Tray", "上面写字，下面一条浅色托盘放带标签的小药丸：模型、团队、权限。像 Linear、Raycast。 · Text on top, a tinted tray of labelled pills. Linear, Raycast.", b),
    ("c", "C 胶囊 Capsule", "一个圆胶囊：左边小鸭子收起模型/级别/权限/团队，右边麦克风和发送；上下文进度画在发送按钮的外圈。像 Messages、Arc。 · One capsule; the duck holds model, level, access and team; the context ring wraps Send. Messages, Arc.", c),
]


def cell(fn, st, w, extra=""):
    dark = " dark" if st == "dark" else ""
    pane = f'<div class="pane{dark}" style="--w:{w}px"><div class="said"><i style="width:92%"></i><i style="width:78%"></i><i style="width:54%"></i></div>{fn(st)}</div>'
    return pane


rows = []
for key, title, cap, fn in COLS:
    cells = "".join(f'<figure><div class="tag">{lab}</div>{cell(fn, st, w)}</figure>' for st, lab, w in STATES)
    if key == "c":
        cells += f'<figure><div class="tag">鸭子打开 Duck opened</div><div class="pane" style="--w:560px;padding-top:250px"><div class="said"><i style="width:60%"></i></div>{c("empty", sheet=True)}</div></figure>'
    count = {"today": 7, "a": 6, "a2": 6, "a3": 6, "a4": 6, "a5": 6, "a6": 6, "a7": 6, "b": 7, "c": 3}[key]
    rows.append(f'<section class="col-{key}"><h2>{title}<span class="cnt">{count} controls</span></h2><p class="cap">{cap}</p><div class="cells">{cells}</div></section>')

FONTS = "".join(
    f'@font-face{{font-family:"Baloo 2";font-weight:{w};font-display:swap;'
    f'src:url("../../node_modules/@fontsource/baloo-2/files/baloo-2-latin-{w}-normal.woff2") format("woff2");}}\n'
    for w in (600, 700, 800))

html = f'''<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Ruddy reply box · designer style</title><style>{FONTS}{CSS}</style></head><body>
<h1>{DUCK} Ruddy 输入框 Reply box · 设计感 Designer style</h1>
{"".join(rows)}
</body></html>'''
open(os.path.join(OUT, "index.html"), "w").write(html)
print("wrote", os.path.join(OUT, "index.html"))
