"""Round 5 variants of ruddy-ai.com: python3 r5.py <A|B|C> <out-dir>
Copies base/ to out-dir and writes the variant's sections into public/index.html."""
import os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
V, OUT = sys.argv[1], sys.argv[2]
if os.path.exists(OUT): shutil.rmtree(OUT)
shutil.copytree(os.path.join(HERE, 'base'), OUT)
P = os.path.join(OUT, 'public')
css = open(os.path.join(P, 'styles.css')).read() + '\n' + open(os.path.join(HERE, 'scenes.css')).read()
open(os.path.join(P, 'styles.css'), 'w').write(css)
s = open(os.path.join(P, 'index.html')).read()
def rep(a, b):
    global s
    assert s.count(a) == 1, (a[:70], s.count(a)); s = s.replace(a, b)
ART = '/images/art/'
USES = [('Movies','movies'),('Games','games'),('Design','design'),('Music','music'),('3D','3d'),('Stories','stories'),('Apps','apps'),('Websites','websites'),
        ('Podcasts','podcasts'),('Comics','comics'),('Slides','slides'),('Research','research'),('Photos','photos'),('Lessons','lessons'),('Sketches','drawing'),('And more','more')]
tile = lambda n, f: '<li><img src="%sfor-%s.webp" alt=""><span>%s</span></li>' % (ART, f, n)
KINDS = [('Pictures','photos'),('Sound','music'),('Video','movies'),('Writing','stories')]
kinds = '<div class="kinds">' + ''.join('<span class="scene-chip"><img src="%sfor-%s.webp" alt="">%s</span>' % (ART, f, n) for n, f in KINDS) + '</div>'
PEN = '<svg width="14" height="14" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 20l4-1 11-11-3-3L5 16z" fill="#fffdf7" stroke="#33271b" stroke-width="2.4" stroke-linejoin="round"></path></svg>'
PLAY = '<svg width="14" height="14" viewBox="0 0 24 24" aria-hidden="true"><path d="M7 4v16l13-8z" fill="#33271b"></path></svg>'
import random; random.seed(5)
wave = '<span class="g-wave" aria-hidden="true">' + ''.join('<i style="height: %d%%"></i>' % h for h in [random.choice([20,35,55,80,100,70,40,25]) for _ in range(40)]) + '</span>'
SEND = '<svg width="20" height="20" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 19V5M6 11l6-6 6 6" fill="none" stroke="#33271b" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"></path></svg>'
BUBBLE = '<svg width="26" height="22" viewBox="0 0 26 22" aria-hidden="true"><path d="M4 2h18a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H11l-5 4v-4H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2z" fill="#fffdf7" stroke="#33271b" stroke-width="2" stroke-linejoin="round"></path><path d="M8 7h10M8 11h6" stroke="#c4452b" stroke-width="2" stroke-linecap="round"></path></svg>'
def gallery(n=6):
    cards = ''.join('<div class="g-card"><span class="badge-new">%s</span><img src="%sframe-%d.webp" alt=""></div>' % (PEN, ART, i) for i in range(1, n + 1))
    return ('<div class="scene" role="img" aria-label="Every picture, sound and video an agent made, in one gallery">'
            '<div class="g-grid">%s</div><div class="g-sound"><span class="g-play">%s</span>%s</div></div>') % (cards, PLAY, wave)
def areas():
    return ('<div class="scene" role="img" aria-label="Drag over any part of a picture to comment on it, then send all comments at once">'
            '<div class="a-pic"><img src="%sframe-4.webp" alt="">'
            '<div class="a-box" style="left: 37%%; top: 6%%; width: 57%%; height: 52%%"><span class="a-num">1</span><span class="a-bub" style="right: -10px; bottom: -16px">%s</span></div>'
            '<div class="a-box" style="left: 6%%; top: 62%%; width: 22%%; height: 34%%"><span class="a-num">2</span><span class="a-bub" style="right: -24px; top: -8px">%s</span></div>'
            '<span class="a-go">%s<b>2</b></span></div></div>') % (ART, BUBBLE, BUBBLE, SEND)
def ask():
    opts = [('frame-1', True), ('frame-6', False), ('frame-2', False)]
    o = ''.join('<span class="q-pick%s"><img src="%s%s.webp" alt="">%s</span>' % (' on' if on else '', ART, f, '<span class="tick">✓</span>' if on else '') for f, on in opts)
    return ('<div class="scene" role="img" aria-label="When an agent asks you something, you answer on a card with a tap">'
            '<div class="q-body"><div class="q-who"><img src="%sduckling-orange.webp" alt=""><span class="q-bubble">?</span></div>'
            '<div class="q-picks">%s</div><span class="q-send">%s</span></div></div>') % (ART, o, SEND)
def swipe():
    return ('<div class="scene" role="img" aria-label="Drag across a changed picture to see it before and after">'
            '<div class="s-swipe"><img src="%sframe-3.webp" alt=""><img class="before" src="%sframe-3.webp" alt=""><span class="s-handle"></span></div></div>') % (ART, ART)

# every variant: a language switch in the header
rep('<a class="link" href="https://github.com/Rika321/ruddy-app">GitHub</a>', '<a class="link" href="https://github.com/Rika321/ruddy-app">GitHub</a>\n<a class="lang" href="/zh/" hreflang="zh-Hans" lang="zh-Hans">中文</a>')
HERO_TILES = s[s.index('<ul class="tiles" aria-label="Made for">'):s.index('</ul>', s.index('<ul class="tiles"')) + 5]
AGENTS = '<section class="wrap agents"'
if V == 'A':
    s = s.replace(HERO_TILES, '<ul class="tiles" aria-label="Made for">' + ''.join(tile(n, f) for n, f in USES[:8]) + '</ul>')
    rep(AGENTS, '<section class="wrap"><div class="see"><span class="pill">New</span><h2>See every take</h2>%s%s</div></section>\n\n%s' % (kinds, gallery(), AGENTS))
elif V == 'B':
    items = ''.join('<li><img src="%sfor-%s.webp" alt="">%s</li>' % (ART, f, n) for n, f in USES)
    hidden = ''.join('<li aria-hidden="true"><img src="%sfor-%s.webp" alt="">%s</li>' % (ART, f, n) for n, f in USES)
    s = s.replace(HERO_TILES, '<div class="ribbon" aria-label="Made for"><ul>%s%s</ul></div>' % (items, hidden))
    rep(AGENTS, ('<section class="wrap newpond"><h2>New in the pond</h2><div class="cards">'
                 '<figure>%s<figcaption>Every take in a gallery</figcaption></figure>'
                 '<figure>%s<figcaption>Comment on any spot</figcaption></figure>'
                 '<figure>%s<figcaption>Questions as cards</figcaption></figure></div></section>\n\n%s') % (gallery(), areas(), ask(), AGENTS))
elif V == 'C':
    s = s.replace(HERO_TILES, '')
    rep(AGENTS, ('<section class="wrap makers"><h2>Made for makers</h2><ul class="tiles" aria-label="Made for">%s</ul></section>\n\n'
                 '<section class="wrap"><div class="side"><div class="side-text"><span class="pill">New</span><h2>Every take, side by side</h2>%s</div>'
                 '<div class="side-art">%s%s</div></div></section>\n\n%s') % (''.join(tile(n, f) for n, f in USES), kinds, swipe(), areas(), AGENTS))
open(os.path.join(P, 'index.html'), 'w').write(s)
subprocess.run([sys.executable, os.path.join(HERE, 'zh.py'), OUT], check=True)
print('wrote', V, OUT)
