# ruddy-ai.com

The landing page for [Ruddy](https://github.com/Rika321/ruddy-app). Plain static files, no build.

```bash
npm run dev      # http://127.0.0.1:4790
npm run film     # after changing the film's timing in tools/film.py
npm run images   # after new screenshots in ruddy-app/docs/images
npm run art      # after new picture sheets from Codex in art/ (needs Pillow, numpy)
npm run deploy   # Cloudflare Workers (static assets), see wrangler.jsonc
```

- `public/index.html`: the page. Every Download button points to
  `releases/latest/download/ruddy_aarch64.dmg` on GitHub, the name each release also
  uploads its DMG under. `public/version.js` puts the latest release's tag in the
  version labels; the HTML carries the one current at deploy.
- `public/film.css`: the how-it-works film's 16-second timeline, made by `tools/film.py`.
  `public/film.js` plays it when it is on screen, pauses it, and seeks from the chapter buttons.
- `art/`: Codex's picture sheets (pixel art: icons, ducks, storyboard frames, pond, hero).
  `tools/art.py` cuts them into `public/images/art/*.webp`.
- `public/images/shots/`: the teams diagram from the app's `docs/images`, as AVIF with PNG fallback.
