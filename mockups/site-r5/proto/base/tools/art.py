"""
Cuts Codex's picture sheets in art/ into the site's pictures in public/images/art/.

    python3 tools/art.py          (npm run art)

Needs Pillow and numpy. Each sheet is a grid drawn by Codex's image generation:
  icons.png   4x2  -> icon-cli, -plug, -puzzle, -feather (hero pills),
                      icon-ask, -team, -approve, -done (film chapters)
  ducks.png   3x2  -> duck, duckling-orange/-charcoal/-blue/-mint, duck-director
  frames.png  3x2  -> frame-1 .. frame-6 (the film's storyboard and poster)
  pond.png         -> pond (the film's backdrop, cut to 16:9)
  hero.png         -> hero (the duck leading the ducklings)
  made-for.png 4x2 -> for-movies, -games, -design, -drawing, -music, -stories, -3d, -more
                      (the hero's "made for" tiles)
  made-for-2.png 4x2 -> for-apps, -websites, -podcasts, -comics, -slides, -research, -photos, -lessons
Each cell is trimmed to its picture (a white background turns transparent where it
touches the cell's edge), sized for twice its largest display size, saved as WebP.
"""
import sys, pathlib
from collections import deque
import numpy as np
from PIL import Image

site = pathlib.Path(__file__).resolve().parent.parent
src, out = site / "art", site / "public" / "images" / "art"
out.mkdir(parents=True, exist_ok=True)

def key_out(im, tol=28):
    """Transparent where a near-background colour connects to the border."""
    im = im.convert("RGBA")
    a = np.array(im)
    if (a[..., 3] < 250).mean() > 0.05:          # already transparent
        return im
    rgb = a[..., :3].astype(int)
    h, w = rgb.shape[:2]
    border = np.concatenate([rgb[0], rgb[-1], rgb[:, 0], rgb[:, -1]])
    bg = np.median(border, axis=0)
    near = (np.abs(rgb - bg).max(axis=2) <= tol)
    seen = np.zeros((h, w), bool)
    q = deque()
    for x in range(w):
        for y in (0, h - 1):
            if near[y, x] and not seen[y, x]: seen[y, x] = True; q.append((y, x))
    for y in range(h):
        for x in (0, w - 1):
            if near[y, x] and not seen[y, x]: seen[y, x] = True; q.append((y, x))
    while q:
        y, x = q.popleft()
        for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            ny, nx = y + dy, x + dx
            if 0 <= ny < h and 0 <= nx < w and near[ny, nx] and not seen[ny, nx]:
                seen[ny, nx] = True; q.append((ny, nx))
    a[..., 3] = np.where(seen, 0, a[..., 3])
    return Image.fromarray(a)

def trim(im, pad=0.03):
    bbox = im.getchannel("A").point(lambda v: 255 if v > 24 else 0).getbbox()
    if not bbox: return im
    x0, y0, x1, y1 = bbox
    p = int(max(x1 - x0, y1 - y0) * pad)
    return im.crop((max(0, x0 - p), max(0, y0 - p), min(im.width, x1 + p), min(im.height, y1 + p)))

def fit(im, longest):
    s = longest / max(im.size)
    return im.resize((max(1, round(im.width * s)), max(1, round(im.height * s))), Image.LANCZOS) if s < 1 else im

def cells(im, cols, rows):
    w, h = im.width / cols, im.height / rows
    for r in range(rows):
        for c in range(cols):
            yield im.crop((round(c * w), round(r * h), round((c + 1) * w), round((r + 1) * h)))

def panel(cell):
    """The storyboard panel inside a cell: the box inside the gutter colour."""
    rgba = cell.convert("RGBA")
    flat = Image.new("RGB", rgba.size, (255, 248, 232)); flat.paste(rgba, mask=rgba.getchannel("A"))
    cell = flat
    a = np.array(cell).astype(int)
    border = np.concatenate([a[0], a[-1], a[:, 0], a[:, -1]])
    bg = np.median(border, axis=0)
    diff = np.abs(a - bg).max(axis=2) > 40
    rows = np.where(diff.mean(axis=1) > 0.5)[0]
    cols = np.where(diff.mean(axis=0) > 0.5)[0]
    if len(rows) < 2 or len(cols) < 2:
        return cell.convert("RGB")
    return cell.convert("RGB").crop((cols[0], rows[0], cols[-1] + 1, rows[-1] + 1))

def save(im, name, quality=90):
    im.save(out / f"{name}.webp", "WEBP", quality=quality, alpha_quality=100, method=6)
    print(f"{name}.webp: {im.width}x{im.height}, {(out / f'{name}.webp').stat().st_size // 1024} KB")

f = src / "icons.png"
if f.exists():
    names = ["cli", "plug", "puzzle", "feather", "ask", "team", "approve", "done"]
    for n, c in zip(names, cells(Image.open(f), 4, 2)):
        save(fit(trim(key_out(c)), 96), f"icon-{n}")
f = src / "ducks.png"
if f.exists():
    names = ["duck", "duckling-orange", "duckling-charcoal", "duckling-blue", "duckling-mint", "duck-director"]
    for n, c in zip(names, cells(Image.open(f), 3, 2)):
        save(fit(trim(key_out(c)), {"duck": 360, "duck-director": 440}.get(n, 160)), n)
f = src / "frames.png"
if f.exists():
    for i, c in enumerate(cells(Image.open(f), 3, 2), 1):
        save(fit(panel(c), 560), f"frame-{i}", 86)
f = src / "pond.png"
if f.exists():
    im = Image.open(f).convert("RGB")
    h = round(im.width * 9 / 16)
    top = max(0, min(im.height - h, round((im.height - h) * 0.3)))
    save(fit(im.crop((0, top, im.width, top + h)), 1600), "pond", 86)
f = src / "made-for.png"
if f.exists():
    names = ["movies", "games", "design", "drawing", "music", "stories", "3d", "more"]
    for n, c in zip(names, cells(Image.open(f), 4, 2)):
        save(fit(trim(key_out(c)), 128), f"for-{n}")
f = src / "hero.png"
if f.exists():
    save(fit(trim(key_out(Image.open(f))), 1200), "hero")
f = src / "made-for-2.png"
if f.exists():
    for c, n in zip(cells(Image.open(f), 4, 2), ["apps", "websites", "podcasts", "comics", "slides", "research", "photos", "lessons"]):
        save(fit(trim(key_out(c)), 128), f"for-{n}")
