#!/usr/bin/env python3
"""Writes forks.html and index.html into mockups/sidebar/round2 (and the s1–s3 windows via gen)."""
import html, os
import gen
import scroll  # noqa: F401  (writes r1–r3)
from gen import ic, logo, CARET, state_mark, when, OUT

T = lambda **k: k  # a thread


def scen():
    p1 = T(title="Dev movie: how Ruddy works", state="idle", time="2m", helpers=[
        T(title="voice", state="work", time="6m", agent="claude"),
        T(title="frames", state="idle", time="4m", agent="codex"),
        T(title="render", state="wait", agent="claude")], forks=[])
    return [
        ("① 3 个助手，展开", "3 helpers, open", dict(p1, folded=False)),
        ("② 同一个，折叠", "The same, folded", dict(p1, folded=True)),
        ("③ 2 个分支，一个正打开", "2 forks, one is open", T(
            title="Router rules", state="idle", time="12m", helpers=[], forks=[
                T(title="Router rules · per project", short="per project", state="idle", time="1m", cur=True, v="B"),
                T(title="Router rules · 10 min window", short="10 min window", state="wait", v="A")])),
        ("④ 分支的分支", "A fork of a fork", T(
            title="Router rules", state="idle", time="12m", helpers=[], forks=[
                T(title="Router rules · 10 min window", short="10 min window", state="idle", time="6m", v="A", forks=[
                    T(title="10 min window · with tests", short="with tests", state="work", v="A.1")])])),
        ("⑤ 正在写的分支", "A fork being written", T(
            title="Plan a cache for the model list", state="idle", time="20m", helpers=[], draft="B", forks=[
                T(title="Plan a cache · in memory", short="in memory", state="idle", time="8m", v="A")])),
        ("⑥ 助手和分支都有", "Helpers and forks", T(
            title="Check the walkthrough video", state="idle", time="5m", sum_folded=True, helpers=[
                T(title="captions", state="wait", agent="codex"),
                T(title="music", state="work", time="3m", agent="claude")], forks=[
                T(title="Walkthrough · shorter cut", short="shorter cut", state="idle", time="9m", v="A"),
                T(title="Walkthrough · with subtitles", short="with subtitles", state="idle", time="1h", v="B")])),
    ]


def tail(t):
    """Today's end of a row: a badge for a helper that waits, nothing while busy, else the time."""
    if t.get("draft_row"):
        return '<span class="when">draft</span>'
    if t["state"] == "wait":
        return '<span class="side-badge" title="Waiting on you">1</span>' if t.get("agent") else ""
    if t["state"] == "work" and not t.get("agent"):
        return ""
    return f'<span class="when">{when(t["time"], 1)}</span>' if t.get("time") else ""


def trow(t, lead=None, title=None, extra="", end=None):
    cls = ["side-thread"]
    if t.get("agent"): cls.append("asked")
    if t.get("cur"): cls.append("cur")
    if t["state"] == "wait": cls.append("waits")
    if t.get("draft_row"): cls.append("draft")
    if lead is None:
        lead = '<span class="dot draft"></span>' if t.get("draft_row") else state_mark(t["state"], "dot")
        if t.get("agent"): lead += logo(t["agent"])
    title = title if title is not None else t["title"]
    end = tail(t) if end is None else end
    return (f'<button class="side-thread {" ".join(cls[1:])}" title="{html.escape(t["title"])}">{lead}'
            f'<span class="title">{html.escape(title)}</span>{extra}{end}</button>')


def all_forks(p):
    """Today's order: forks of forks sit flat under the same thread."""
    out = []
    for f in p["forks"]:
        out.append(f)
        out.extend(f.get("forks", []))
    return out


def draft_of(p):
    return T(title=f"Fork of {p['title']}", state="idle", draft_row=True, cur=True)


def counts(p):
    """The chips a folded row shows today."""
    s = ""
    hs, fs = p["helpers"], all_forks(p)
    if hs:
        bad = any(h["state"] == "wait" for h in hs)
        s += f'<span class="side-fork-count{" bad" if bad else ""}" title="{len(hs)} agents">{ic("team")}{len(hs)}</span>'
    if fs:
        bad = any(f["state"] == "wait" for f in fs)
        s += f'<span class="side-fork-count{" bad" if bad else ""}" title="{len(fs)} forks">{ic("fork")}{len(fs)}</span>'
    return s


