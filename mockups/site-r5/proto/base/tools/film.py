"""
The how-it-works film's timeline: writes public/film.css.

    python3 tools/film.py

The film is one 21-second loop. Times below are written on the old 16-second
clock and moved by S(): everything from 8 s on comes 5 s later, to make room
for the "Lead" cut (one duck, twelve workers at once), whose times are raw. Every element that changes over time gets its
own keyframes here, written in seconds (t) and turned into percentages, so
retiming a moment means changing a number below and running this again.
film.js seeks and pauses these animations with getAnimations().
"""
T = 21.0
CUT_AT, CUT = 8.0, 5.0
def S(t):
    return t if t < CUT_AT else t + CUT
def p(t, raw=False):
    if t >= T:
        return "100%"
    v = round((t if raw else S(t)) / T * 100, 3)
    return ("%g" % v) + "%"
EASE = "animation-timing-function: cubic-bezier(.2,.8,.2,1);"
out = []
def kf(name, stops, dur=T, extra="", raw=False):
    lines = ["@keyframes %s {" % name]
    for t, css in stops:
        lines.append("%s { %s }" % (p(t, raw) if dur == T else t, css))
    lines.append("}")
    out.append(" ".join(lines))
    out.append(".%s { animation: %s %ss linear infinite; %s}" % (name, name, ("%g" % dur), extra))
def show(name, t_in, t_out=15.0, hid="opacity: 0; transform: translateY(0.8cqw);", vis="opacity: 1; transform: none;", fade=0.4, raw=False):
    stops = [(0, hid), (t_in, hid + " " + EASE), (t_in + fade, vis), (t_out, vis), (min(t_out + 0.2, T), hid), (T, hid)]
    kf(name, stops, raw=raw)
POP_H = "opacity: 0; transform: scale(.6);"
POP_V = "opacity: 1; transform: scale(1);"
# composer
kf("rf-type", [(0, "width: 0ch;"), (0.4, "width: 0ch; animation-timing-function: steps(38, end);"), (2.5, "width: 38ch;"), (2.85, "width: 38ch;"), (2.9, "width: 0ch;"), (T, "width: 0ch;")])
kf("rf-ph", [(0, "opacity: 1;"), (0.35, "opacity: 1;"), (0.4, "opacity: 0;"), (2.9, "opacity: 0;"), (3.0, "opacity: 1;"), (T, "opacity: 1;")])
kf("rf-send", [(0, "background: #f6e4b8; transform: scale(1);"), (2.55, "background: #f6e4b8; transform: scale(1);"), (2.7, "background: #e9b949; transform: scale(1.18);"), (2.9, "background: #e9b949; transform: scale(.9);"), (3.1, "background: #f6e4b8; transform: scale(1);"), (T, "background: #f6e4b8; transform: scale(1);")])
# thread
show("rf-u", 2.9)
show("rf-r1", 3.9)
show("rf-c1", 4.3, hid="opacity: 0; transform: translateX(-2cqw);")
show("rf-c2", 4.9, hid="opacity: 0; transform: translateX(-2cqw);")
show("rf-c3", 5.5, hid="opacity: 0; transform: translateX(-2cqw);")
show("rf-r2", 12.2)
# statuses
FADE = dict(hid="opacity: 0;", vis="opacity: 1;", fade=0.2)
show("rf-s1a", 4.3, 10.5, **FADE); show("rf-s1b", 10.5, **FADE)
show("rf-s2a", 4.9, 8.9, **FADE); show("rf-s2b", 8.9, **FADE)
show("rf-s3a", 5.5, 8.0, **FADE); show("rf-s3b", 8.0, 9.8, **FADE); show("rf-s3c", 9.8, 11.9, **FADE); show("rf-s3d", 11.9, **FADE)
show("rf-ap", 8.0, 9.8, **FADE); show("rf-ran", 9.8, **FADE)
kf("rf-thumbs", [(0, "width: 0cqw;"), (6.4, "width: 0cqw; animation-timing-function: steps(6, end);"), (8.8, "width: 21.2cqw;"), (15.0, "width: 21.2cqw;"), (15.2, "width: 0cqw;"), (T, "width: 0cqw;")])
# cursor and the Allow button
kf("rf-cur", [(0, "opacity: 0; transform: translate(6cqw, 8cqw);"), (8.3, "opacity: 0; transform: translate(6cqw, 8cqw);"), (8.5, "opacity: 1; transform: translate(6cqw, 8cqw); animation-timing-function: cubic-bezier(.3,.7,.2,1);"), (9.3, "opacity: 1; transform: translate(-0.3cqw, -0.2cqw);"), (9.45, "opacity: 1; transform: translate(0, 0);"), (9.55, "opacity: 1; transform: translate(0, 0) scale(.82);"), (9.75, "opacity: 1; transform: translate(0, 0) scale(1);"), (10.3, "opacity: 1; transform: translate(0, 0);"), (10.6, "opacity: 0; transform: translate(2cqw, 2cqw);"), (T, "opacity: 0; transform: translate(6cqw, 8cqw);")])
kf("rf-allow", [(0, "background: #e9b949; transform: scale(1);"), (9.5, "background: #e9b949; transform: scale(1);"), (9.6, "background: #d9a32c; transform: scale(.92);"), (9.8, "background: #e9b949; transform: scale(1);"), (T, "background: #e9b949; transform: scale(1);")])
# pond (the backdrop is public/images/art/pond.webp, drawn by Codex)
for i, t in enumerate([4.3, 4.9, 5.5], 1):
    kf("rf-dl%d" % i, [(0, "transform: translateX(34cqw);"), (t, "transform: translateX(34cqw); animation-timing-function: cubic-bezier(.25,.8,.3,1);"), (t + 1.4, "transform: translateX(0);"), (15.0, "transform: translateX(0);"), (15.05, "transform: translateX(34cqw);"), (T, "transform: translateX(34cqw);")])
