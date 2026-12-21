"""Writes public/zh/index.html from a built variant's English page: python3 zh.py <out-dir>"""
import json, os, re, sys
HERE = os.path.dirname(os.path.abspath(__file__))
P = os.path.join(sys.argv[1], 'public')
en, zh = (json.load(open(os.path.join(HERE, f + '.json'))) for f in ('en', 'zh'))
s = open(os.path.join(P, 'index.html')).read()
pairs = {}
def walk(a, b):
    if isinstance(a, str): pairs[a] = b
    elif isinstance(a, list): [walk(x, y) for x, y in zip(a, b)]
    else: [walk(a[k], b[k]) for k in a]
walk(en, zh)
for k in ('lang_switch', 'pill_size', 'btn_windows_short', 'nav_github'): pairs.pop(en[k], None)
pairs.pop('{version} for Mac and Windows is out'); pairs.pop(en['get_meta'])
def fix(a, b):
    global s
    assert a in s, a[:60]; s = s.replace(a, b)
# whole strings that sit with markup around them
fix(' for Mac and Windows is out</span>', '</span></span>'.replace('</span></span>', '') + ' ' + zh['badge'].replace('{version} ', '') + '</span>')
fix('</span> · Apple Silicon or Windows x64 · 6 MB · updates itself', '</span>' + zh['get_meta'].replace('{version}', ''))
fix('›_ Ran sh render.sh', '›_ ' + zh['film_ran'])
fix('✓ Done</span>', '✓ ' + zh['film_status']['done'] + '</span>')
fix('12 working <span', zh['film_counter_working'] + ' <span')
fix('12 done ✓', zh['film_counter_done'] + ' ✓')
for a, b in [('Pictures 6', 'pictures'), ('Sound 1', 'sound'), ('Video 1', 'video')]:
    if a in s: s = s.replace(a, zh['kinds'][['Pictures', 'Sound', 'Video'].index(a.split()[0])] + ' ' + a.split()[1])
s = s.replace('>2 comments<', '>2 条<').replace('>Review <b>', '>' + zh['scene_review'] + ' <b>')
# text nodes and attributes, longest first
for a in sorted(pairs, key=len, reverse=True):
    b = pairs[a]
    s = re.sub(r'>(\s*)' + re.escape(a) + r'(\s*)<', lambda m: '>' + m.group(1) + b + m.group(2) + '<', s)
    s = re.sub(r'(content|alt|aria-label)="' + re.escape(a) + '"', lambda m: m.group(1) + '="' + b + '"', s)
s = s.replace('<title>' + en['title'] + '</title>', '<title>' + zh['title'] + '</title>')
s = s.replace('<html lang="en">', '<html lang="zh-Hans">')
s = s.replace('<a class="lang" href="/zh/" hreflang="zh-Hans" lang="zh-Hans">中文</a>', '<a class="lang" href="/" hreflang="en" lang="en">EN</a>')
s = s.replace('https://ruddy-ai.com/"', 'https://ruddy-ai.com/zh/"')
s = s.replace('family=Baloo+2', 'family=ZCOOL+KuaiLe&family=Baloo+2')
s = s.replace('<link rel="stylesheet" href="/film.css">', '<link rel="stylesheet" href="/film.css">\n<style>:root { --display: "Baloo 2", "ZCOOL KuaiLe", "PingFang SC", sans-serif; --body: "Nunito", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", sans-serif; } h1, h2, .btn, .chapter, .tiles li, .ribbon li, figcaption { letter-spacing: 0; } .hero h1 { font-weight: 400; max-width: none; font-size: clamp(38px, 6vw, 68px); } * { font-synthesis: none; } h2, .get-card h2 { font-weight: 400; }</style>')
s = s.replace("font-family: 'Baloo 2', sans-serif; font-weight: 800; font-size: 3.2cqw", "font-family: 'Baloo 2', 'ZCOOL KuaiLe', sans-serif; font-weight: 400; font-size: 3.2cqw")
s = s.replace('/images/shots/team-five.', '/images/shots/team-five-zh.')
os.makedirs(os.path.join(P, 'zh'), exist_ok=True)
open(os.path.join(P, 'zh', 'index.html'), 'w').write(s)
left = [a for a in pairs if re.search(r'>\s*' + re.escape(a) + r'\s*<', s)]
print('zh written; English left in text nodes:', left)