def fold_btn(shut):
    return f'<button class="side-fold{" shut" if shut else ""}" title="{"Show" if shut else "Hide"} agents and forks">{CARET}</button>'


# ---------- F1 today ----------
def f1(p):
    kids = p["helpers"] + all_forks(p)
    draft = [draft_of(p)] if p.get("draft") else []
    if p.get("folded"):
        return f'<div class="side-line has-forks">{fold_btn(True)}{trow(p, extra=counts(p))}</div>'
    head = f'<div class="side-line{" has-forks" if kids else ""}">{fold_btn(False) if kids else ""}{trow(p)}</div>'
    return head + f'<div class="side-forks">{"".join(trow(k) for k in kids + draft)}</div>'


# ---------- F2 branch ----------
def f2_lead(t, fork):
    if t.get("agent"):
        pip = {"work": '<i class="pip good"></i>', "wait": '<i class="pip bad"></i>'}.get(t["state"], "")
        return f'<span class="lg">{logo(t["agent"], 15)}{pip}</span>'
    dot = '<span class="dot draft"></span>' if t.get("draft_row") else state_mark(t["state"], "dot")
    return (f'<span class="fk" title="Forked here">{ic("fork", "i s")}</span>' if fork else "") + dot


def f2_items(items):
    out = []
    for t, fork in items:
        nested = ""
        if t.get("forks"):
            nested = f'<div class="br-kids deep">{f2_items([(k, True) for k in t["forks"]])}</div>'
        out.append(f'<div class="br-item{" fork" if fork else ""}">{trow(t, lead=f2_lead(t, fork))}{nested}</div>')
    return "".join(out)


def f2(p):
    if p.get("folded"):
        return f'<div class="side-line has-forks">{fold_btn(True)}{trow(p, extra=counts(p))}</div>'
    items = [(h, False) for h in p["helpers"]] + [(f, True) for f in p["forks"]]
    if p.get("draft"): items.append((draft_of(p), True))
    return (f'<div class="side-line has-forks">{fold_btn(False)}{trow(p)}</div>'
            f'<div class="br-kids">{f2_items(items)}</div>')


# ---------- F3 avatar stack ----------
def stack(hs):
    if not hs: return ""
    faces = "".join(
        f'<span class="av{" bad" if h["state"] == "wait" else ""}" title="{h["title"]} · {"waiting on you" if h["state"] == "wait" else "working" if h["state"] == "work" else "idle"}">{logo(h["agent"], 11)}</span>'
        for h in hs)
    return f'<span class="stack" title="Helpers: click to open">{faces}</span>'


def f3(p):
    hs, fs = p["helpers"], all_forks(p)
    draft = [draft_of(p)] if p.get("draft") else []
    head = trow(p, extra=stack(hs))
    out = f'<div class="side-line{" has-forks" if fs else ""}">{fold_btn(False) if fs else ""}{head}</div>'
    if hs and not p.get("folded") and not fs:
        rows = "".join(
            f'<div class="pop-row">{state_mark(h["state"], "dot")}{logo(h["agent"])}<span class="title">{h["title"]}</span>{tail(h)}</div>'
            for h in hs)
        out += f'<div class="pop" role="menu">{rows}</div>'
    if fs or draft:
        out += f'<div class="side-forks">{"".join(trow(k) for k in fs + draft)}</div>'
    return out


# ---------- F4 variants ----------
def tile(text, state="idle", dashed=False):
    cls = "vt" + {"wait": " bad", "work": " good"}.get(state, "") + (" dashed" if dashed else "")
    return f'<span class="{cls}">{text}</span>'


def f4(p):
    fs = sorted(all_forks(p), key=lambda f: f["v"])
    hs = p["helpers"]
    if p.get("folded"):
        return f'<div class="side-line has-forks">{fold_btn(True)}{trow(p, extra=counts(p))}</div>'
    has_v = bool(fs) or p.get("draft")
    head = trow(p, lead=tile("原稿", p["state"]) if has_v else None)
    kids = "".join(trow(h) for h in hs)
    kids += "".join(trow(f, lead=tile(f["v"], f["state"]), title=f["short"]) for f in fs)
    if p.get("draft"):
        d = draft_of(p)
        kids += trow(d, lead=tile("+ " + p["draft"], dashed=True), title="new variant")
    return (f'<div class="side-line has-forks">{fold_btn(False)}{head}</div>'
            f'<div class="side-forks{" vkids" if has_v else ""}">{kids}</div>')


