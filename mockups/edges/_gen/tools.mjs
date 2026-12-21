// The Review tools pill (wrap, side by side, fold all, wide) in three new looks.
// PW=<playwright-core> PORT=<vite> node mockups/edges/_gen/tools.mjs [variant…]
import { createRequire } from "module";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PW);
const PORT = process.env.PORT ?? "1497";
const OUT = new URL("../img/", import.meta.url).pathname;
const only = process.argv.slice(2);

// Arrows that meet at a bar (fold) or leave it (unfold): today's two chevrons read as an ×.
const FOLD = `<path d="M4.6 12h14.8" stroke-width="2.5"/><path d="m8.2 3.4 3 3.1q.8.8 1.6 0l3-3.1M8.2 20.6l3-3.1q.8-.8 1.6 0l3 3.1" stroke-width="2.5"/>`;
const svg = (inner) => `<svg class="i small" viewBox="0 0 24 24" aria-hidden="true">${inner}</svg>`;
const SLIDERS = `<path d="M2.8 7h18.4M2.8 17h18.4"/><circle class="f" cx="15.9" cy="7" r="3.4" stroke-width="2.3"/><circle class="f" cx="8.1" cy="17" r="3.4" stroke-width="2.3"/>`;
const CHECK = `<path d="M3.5 12.1 8 17q1 1.1 2 0L20.5 6.4" stroke-width="3.15"/>`;
const DOWN = `<path d="m5 8.8 6 6q1 1 2 0l6-6" stroke-width="2.7"/>`;

// The files row as the user's own Review shows it: no Media | Code switch, "24 files"-style chip, totals.
const PLAIN = `
.rv-sub.code > .gl-switch{display:none!important}
.rv-sub.code .rv-extra > .rv-counts{display:flex!important}
`;

export const TOOLS = {
  today: { css: "" },

  // A · Two groups: one quiet pill with a rim; the two switches, a divider, the two actions.
  a: {
    css: `
.rv-sub .rv-tools{background:var(--surface);border:2px solid var(--line-soft);padding:2px 3px;gap:2px}
.rv-sub .rv-tools .mini{width:30px;height:28px}
.rv-sub .rv-tools .mini[aria-pressed="true"]{background:var(--active);color:var(--text)}
.rv-sub .rv-tools .t-sep{flex:none;width:2px;height:16px;margin:0 3px;border-radius:2px;background:var(--line-soft)}
.rv-sub .rv-chip{background:var(--surface);border-color:var(--line-soft)}
`,
    dom: "a",
  },

  // B · Sticker keys: each button its own soft tile; a pressed one sinks in, mustard.
  b: {
    css: `
.rv-sub .rv-tools{background:transparent;padding:0;gap:6px}
.rv-sub .rv-tools .mini{width:32px;height:32px;border-radius:11px;background:var(--surface);border:2px solid var(--line-soft);box-shadow:0 2px 0 var(--line-soft);color:var(--text-2)}
.rv-sub .rv-tools .mini.hov{border-color:var(--line);color:var(--text);transform:translateY(-1px);box-shadow:0 3px 0 var(--line-soft)}
.rv-sub .rv-tools .mini[aria-pressed="true"]{background:var(--primary);border-color:#c99a2e;box-shadow:0 0 0 #0000;transform:translateY(2px);color:#33271b}
`,
    dom: "b",
  },

  // C · Two buttons: View holds wrap, side by side and fold all; wide stays one click.
  c: {
    css: `
.rv-sub .rv-tools{background:transparent;padding:0;gap:4px}
.rv-sub .rv-tools .t-view{display:inline-flex;align-items:center;gap:5px;height:32px;padding:0 8px 0 10px;border-radius:999px;background:var(--active);border:2px solid transparent;color:var(--text);font:600 13px Inter,system-ui,sans-serif}
.rv-sub .rv-tools .t-view.open{border-color:var(--line)}
.rv-sub .rv-tools .t-view .i:last-child{width:14px;height:14px}
.rv-sub .rv-tools .mini{width:32px;height:32px;border-radius:999px;background:var(--active)}
.review .t-menu{position:absolute;z-index:30;width:212px;padding:5px;background:var(--surface);border:2px solid var(--line);border-radius:14px;box-shadow:0 10px 24px rgba(60,40,10,.14)}
.review .t-menu button{display:flex;align-items:center;gap:10px;width:100%;min-height:36px;padding:0 10px;border:0;border-radius:9px;background:transparent;color:var(--text);font:500 14px Inter,system-ui,sans-serif;text-align:left}
.review .t-menu button.hov{background:var(--active)}
.review .t-menu button .tick{margin-left:auto;color:var(--good-text, #4f7a3c)}
.review .t-menu button .i{color:var(--text-2)}
.review .t-menu hr{height:2px;margin:4px 6px;border:0;background:var(--line-soft)}
`,
    dom: "c",
  },
};

