import { createRequire } from "module";
import { V } from "./variants.mjs";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PW);
const only = process.argv.slice(2);
const b = await chromium.launch({ channel: "chrome", headless: true });
for (const [k, css] of Object.entries(V)) {
  if (only.length && !only.includes(k)) continue;
  for (const scheme of ["light", "dark"]) {
    const p = await b.newPage({ viewport: { width: 1400, height: 860 }, colorScheme: scheme, deviceScaleFactor: 2 });
    await p.goto("http://localhost:1497/");
    await p.waitForTimeout(1000);
    await p.click(".side-thread:has-text('Duck Dash: first playable')");
    await p.waitForTimeout(1000);
    if (css) await p.addStyleTag({ content: css });
    await p.mouse.move(700, 500);
    await p.waitForTimeout(300);
    await p.screenshot({ path: `shots/${k}-${scheme}.png` });
    const r0 = await p.$eval(".review", e => { const b = e.getBoundingClientRect(); return { x: b.left }; });
    await p.screenshot({ path: `shots/${k}-${scheme}-idle.png`, clip: { x: r0.x - 260, y: 0, width: 520, height: 860 } });
    await p.$eval(".review > .resize", e => e.classList.add("hov"));
    await p.addStyleTag({ content: ".resize.hov::after{transition:none!important}" });
    await p.waitForTimeout(200);
    const r = await p.$eval(".review", e => { const b = e.getBoundingClientRect(); return { x: b.left, y: b.top }; });
    await p.screenshot({ path: `shots/${k}-${scheme}-seam.png`, clip: { x: r.x - 260, y: 0, width: 520, height: 860 } });
    await p.close();
  }
}
await b.close();