# ---------- F5 summary line ----------
def summary(p):
    hs, fs = p["helpers"], all_forks(p)
    bits = []
    if fs: bits.append(f'{len(fs)} {"fork" if len(fs) == 1 else "forks"}')
    if hs: bits.append(f'{len(hs)} {"helper" if len(hs) == 1 else "helpers"}')
    need = sum(1 for k in hs + fs if k["state"] == "wait")
    if need: bits.append(f'<b>{need} needs you</b>')
    icon = ic("fork", "i s") if fs else ic("team", "i s")
    return f'<button class="sum" title="Show them">{icon}<span>{" · ".join(bits)}</span></button>'


def f5(p):
    if p.get("folded") or p.get("sum_folded"):
        return f'<div class="side-line has-forks">{fold_btn(True)}{trow(p)}</div>{summary(p)}'
    return f1(p)


TREATS = [
    ("F1", "今天", "Today", "现在的样子：直线、折叠后显示数量。", f1),
    ("F2", "树枝", "Branch", "圆角分叉线；分支带 ⑂；助手用自己的标志。", f2),
    ("F3", "头像叠", "Avatar stack", "助手叠在行尾，点开看；只有分支是子行。", f3),
    ("F4", "版本", "Variants", "分支是 A、B 版本，原线程是原稿。", f4),
    ("F5", "折叠条", "Summary line", "折叠后一行小字总结；展开同 F1。", f5),
]

SHEET_CSS = gen.BASE_CSS + gen.S1_CSS + """
body{background:var(--page);padding:26px 28px 40px}
h1{font-family:var(--display);font-weight:800;font-size:26px;line-height:1;margin:0 0 18px;display:flex;align-items:center;gap:10px}
h1 .duck{width:36px;height:29px;shape-rendering:crispEdges}
.sheet{display:grid;grid-template-columns:150px repeat(5,280px);column-gap:22px}
.th{padding:0 8px 10px;border-bottom:2px solid var(--line-soft)}
.th b{display:block;font-family:var(--display);font-weight:800;font-size:18px;line-height:1.1}
.th small{display:block;margin-top:3px;font-size:11.5px;line-height:1.35;color:var(--text-2)}
.lab{padding:16px 0 12px;border-bottom:1.5px dashed var(--line-soft);font-size:12px;line-height:1.4;color:var(--text-2)}
.lab span{display:block;font-size:11px;opacity:.8}
.cell{padding:10px 0 12px;border-bottom:1.5px dashed var(--line-soft)}
.cell .side-sec-rows{padding:0}
/* F2 branch */
.br-kids{display:flex;flex-direction:column;gap:1px;padding-left:26px}
.br-kids.deep{padding-left:36px;margin-top:1px}
.br-item{position:relative}
.br-item>.side-thread{padding-left:4px;gap:6px}
.br-item>.side-thread .dot{margin-left:2px}
.br-item::before{content:"";position:absolute;left:-11.5px;top:-1px;width:13px;height:17.5px;border-left:2px solid var(--line-soft);border-bottom:2px solid var(--line-soft);border-bottom-left-radius:10px}
.br-item:not(:last-child)::after{content:"";position:absolute;left:-11.5px;top:-1px;bottom:-1px;border-left:2px solid var(--line-soft)}
.br-kids.deep>.br-item::before,.br-kids.deep>.br-item:not(:last-child)::after{left:-11.5px}
.fk{display:inline-flex;color:var(--text-2);margin-left:-2px}
.fk .i{width:12px;height:12px;stroke-width:2.2}
.lg{position:relative;display:inline-flex}
.pip{position:absolute;right:-3px;bottom:-2px;width:7px;height:7px;border-radius:50%;border:1.5px solid var(--page)}
.pip.good{background:var(--good)}.pip.bad{background:var(--bad)}
/* F3 avatar stack */
.stack{display:flex;flex:none;align-items:center}
.av{display:grid;place-items:center;width:20px;height:20px;margin-left:-6px;background:var(--surface);border:2px solid var(--line-soft);border-radius:50%}
.av:first-child{margin-left:0}
.av.bad{border-color:var(--bad)}
.pop{margin:4px 6px 2px auto;width:196px;padding:4px;background:var(--surface);border:2px solid var(--line);border-radius:12px}
.pop-row{display:flex;align-items:center;gap:8px;min-height:28px;padding:0 8px;border-radius:8px;font-size:13px}
.pop-row:hover{background:color-mix(in srgb,var(--text) 6%,transparent)}
.pop-row .title{flex:1}
/* F4 variants */
.vt{display:inline-grid;flex:none;place-items:center;min-width:19px;height:19px;padding:0 4px;margin-left:-6px;background:var(--surface);border:2px solid var(--line-soft);border-radius:6px;color:var(--text-1);font-family:var(--display);font-weight:700;font-size:12px;line-height:1;padding-top:2px}
.vt.bad{border-color:var(--bad);color:var(--bad-text)}
.vt.good{border-color:var(--good);color:var(--good-text)}
.vt.dashed{border-style:dashed;border-color:var(--line);background:transparent}
.side-forks.vkids::before{left:17.5px}
.side-forks.vkids{padding-left:24px}
/* F5 summary line */
.sum{display:flex;align-items:center;gap:6px;min-height:24px;margin:0 0 0 28px;padding:0 8px;background:transparent;border:0;border-radius:8px;color:var(--text-2);font-size:12px}
.sum:hover{background:color-mix(in srgb,var(--text) 6%,transparent);color:var(--text-1)}
.sum b{color:var(--bad-text);font-weight:600}
"""


