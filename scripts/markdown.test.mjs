// An agent's text through the real Markdown component, with every step it uses.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

let server;
let Markdown;

before(async () => {
  // `configFile: false`: the app's own config asks for the port a running `tauri dev` holds.
  server = await createServer({
    configFile: false,
    logLevel: "error",
    appType: "custom",
    server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true },
  });
  ({ Markdown } = await server.ssrLoadModule("/src/components/Markdown.tsx"));
});
after(() => server?.close());

const html = (text, fresh) => renderToStaticMarkup(createElement(Markdown, { text, fresh }));
const breaks = (out) => out.match(/<br\/>/g)?.length ?? 0;

test("every way to write <br> is a line break, in a table's cell and in text", () => {
  const cell = html("| a | b |\n| --- | --- |\n| 一<br>二<br/>三<br />四<BR>五 | x |");
  assert.match(cell, /<td class="short">一<br\/>二<br\/>三<br\/>四<br\/>五<\/td>/);
  assert.match(html("one<br>two **three<Br />four**"), /one<br\/>two <strong>three<br\/>four<\/strong>/);
});

test("<br> in code stays as written", () => {
  const out = html("Use `<br>` here.\n\n```\na<br>b\n```\n\n| a |\n| --- |\n| `<br/>` |");
  assert.equal(breaks(out), 0);
  assert.match(out, /<code>&lt;br&gt;<\/code>/);
  assert.match(out, /a&lt;br&gt;b/);
  assert.match(out, /<code>&lt;br\/&gt;<\/code>/);
});

test("other raw HTML, and <br> with anything in it, is still shown as text", () => {
  const out = html('a <b onclick="x()">b</b> <img src=x onerror=y> <br onclick="x()"> c\n\n<script>alert(1)</script>\n\n<div>a<br>b</div>');
  assert.doesNotMatch(out, /<(b|img|script|br)\b/);
  assert.match(out, /&lt;script&gt;alert\(1\)&lt;\/script&gt;/);
  assert.match(out, /&lt;div&gt;a&lt;br&gt;b&lt;\/div&gt;/);
});

test("a <br> at a line's end is one break, and two are two", () => {
  assert.equal(breaks(html("one<br>\ntwo")), 1);
  assert.equal(breaks(html("one<br><br>\ntwo")), 2);
  assert.equal(breaks(html("one<br>two\nthree")), 2);
});

test("a <br> on a line of its own keeps the words under it", () => {
  assert.match(html("<br>\ntwo<br>three"), /<br\/>two<br\/>three/);
  assert.equal(breaks(html("one\n\n<br><br />\n\ntwo")), 2);
  assert.match(html("<br>\ntwo <b>x</b>"), /<br\/>two &lt;b&gt;x&lt;\/b&gt;/);
});

test("paths on both sides of a <br> are each a path of their own", () => {
  const steps = html("| a |\n| --- |\n| `src/lib/a.ts`<br>`src/lib/b.ts` |");
  assert.match(steps, /<code>src\/lib\/a\.ts<\/code>.*<br\/>.*<code>src\/lib\/b\.ts<\/code>/);
  assert.match(html("/Users/me/a.md<br>/Users/me/b.md"), /a\.md(<\/a>)?<br\/>/);
});

test("what stands around a <br> settles, and the break stays", () => {
  const text = "| a |\n| --- |\n| `one`<br>`two` |";
  const out = html(text, [{ from: 0, to: text.length, at: 5 }]);
  assert.match(out, /<span class="settle" data-at="5"><code>one<\/code><\/span><br\/><span class="settle" data-at="5"><code>two<\/code><\/span>/);
});

test("a table's short cells keep to one line; long ones and their alignment are left", () => {
  const out = html("| 模块 | n |\n| --- | ---: |\n| 侧边栏状态 | 12 |\n| 切换项目后不会更新 | `collapsedProjectIds` |");
  assert.match(out, /<td class="short">侧边栏状态<\/td>/);
  assert.match(out, /<td style="text-align:right" class="short">12<\/td>/);
  assert.match(out, /<td>切换项目后不会更新<\/td>/);
  assert.match(out, /<td style="text-align:right"><code>/);
});
