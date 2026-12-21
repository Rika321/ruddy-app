"""Rebuild both team-agy.pngs with Python 3 and Pillow.

The two docs/images diagrams provide the original artwork and localized
lettering. The hat and arch come from the sibling ruddy-website checkout.
The only new type is set with ruddy-app's installed Baloo 2 dependency.
"""
from pathlib import Path
from math import radians, tan
from xml.etree import ElementTree
import re

from PIL import Image, ImageDraw, ImageFont, ImageOps

OUT = Path(__file__).resolve().parent
APP = OUT.parents[1]
ASSETS = APP.parent / "ruddy-website/public/images"
FONT = APP / "node_modules/@fontsource/baloo-2/files/baloo-2-latin-800-normal.woff"
INK = (51, 38, 26, 255)
CREAM = (254, 248, 232, 254)
AA = 8
LANES = dict(you=164, ruddy=544, agy=924, codex=1376, claude=1776)


def header(im, src, lanes):
    for who, old in [('you', 240), ('ruddy', 750), ('codex', 1260), ('claude', 1750)]:
        half = 160 if who == 'claude' else 100
        im.paste(src.crop((old-half, 48, old+half, 252)), (lanes[who]-half, 48))

    x = lanes['agy']
    duck = Image.open(ASSETS / 'art/duckling-agy.webp').convert('RGBA')
    duck = duck.resize((136, 138), Image.Resampling.LANCZOS)
    im.alpha_composite(duck, (x-68, 49))

    # The pixel arch is a set of horizontal rectangles on a 9 x 7 grid.
    path = ElementTree.parse(ASSETS / 'agents/agy.svg').getroot()[0]
    rects = re.findall(r'M(\d+) (\d+)h(\d+)v(\d+)h-\d+z', path.attrib['d'])
    assert len(rects) == 6
    font = ImageFont.truetype(str(FONT), 46*AA)
    length = round(font.getlength('Antigravity') / AA)
    left = x - (length+48)//2
    for rect in rects:
        i, j, w, h = map(int, rect)
        a, b = left + i*4, 210 + j*4
        im.paste(path.attrib['fill'], (a, b, a+4*w, b+4*h))
    label = Image.new('L', ((length+8)*AA, 56*AA))
    ImageDraw.Draw(label).text((4*AA, 40*AA), 'Antigravity', fill=255, font=font, anchor='ls')
    mask = label.resize((length+8, 56), Image.Resampling.BOX)
    im.paste(INK, (left+44, 196), mask)


def arrow(im, src, a, b, y, dashed):
    """A six-pixel stroke with quadratic half-waves and rounded dash ends."""
    width = abs(b-a)-36
    count = round(width/96)
    mask = Image.new('L', ((width+8)*AA, 36*AA))
    pen = ImageDraw.Draw(mask)

    def at(u):
        section, t = divmod(u*count/width, 1)
        offset = (-1 if section % 2 == 0 else 1) * 20*t*(1-t)
        return (round((u+4)*AA), round((18+offset)*AA))

    for i in range(0, width-24, 30 if dashed else width):
        stop = min(width-22, i+16) if dashed else width-22
        points = [at(j/2) for j in range(2*i, 2*stop+1)]
        top = [(p, q-3*AA) for p,q in points]
        bottom = [(p, q+3*AA-1) for p,q in reversed(points)]
        pen.polygon(top+bottom, 255)
        for p, q in (points[0], points[-1]):
            pen.ellipse((p-3*AA, q-3*AA, p+3*AA-1, q+3*AA-1), fill=255)

    mask = mask.resize((width+8, 36), Image.Resampling.BOX)
    tip = src.crop((704, 326, 734, 362))
    if count % 2 == 0:
        tip = ImageOps.flip(tip)
    if a > b:
        mask, tip = ImageOps.mirror(mask), ImageOps.mirror(tip)
    im.paste(INK, (min(a,b)+14, y-18), mask)
    im.paste(tip, (b-46 if a<b else b+16, y-18))
    im.paste(src.crop((228, 332, 252, 356)), (a-12, y-12))