def build_sheet():
    head = '<div></div>' + "".join(
        f'<div class="th"><b>{k} {zh} {en}</b><small>{note}</small></div>' for k, zh, en, note, _ in TREATS)
    rows = ""
    for zh, en, p in scen():
        rows += f'<div class="lab">{zh}<span>{en}</span></div>'
        for *_, fn in TREATS:
            rows += f'<div class="cell"><div class="side-sec-rows">{fn(p)}</div></div>'
    body = (f'<h1>{gen.DUCK} 分支和助手 · Forks and helpers</h1>'
            f'<div class="sheet">{head}{rows}</div>')
    open(os.path.join(OUT, "forks.html"), "w").write(gen.page(
        "Ruddy sidebar · forks and helpers", SHEET_CSS, body,
        "Six scenarios × five treatments; each column is a 280px piece of the S1 sidebar."))


INDEX = """<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Ruddy sidebar · round 2</title>
<style>
""" + gen.FONTS + """
:root{--page:#fff8e8;--surface:#fffdf7;--line:#9a825f;--line-soft:#decfaf;--text:#33271b;--text-2:#725f48;--display:"Baloo 2","Arial Rounded MT Bold",system-ui,sans-serif}
*{box-sizing:border-box}
body{margin:0;background:var(--page);color:var(--text);font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;padding:28px 32px 48px}
h1{font-family:var(--display);font-weight:800;font-size:28px;margin:0 0 20px;display:flex;align-items:center;gap:10px}
h1 .duck{width:40px;height:32px;shape-rendering:crispEdges}
h2{font-family:var(--display);font-weight:800;font-size:21px;margin:36px 0 12px}
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(320px,1fr));gap:24px}
figure{margin:0}
.frame{position:relative;width:100%;aspect-ratio:1000/625;border:2px solid var(--line);border-radius:14px;overflow:hidden;background:var(--surface)}
.frame iframe{position:absolute;left:0;top:0;width:1000px;height:625px;border:0;transform-origin:0 0}
.frame img{width:100%;height:100%;object-fit:cover;display:block}
.today .frame{border-style:dashed}
.sheet{position:relative;width:100%;border:2px solid var(--line);border-radius:14px;overflow:hidden;background:var(--page)}
.sheet iframe{position:absolute;left:0;top:0;width:SHEET_Wpx;height:SHEET_Hpx;border:0;transform-origin:0 0}
figcaption{margin-top:9px;font-size:13.5px;line-height:1.45;color:var(--text-2)}
figcaption b{font-family:var(--display);font-weight:800;font-size:17px;color:var(--text);margin-right:6px}
figcaption a{color:inherit;font-size:12px;margin-left:6px}
</style>
</head>
<body>
<h1>DUCK Ruddy sidebar · 第二轮 Round 2</h1>
<div class="grid">
  <figure class="today"><div class="frame"><img src="../../../docs/images/home.png" alt="Ruddy today"></div>
    <figcaption><b>现在 Today</b>今天的侧栏。 · Today’s sidebar, for comparison.</figcaption></figure>
  <figure><div class="frame"><iframe src="s1-tidy.html" title="S1 整理 Tidy" scrolling="no"></iframe></div>
    <figcaption><b>S1 整理 Tidy</b>项目名变成 “Dev Movie” 加小色块，时间写 “2 min”，底部是助手小头像。 · Display names with a colour square, “2 min”, agent faces in the foot.<a href="s1-tidy.html" target="_blank">open ↗</a></figcaption></figure>
  <figure><div class="frame"><iframe src="s2-soft.html" title="S2 柔和 Soft" scrolling="no"></iframe></div>
    <figcaption><b>S2 柔和 Soft</b>S1 + 当前线程是描边圆角条，状态点变成小圆环，项目标题更安静。 · S1 + an outlined pill for the open thread, rings for states, quieter headers.<a href="s2-soft.html" target="_blank">open ↗</a></figcaption></figure>
  <figure><div class="frame"><iframe src="s3-quiet.html" title="S3 安静 Quiet" scrolling="no"></iframe></div>
    <figcaption><b>S3 安静 Quiet</b>S1 + 时间和小图标只在悬停或当前行出现，等你的红点一直在，项目之间更松。 · S1 + times and marks only on hover or the open row; red badges stay; more air.<a href="s3-quiet.html" target="_blank">open ↗</a></figcaption></figure>
</div>
<h2>滚动 · Scrolling</h2>
<div class="grid">
  <figure><div class="frame"><iframe src="r1-scrollbar.html" title="R1 墨线滚动条 Ink scrollbar" scrolling="no"></iframe></div>
    <figcaption><b>R1 墨线滚动条 Ink scrollbar</b>细细的米色滚动条，只在鼠标放在列表上时出现。 · A thin scrollbar in the sidebar’s colours, only while the pointer is over the list.<a href="r1-scrollbar.html" target="_blank">open ↗</a></figcaption></figure>
  <figure><div class="frame"><iframe src="r2-edges.html" title="R2 边线 Edge lines" scrolling="no"></iframe></div>
    <figcaption><b>R2 边线 Edge lines</b>没有滚动条；上面或下面还有内容时，出现一条 2px 细线。 · No scrollbar; a 2px line shows when there is more above or below.<a href="r2-edges.html" target="_blank">open ↗</a></figcaption></figure>
  <figure><div class="frame"><iframe src="r3-sticky.html" title="R3 项目名停住 Sticky names" scrolling="no"></iframe></div>
    <figcaption><b>R3 项目名停住 Sticky names</b>往下滚时，项目名停在顶上，一直知道自己在哪个项目。 · The project’s name stays on top while its threads scroll under it.<a href="r3-sticky.html" target="_blank">open ↗</a></figcaption></figure>
</div>
<h2>分支和助手 · Forks and helpers</h2>
<figure><div class="sheet" style="aspect-ratio:SHEET_W/SHEET_H"><iframe src="forks.html" title="Forks and helpers" scrolling="no"></iframe></div>
  <figcaption><b>F1–F5</b>同样六种情况，五种画法：今天、树枝、头像叠、版本、折叠条。 · The same six cases drawn five ways: today, branch, avatar stack, variants, summary line.<a href="forks.html" target="_blank">open ↗</a></figcaption></figure>
<script>
// Scale each fixed-size page to its frame.
const fit = () => document.querySelectorAll(".frame iframe, .sheet iframe").forEach((f) => {
  f.style.transform = "scale(" + f.parentElement.clientWidth / f.offsetWidth + ")";
});
addEventListener("resize", fit); fit();
</script>
</body>
</html>
"""


def build_index(w, h):
    s = INDEX.replace("DUCK", gen.DUCK).replace("SHEET_W", str(w)).replace("SHEET_H", str(h))
    open(os.path.join(OUT, "index.html"), "w").write(s)


if __name__ == "__main__":
    import sys
    build_sheet()
    build_index(int(sys.argv[1]) if len(sys.argv) > 1 else 1716, int(sys.argv[2]) if len(sys.argv) > 2 else 1000)
