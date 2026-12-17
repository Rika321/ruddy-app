#!/usr/bin/env python3
"""Three scroll treatments on the S1 sidebar: r1-scrollbar, r2-edges, r3-sticky."""
import os
import gen

# Every window starts part-way down so the treatment shows; scrolling works as usual.
START = """<script>
const body = document.querySelector(".side-body");
const edges = () => {
  body.classList.toggle("up", body.scrollTop > 2);
  body.classList.toggle("down", body.scrollTop + body.clientHeight < body.scrollHeight - 2);
};
body.addEventListener("scroll", edges);
body.scrollTop = 150; edges();
</script>"""

# R1: a thin scrollbar in the ink colours, there only while the pointer is over the list.
R1 = """
.side{position:relative}
.side-body{scrollbar-width:none}
.side-body::-webkit-scrollbar{display:none}
.thumb{position:absolute;right:2px;width:6px;border-radius:999px;background:var(--line-soft);opacity:0;transition:opacity .2s,background-color .15s;pointer-events:none}
.side.show .thumb{opacity:1}
.side.near .thumb{background:var(--line)}
"""

# R1 draws its own thumb, so it looks the same in WKWebView, Chrome and Safari.
THUMB = """<script>
const side = document.querySelector(".side");
const list = side.querySelector(".side-body");
const thumb = document.createElement("div");
thumb.className = "thumb";
side.appendChild(thumb);
let hide;
const place = () => {
  const h = Math.max(28, list.clientHeight * list.clientHeight / list.scrollHeight);
  const y = (list.clientHeight - h) * list.scrollTop / (list.scrollHeight - list.clientHeight);
  thumb.style.height = h + "px";
  thumb.style.top = list.offsetTop + y + "px";
};
const show = () => { side.classList.add("show"); clearTimeout(hide); };
list.addEventListener("scroll", () => { place(); show(); if (!list.matches(":hover")) hide = setTimeout(() => side.classList.remove("show"), 900); });
list.addEventListener("mouseenter", show);
list.addEventListener("mouseleave", () => { hide = setTimeout(() => side.classList.remove("show"), 300); });
list.addEventListener("mousemove", (e) => side.classList.toggle("near", list.getBoundingClientRect().right - e.clientX < 14));
place(); show();
</script>"""

# R2: no scrollbar; a 2px line under New thread when rows are above, and over the foot when rows are below.
R2 = """
.side-body{scrollbar-width:none;border-top:2px solid transparent;border-bottom:2px solid transparent;transition:border-color .15s}
.side-body::-webkit-scrollbar{display:none}
.side-body.up{border-top-color:var(--line-soft)}
.side-body.down{border-bottom-color:var(--line-soft)}
"""

# R3: each project's name stays at the top while its threads scroll under it.
R3 = """
.side-body{padding-top:0}
.side-head{position:sticky;top:0;z-index:3;background:var(--page);padding-top:10px;min-height:44px}
.side-sec-line{position:sticky;top:44px;z-index:2;background:var(--page)}
.side-sec-line:hover{background:color-mix(in srgb,var(--text) 6%,var(--page))}
"""

WINDOWS = [
    ("r1-scrollbar.html", R1, "R1 墨线滚动条 Ink scrollbar",
     "A thin scrollbar in the sidebar's own colours, shown while the pointer is over the list (drawn by the page; shown from the start until the pointer leaves)."),
    ("r2-edges.html", R2, "R2 边线 Edge lines",
     "No scrollbar; a 2px line appears under New thread when rows are above, and over the foot when rows are below."),
    ("r3-sticky.html", R3, "R3 项目名停住 Sticky names",
     "The project's name stays at the top while its threads scroll under it."),
]

for name, css, title, note in WINDOWS:
    opt = {"file": name, "names": True, "time": 1, "dots": "dot", "foot": "faces"}
    body = f'<div class="win">\n{gen.column(opt)}\n{gen.CARD}\n</div>\n{START}'
    if name.startswith("r1"):
        body += "\n" + THUMB
    if name.startswith("r3"):
        body = body.replace("body.scrollTop = 150;", "body.scrollTop = 250;")
    html = gen.page("Ruddy sidebar · " + title, gen.BASE_CSS + gen.S1_CSS + css + gen.WIN_CSS, body, note + " Based on S1.")
    open(os.path.join(gen.OUT, name), "w").write(html)