const b = await chromium.launch({ channel: "chrome", headless: true });
for (const [k, v] of Object.entries(TOOLS)) {
  if (only.length && !only.includes(k)) continue;
  for (const scheme of ["light", "dark"]) {
    const p = await b.newPage({ viewport: { width: 1500, height: 860 }, colorScheme: scheme, deviceScaleFactor: 2 });
    await p.goto(`http://localhost:${PORT}/`);
    await p.evaluate(() => localStorage.setItem("ruddy:review-width", "560"));
    await p.reload();
    await p.waitForTimeout(1000);
    await p.click(".side-thread:has-text('Per-project resume window')");
    await p.waitForTimeout(1200);
    await p.click(".rv-sub .gl-switch button:nth-child(2)");
    await p.waitForTimeout(600);
    await p.addStyleTag({ content: PLAIN + v.css });
    await p.evaluate(
      ({ dom, FOLD, SLIDERS, CHECK, DOWN }) => {
        const svg = (inner) => `<svg class="i small" viewBox="0 0 24 24" aria-hidden="true">${inner}</svg>`;
        // The chip as it reads without the Media | Code switch.
        const chip = document.querySelector(".rv-sub .rv-chip");
        const icons = chip.querySelectorAll("svg");
        chip.replaceChildren(icons[0], document.createTextNode("4"), Object.assign(document.createElement("span"), { className: "rv-chip-word", textContent: " files" }), icons[1]);
        const tools = document.querySelector(".rv-sub .rv-tools");
        const [wrap, split, fold, wide] = tools.querySelectorAll("button");
        if (dom === "a" || dom === "b") fold.innerHTML = svg(FOLD);
        if (dom === "a") wrap.parentNode.insertBefore(Object.assign(document.createElement("span"), { className: "t-sep" }), fold);
        if (dom === "c") {
          const view = document.createElement("button");
          view.className = "t-view";
          view.innerHTML = svg(SLIDERS) + "View" + svg(DOWN);
          tools.replaceChildren(view, wide);
          const menu = document.createElement("div");
          menu.className = "t-menu";
          menu.innerHTML =
            `<button>${wrap.innerHTML}Wrap lines<span class="tick">${svg(CHECK)}</span></button>` +
            `<button class="hov">${split.innerHTML}Side by side</button><hr>` +
            `<button>${svg(FOLD)}Fold all</button>`;
          menu.hidden = true;
          document.querySelector(".review").append(menu);
        }
      },
      { dom: v.dom, FOLD, SLIDERS, CHECK, DOWN },
    );
    await p.mouse.move(700, 845);
    await p.waitForTimeout(300);
    const row = await p.$eval(".rv-sub.code", (e) => e.getBoundingClientRect().toJSON());
    const rv = await p.$eval(".review", (e) => e.getBoundingClientRect().toJSON());
    await p.screenshot({ path: `${OUT}tools-${k}-${scheme}.png`, clip: { x: rv.left, y: row.top - 8, width: rv.width, height: row.height + 16 } });
    // The pill alone, from the files chip's end to the pane's edge, shown large on the page.
    const pill = await p.$eval(".rv-sub .rv-tools", (e) => e.getBoundingClientRect().toJSON());
    await p.screenshot({ path: `${OUT}tools-${k}-${scheme}-pill.png`, clip: { x: pill.right - 190, y: row.top + 2, width: 204, height: row.height - 4 } });
    if (v.dom === "b") {
      await p.$eval(".rv-sub .rv-tools button:nth-child(3)", (e) => e.classList.add("hov"));
      await p.screenshot({ path: `${OUT}tools-${k}-${scheme}-hover.png`, clip: { x: rv.left, y: row.top - 8, width: rv.width, height: row.height + 16 } });
    }
    if (v.dom === "c") {
      await p.evaluate(() => {
        const view = document.querySelector(".t-view");
        view.classList.add("open");
        const menu = document.querySelector(".t-menu");
        menu.hidden = false;
        const r = view.getBoundingClientRect(), pane = document.querySelector(".review").getBoundingClientRect();
        menu.style.top = `${r.bottom - pane.top + 6}px`;
        menu.style.right = `${pane.right - document.querySelector(".rv-sub .rv-tools").getBoundingClientRect().right}px`;
      });
      await p.waitForTimeout(150);
      await p.screenshot({ path: `${OUT}tools-${k}-${scheme}-menu.png`, clip: { x: rv.left, y: row.top - 8, width: rv.width, height: row.height + 170 } });
    }
    await p.close();
  }
}
await b.close();
