// PW=<playwright-core> PORT=<vite> node mockups/edges/_gen/shoot.mjs [variant…]
import { createRequire } from "module";
import { EDGES } from "./variants.mjs";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PW);
const PORT = process.env.PORT ?? "1497";
const OUT = new URL("../img/", import.meta.url).pathname;
const only = process.argv.slice(2);

const W = 1400, H = 860;
const b = await chromium.launch({ channel: "chrome", headless: true });

async function open(scheme) {
  const p = await b.newPage({ viewport: { width: W, height: H }, colorScheme: scheme, deviceScaleFactor: 2 });
  await p.goto(`http://localhost:${PORT}/`);
  await p.waitForTimeout(1000);
  await p.click(".side-thread:has-text('Per-project resume window')");
  await p.waitForTimeout(1200);
  await p.click(".rv-sub .gl-switch button:nth-child(2)");
  await p.waitForTimeout(600);
  return p;
}

for (const [k, css] of Object.entries(EDGES)) {
  if (only.length && !only.includes(k)) continue;
  for (const scheme of ["light", "dark"]) {
    const p = await open(scheme);
    if (css) await p.addStyleTag({ content: css });
    // Something past each edge: the projects scrolled a little, the chat up from its end,
    // Review where the first file's head is being pushed off, as in the user's screenshot.
    await p.evaluate(() => {
      document.querySelector(".side-body").scrollTop = 116;
      const chat = document.querySelector(".conversation .scroll");
      chat.scrollTop = chat.scrollHeight - chat.clientHeight - 40;
      document.querySelector(".rv-scroll").scrollTop = 372;
    });
    await p.mouse.move(700, 845);
    await p.waitForTimeout(400);
    const shot = (name, clip) => p.screenshot({ path: `${OUT}${k}-${scheme}-${name}.jpg`, type: "jpeg", quality: 88, clip });
    await shot("window");
    const side = await p.$eval(".side-new", (e) => e.getBoundingClientRect().toJSON());
    const rv = await p.$eval(".review", (e) => e.getBoundingClientRect().toJSON());
    const head = await p.$eval(".card-head", (e) => e.getBoundingClientRect().toJSON());
    await shot("side", { x: 0, y: side.top - 6, width: 272, height: 216 });
    await shot("chat", { x: head.left, y: head.top, width: Math.min(560, head.width), height: 230 });
    await shot("rvtop", { x: rv.left, y: rv.top, width: rv.width, height: 300 });
    await shot("rvfoot", { x: rv.left, y: rv.bottom - 230, width: rv.width, height: 230 });
    // A head held at the top in the middle of its file: the edge must leave its name sharp.
    await p.evaluate(() => { document.querySelector(".rv-scroll").scrollTop = 560; });
    await p.waitForTimeout(250);
    await shot("rvstuck", { x: rv.left, y: rv.top, width: rv.width, height: 300 });
    await p.close();
  }
}
await b.close();
