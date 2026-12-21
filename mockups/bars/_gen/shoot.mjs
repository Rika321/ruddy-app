// node mockups/bars/_gen/shoot.mjs  (PW = path of playwright-core, the app's vite on PORT)
import { createRequire } from "module";
import { LIGHTS, V } from "./variants.mjs";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PW);
const PORT = process.env.PORT ?? "1561";
const OUT = new URL("../img/", import.meta.url).pathname;
const b = await chromium.launch({ channel: "chrome", headless: true });
for (const [k, css] of Object.entries(V)) {
  for (const scheme of ["light", "dark"]) {
    const p = await b.newPage({ viewport: { width: 1600, height: 920 }, colorScheme: scheme, deviceScaleFactor: 2 });
    await p.goto(`http://localhost:${PORT}/`);
    await p.waitForTimeout(1000);
    await p.click(".side-thread:has-text('Duck Dash: first playable')");
    await p.waitForTimeout(1000);
    await p.evaluate(() => document.documentElement.setAttribute("data-lights", "on"));
    await p.addStyleTag({ content: LIGHTS + css });
    await p.mouse.move(800, 500);
    await p.waitForTimeout(400);
    await p.screenshot({ path: `${OUT}${k}-${scheme}.png` });
    await p.close();
  }
}
await b.close();
