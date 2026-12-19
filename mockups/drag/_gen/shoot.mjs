// node mockups/drag/_gen/shoot.mjs  (PW = path of playwright-core, the app's vite on PORT)
// Scrollbars are shown as in the real window (Playwright hides them by default).
import { createRequire } from "module";
import { LIGHTS, V } from "./variants.mjs";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PW);
const PORT = process.env.PORT ?? "1561";
const OUT = new URL("../img/", import.meta.url).pathname;
const CURSOR = `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="18" viewBox="0 0 24 18"><g stroke="#fff" stroke-width="3" stroke-linejoin="round"><path d="M12 1v16M2 9l4-4v8zM22 9l-4-4v8z" fill="#fff"/></g><g stroke="#000" stroke-width="1.5" stroke-linejoin="round"><path d="M12 2v14" /><path d="M3 9l3.2-3.2v6.4z M21 9l-3.2-3.2v6.4z M6 9h3 M15 9h3" fill="#000"/></g></svg>`;
const b = await chromium.launch({ channel: "chrome", headless: true, ignoreDefaultArgs: ["--hide-scrollbars"] });
const report = {};
for (const [k, css] of Object.entries(V)) {
  for (const scheme of ["light", "dark"]) {
    const p = await b.newPage({ viewport: { width: 1600, height: 920 }, colorScheme: scheme, deviceScaleFactor: 2 });
    await p.goto(`http://localhost:${PORT}/`);
    await p.waitForTimeout(1000);
    await p.click(".side-thread:has-text('Duck Dash: first playable')");
    await p.waitForTimeout(1000);
    await p.evaluate(() => document.documentElement.setAttribute("data-lights", "on"));
    await p.addStyleTag({ content: LIGHTS + css + `#fake-cursor{position:fixed;z-index:100;pointer-events:none;width:24px;height:18px}` });
    await p.mouse.move(700, 700);
    await p.waitForTimeout(500);
    // Gaps: each side's cards and the chat card's rims.
    const m = await p.evaluate(() => {
      const r = (s) => document.querySelector(s)?.getBoundingClientRect();
      const sec = r(".side-sec"), nt = r(".new-thread"), card = r(".card"), rv = r(".card > .review"), body = r(".side-body");
      const chatRight = rv.left - 10; // the chat card's painted rim ends where the gap begins (seam.css)
      return { cardsEnd: Math.round(sec.right), newThreadEnd: Math.round(nt.right), chatStart: Math.round(card.left), leftGap: Math.round(card.left - sec.right), rightGap: Math.round(rv.left - chatRight), strip: document.querySelector(".side-body").offsetWidth - document.querySelector(".side-body").clientWidth, rightEdge: Math.round(1600 - rv.right) };
    });
    report[`${k}-${scheme}`] = m;
    await p.screenshot({ path: `${OUT}${k}-${scheme}.png` });
    // Each handle under the pointer, then held, cropped round its gap.
    for (const side of ["left", "right"]) {
      const h = await p.evaluate((side) => {
        const el = document.querySelector(side === "left" ? ".sidebar > .resize" : ".card > .review > .resize");
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      }, side);
      const cx = Math.round(h.x), py = 520;
      const clip = { x: cx - 80, y: 330, width: 160, height: 280 };
      await p.screenshot({ path: `${OUT}${k}-${scheme}-${side}-rest.png`, clip });
      await p.mouse.move(cx, py);
      await p.evaluate(({ x, y, svg }) => {
        let c = document.getElementById("fake-cursor");
        if (!c) { c = document.createElement("div"); c.id = "fake-cursor"; document.body.appendChild(c); }
        c.innerHTML = svg; c.style.left = `${x - 12}px`; c.style.top = `${y - 9}px`;
      }, { x: cx, y: py, svg: CURSOR });
      await p.waitForTimeout(600);
      await p.screenshot({ path: `${OUT}${k}-${scheme}-${side}-hover.png`, clip });
      await p.mouse.down();
      await p.waitForTimeout(300);
      await p.screenshot({ path: `${OUT}${k}-${scheme}-${side}-drag.png`, clip });
      await p.keyboard.press("Escape");
      await p.mouse.up();
      await p.evaluate(() => document.getElementById("fake-cursor")?.remove());
      await p.mouse.move(700, 700);
      await p.waitForTimeout(400);
    }
    await p.close();
  }
}
console.log(JSON.stringify(report, null, 1));
await b.close();
