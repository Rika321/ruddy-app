# Draws an outline and a tag on the agents control and the mic in each shot (shots/ -> marked/).
import json, os, sys
from PIL import Image, ImageDraw, ImageFont
boxes = json.load(open(sys.argv[1]))
os.makedirs('marked', exist_ok=True)
font = ImageFont.truetype('/System/Library/Fonts/Supplemental/Arial Rounded Bold.ttf', 13)
COL = {'agents': (74, 120, 214), 'mic': (224, 96, 63)}
NAME = {'agents': 'Agents', 'mic': 'Mic'}
TOP = 36
for key, b in boxes.items():
    im = Image.open(f'shots/{key}.png').convert('RGB')
    bg = (29, 24, 18) if '-dark-' in key else (255, 250, 240)
    out = Image.new('RGB', (im.width, im.height + TOP), bg)
    out.paste(im, (0, TOP))
    d = ImageDraw.Draw(out)
    tags = []
    for part in ('agents', 'mic'):
        r = b.get(part)
        if not r: continue
        x, y, w, h = [n / 2 for n in r]
        y += TOP
        c = COL[part]
        d.rounded_rectangle((x - 3, y - 3, x + w + 3, y + h + 3), radius=int(h + 6) // 2, outline=c, width=3)
        label = NAME[part]
        tw = d.textlength(label, font=font)
        cx = x + w / 2
        tx = min(max(cx - tw / 2 - 8, 2), out.width - tw - 18)
        tags.append((tx, label, c, cx, y - 3))
    # keep tags from overlapping
    tags.sort()
    for i in range(1, len(tags)):
        px = tags[i - 1][0] + d.textlength(tags[i - 1][1], font=font) + 24
        if tags[i][0] < px: tags[i] = (px,) + tags[i][1:]
    for tx, label, c, cx, ty in tags:
        tw = d.textlength(label, font=font)
        d.line((cx, 26, cx, ty), fill=c, width=2)
        d.rounded_rectangle((tx, 4, tx + tw + 16, 26), radius=11, fill=c)
        d.text((tx + 8, 8), label, font=font, fill='white')
    out.save(f'marked/{key}.png')
print(len(boxes))