def cutout(art, dx, dy, radius, tilt):
    # Keep only the tile between the two intersections with the shaft.
    # This leaves the new wave visible right up to the tilted border.
    mask = Image.new('L', art.size, 255)
    for j in range(-10, 10):
        shift = round(-tan(radians(tilt))*(j+.5))
        l, r = dx+shift-radius, dx+shift+radius
        mask.paste(0, (0, dy+j, l, dy+j+1))
        mask.paste(0, (r, dy+j, art.width, dy+j+1))
    return art, dx, dy, mask


def tile(src, x, y, radius=50, tilt=-4, badge=False):
    """Lift a whole tilted tile, removing the old wave at its two edges."""
    height = {50:52, 70:56, 124:57}[radius]
    top = 61 if badge else height
    right = 68 if badge else radius+3
    art = src.crop((x-radius-3, y-top, x+right, y+height))
    # The red question badge and camera share one scanline in the source.
    if y == 904:
        art.paste(CREAM, (53, 103, art.width, 104))
    if y == 1016:
        art.paste(CREAM, (0, 0, 53, 1))
    return cutout(art, radius+3, top, radius, tilt)


def script(src, zh, written):
    """Match the other hand-pixelled items on a 24 x 24 grid."""
    paper = '#fffcf2'
    shadow = '#f9e3ab'
    blue = '#8cb8de'
    gold = '#e9b74b'
    pix = Image.new('RGBA', (24, 24))
    d = ImageDraw.Draw(pix)

    # A folded screenplay page. Each row gives the inclusive x extents.
    left = 3 if written else 1
    for j in range(1, 23):
        right = left+min(16, 10+j)
        d.line((left, j, right, j), fill=INK)
        if 1 < j < 22:
            d.line((left+1, j, right-1, j), fill=paper)
    d.rectangle((left+1, 20, left+15, 21), fill=shadow)
    d.rectangle((left+14, 7, left+15, 21), fill=shadow)
    for j in range(2, 7):
        d.line((left+11, j, left+9+j, j), fill=blue)
        d.point((left+10+j, j), fill=INK)
    d.line((left+11, 1, left+11, 6), fill=INK)
    d.line((left+11, 6, left+16, 6), fill=INK)
    if written:
        for a, j, b in [(3, 9, 13), (3, 11, 11),
                        (6, 14, 10), (4, 16, 13), (4, 18, 10)]:
            d.line((left+a, j, left+b, j), fill=INK)
        d.rectangle((left+3, 4, left+8, 5), fill='#ae4324')
    else:
        # A sharpened gold pencil with a pink eraser.
        for j in [6, 10, 14]:
            d.line((left+3, j, left+(7 if j==14 else 8), j), fill=blue)
        pencil = [
            '           ###  ',
            '          ##pp# ',
            '         #ssppp#',
            '        ##gsspp#',
            '       ##gggs## ',
            '      ##gggg##  ',
            '     ##gggg##   ',
            '    ##gggg##    ',
            '   ##gggg##     ',
            '  ##gggg##      ',
            ' ##gggg##       ',
            ' #wwgg##        ',
            ' #www##         ',
            ' ##w##          ',
            '####            ',
            '##              ',
        ]
        colors = {'#': INK, 'p': '#f4c8af', 's': blue, 'g': gold, 'w': paper}
        for j, row in enumerate(pencil):
            for i, k in enumerate(row):
                if k != ' ':
                    d.point((i+8, j+4), fill=colors[k])

    art = Image.new('RGB', (112*AA, 112*AA), CREAM[:3])
    ImageDraw.Draw(art).rounded_rectangle((6*AA, 6*AA, 106*AA-1, 106*AA-1),
                                         28*AA, outline=INK, width=4*AA)
    icon = pix.resize((72*AA, 72*AA), Image.Resampling.NEAREST)
    art.paste(icon, (20*AA, 20*AA), icon)
    art = art.rotate(-4 if written else 4, fillcolor=CREAM[:3])
    art = art.resize((112, 112), Image.Resampling.BOX).convert('RGBA')
    if written:
        tick = 1607 if zh else 1624
        badge = src.crop((tick-21, 730, tick+21, 772))
        mask = Image.new('L', (42*AA, 42*AA))
        ImageDraw.Draw(mask).ellipse((AA//2, AA//2, 42*AA-AA//2, 42*AA-AA//2), fill=255)
        ext = Image.new('RGBA', (124, 117), CREAM)
        ext.paste(art, (0, 5))
        ext.paste(badge, (82, 0), mask.resize(badge.size, Image.Resampling.BOX))
        return cutout(ext, 56, 61, 50, 4)
    return cutout(art, 56, 56, 50, -4)


def render(zh, lanes=LANES):
    locale = 'zh-CN' if zh else ''
    src = Image.open(APP / 'docs/images' / locale / 'team.png').convert('RGBA')
    im = src.copy()
    im.paste(CREAM, (110, 42, 1920, 1442))
    header(im, src, lanes)
    # The same dotted lifeline as the reference, repeated every 18 pixels.
    dot = src.crop((236, 272, 244, 290))
    for x in lanes.values():
        for y in range(272, 1430, 18):
            im.paste(dot, (x-4, y))

    chips = {}
    for word, y, w in [('spawn', 568, 114), ('report', 792, 128),
                       ('asks', 1016, 98), ('allow', 1128, 114)]:
        if zh:
            w = 92
        x = 1447 if word == 'report' and not zh else 1448
        chips[word] = src.crop((x-w//2, y-22, x+w//2, y+22))

    short = 11 if zh else 0
    long = 17 if zh else 0
    items = {
        'start': tile(src, 496, 344),
        'brief': script(src, zh, False),
        'script': script(src, zh, True),
        'design': tile(src, 1071-short, 456, tilt=4),
        'storyboard': tile(src, 1077-long, 680, radius=124, tilt=4),
        'music': tile(src, 1571-short, 568),
        'score': tile(src, 1577-long, 792, tilt=4, badge=True),
        'movie': tile(src, 1571-short, 904),
        'terminal': tile(src, 1563-(3 if zh else 0), 1016, tilt=4, badge=True),
        'permission': tile(src, 1571-short, 1128),
        'preview': tile(src, 1577-long, 1240, radius=70),
        'finish': tile(src, 496, 1352, radius=70),
    }
    ruddy = lanes['ruddy']

    def step(y, who, action, item):
        peer = lanes[who]
        a, b = (ruddy, peer) if action in ('spawn','allow','finish') else (peer, ruddy)
        arrow(im, src, a, b, y, action == 'report')
        middle = (peer+max(x for x in lanes.values() if x<peer))//2 if peer>ruddy else (peer+ruddy)//2
        art, dx, dy, mask = items[item]
        center = middle
        if action in chips:
            chip = chips[action]
            # Center each chip and tile in the gap immediately left of the agent.
            radius = 124 if item == 'storyboard' else 70 if item == 'preview' else 50
            center += chip.width//2 + 8
            im.paste(chip, (middle-radius-8-chip.width//2, y-22))
        assert all(not (center-dx <= x < center-dx+art.width) for x in lanes.values())
        im.paste(art, (center-dx, y-dy), mask)

    step(326, 'you', 'start', 'start')
    step(407, 'agy', 'spawn', 'brief')
    step(488, 'codex', 'spawn', 'design')
    step(569, 'claude', 'spawn', 'music')
    step(650, 'agy', 'report', 'script')
    step(731, 'codex', 'report', 'storyboard')
    step(812, 'claude', 'report', 'score')
    step(924, 'claude', 'spawn', 'movie')
    step(1036, 'claude', 'asks', 'terminal')
    step(1148, 'claude', 'allow', 'permission')
    step(1260, 'claude', 'report', 'preview')
    step(1356, 'you', 'finish', 'finish')
    for x, y, r, offset in [(322, 1306, 23, -126), (360, 1404, 13, -96), (652, 1384, 17, 120)]:
        sparkle = src.crop((x-r, y-r, x+r, y+r))
        im.paste(sparkle, ((ruddy+lanes['you'])//2+offset-r, y+4-r))
    return im


if __name__ == '__main__':
    for folder in ('', 'zh-CN'):
        (OUT / folder).mkdir(exist_ok=True)
        render(bool(folder)).save(OUT / folder / 'team-agy.png', optimize=True)