for i, t in enumerate([12.6, 12.85, 13.1], 1):
    show("rf-sp%d" % i, t, 14.0, hid=POP_H, vis=POP_V, fade=0.3)
show("rf-poster", 12.4, 13.9, hid="opacity: 0; transform: translateY(2cqw) scale(.85) rotate(-4deg);", vis="opacity: 1; transform: rotate(-2deg);", fade=0.5)
# captions, chapters, end card
for name, a, b in [("rf-k1", 0.2, 3.8), ("rf-k2", 4.0, 7.8), ("rf-k3", 8.0, 11.8), ("rf-k4", 12.0, 13.9)]:
    show(name, a, b, hid="opacity: 0; transform: translateY(-1cqw) scale(.9);", vis="opacity: 1; transform: none;", fade=0.3)
# the Lead cut, 8 to 13 s (raw times): the pond fills the stage, the director
# duck in the middle, twelve worker cards pop in, dashed lines flow out to them,
# each fills its bar and ticks; a counter goes from 12 working to 12 done.
kf("rf-many", [(0, "opacity: 0; visibility: hidden; transform: scale(1.08);"), (7.95, "opacity: 0; visibility: visible; transform: scale(1.08); " + EASE), (8.45, "opacity: 1; visibility: visible; transform: scale(1);"), (12.7, "opacity: 1; visibility: visible; transform: scale(1);"), (13.0, "opacity: 0; visibility: visible; transform: scale(1);"), (13.05, "opacity: 0; visibility: hidden;"), (T, "opacity: 0; visibility: hidden;")], raw=True)
show("rf-k5", 8.25, 12.6, hid="opacity: 0; transform: translateY(-1cqw) scale(.9);", vis="opacity: 1; transform: none;", fade=0.3, raw=True)
show("rf-lead", 8.2, 12.75, hid="opacity: 0; transform: translateY(3cqw) scale(.7);", vis="opacity: 1; transform: none;", fade=0.5, raw=True)
DONE = [9.9, 10.6, 10.2, 11.4, 10.9, 11.8, 10.4, 11.1, 10.8, 12.0, 11.6, 12.2]
for i in range(12):
    t = 8.5 + i * 0.13
    show("rf-w%d" % i, t, 12.75, hid=POP_H, vis=POP_V, fade=0.3, raw=True)
    show("rf-ln%d" % i, t - 0.05, 12.75, hid="opacity: 0;", vis="opacity: 1;", fade=0.25, raw=True)
    d = DONE[i]
    kf("rf-pg%d" % i, [(0, "width: 0%;"), (t + 0.3, "width: 6%; animation-timing-function: cubic-bezier(.4,.1,.6,.9);"), (d, "width: 100%;"), (T, "width: 100%;")], raw=True)
    show("rf-wa%d" % i, t, d, hid="opacity: 0;", vis="opacity: 1;", fade=0.2, raw=True)
    show("rf-wb%d" % i, d, 12.75, hid="opacity: 0; transform: scale(.5);", vis="opacity: 1; transform: none;", fade=0.2, raw=True)
show("rf-cnt-a", 8.6, 12.2, hid="opacity: 0;", vis="opacity: 1;", fade=0.2, raw=True)
show("rf-cnt-b", 12.2, 12.75, hid="opacity: 0; transform: scale(.7);", vis="opacity: 1; transform: none;", fade=0.2, raw=True)
for i, t in enumerate([12.25, 12.4, 12.55], 1):
    show("rf-msp%d" % i, t, 12.75, hid=POP_H, vis=POP_V, fade=0.25, raw=True)
kf("rf-end", [(0, "opacity: 0; visibility: hidden;"), (13.95, "opacity: 0; visibility: visible; " + EASE), (14.45, "opacity: 1; visibility: visible;"), (15.6, "opacity: 1; visibility: visible;"), (15.95, "opacity: 0; visibility: visible;"), (T, "opacity: 0; visibility: hidden;")])
for i, (a, b) in enumerate([(0, 4), (4, 8), (8, 13), (13, 17), (17, 21)], 1):
    kf("rf-bar%d" % i, [(0, "width: 0%;"), (a, "width: 0%;"), (b, "width: 100%;"), (T, "width: 100%;")], raw=True)
# loops that are not the 16 s film
kf("rf-bob", [("0%", "transform: translateY(0) rotate(-2deg);"), ("50%", "transform: translateY(-0.6cqw) rotate(2deg);"), ("100%", "transform: translateY(0) rotate(-2deg);")], dur=3.2, extra="animation-timing-function: ease-in-out; ")
kf("rf-wave", [("0%", "transform: translateX(-0.8cqw);"), ("50%", "transform: translateX(0.8cqw);"), ("100%", "transform: translateX(-0.8cqw);")], dur=4, extra="animation-timing-function: ease-in-out; ")
kf("rf-flow", [("0%", "stroke-dashoffset: 0;"), ("100%", "stroke-dashoffset: -2.4;")], dur=0.6, extra="animation-timing-function: linear; ")
kf("rf-dots", [("0%", "opacity: .35;"), ("50%", "opacity: 1;"), ("100%", "opacity: .35;")], dur=1, extra="")
out.append("@keyframes rf-ping { 0% { transform: scale(1); opacity: .65; } 100% { transform: scale(2.8); opacity: 0; } }")
out.append(".rf-live { position: relative; display: inline-block; flex: none; width: 0.9cqw; height: 0.9cqw; border-radius: 50%; background: #48905d; } .rf-live::after { content: ''; position: absolute; inset: 0; border-radius: 50%; background: #48905d; animation: rf-ping 1.1s ease-out infinite; }")
out.append("@keyframes rf-stripes { to { background-position: 1.42cqw 0; } }")
out.append(".rf-stripes { height: 100%; background-image: repeating-linear-gradient(-45deg, rgba(255,255,255,.38) 0 0.5cqw, transparent 0.5cqw 1cqw); background-size: 1.42cqw 100%; animation: rf-stripes .8s linear infinite; }")
out.append(".rf-b2 { animation-delay: -0.8s; } .rf-b3 { animation-delay: -1.6s; } .rf-b4 { animation-delay: -2.4s; }")
out.append(".rf-btn { cursor: pointer; transition: transform .15s ease; }")
out[-1] += " .rf-btn:hover { transform: translateY(-2px); }"
css = "\n".join(out)
assert "}}" not in css and "{{" not in css


import os
path = os.path.join(os.path.dirname(__file__), "..", "public", "film.css")
with open(path, "w") as f:
    f.write("/* Generated by tools/film.py: edit the timeline there, not here. */\n")
    f.write(css + "\n")
print("wrote", os.path.normpath(path), len(css), "chars")
