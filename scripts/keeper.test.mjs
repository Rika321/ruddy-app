// The script that starts an agent's browser (src-tauri/src/browser/keeper.cjs), around a stand-in
// for Playwright's server: what passes through it, and what it changes on the way.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { after, test } from "node:test";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const KEEPER = fileURLToPath(new URL("../src-tauri/src/browser/keeper.cjs", import.meta.url));
const root = realpathSync(mkdtempSync(join(tmpdir(), "ruddy-keeper-")));
/** The keepers started: one a failed test left behind would keep the run from ending. */
const keepers = [];
after(() => {
  keepers.forEach((child) => child.kill());
  rmSync(root, { recursive: true, force: true });
});

// As @playwright/mcp 0.0.86 words them.
const SAVES = "File name to save the console messages to. Relative file names are resolved against the workspace root. If not provided, messages are returned as text.";
const TOOLS = [
  {
    name: "browser_take_screenshot",
    description: "Take a screenshot of the current page.",
    inputSchema: {
      type: "object",
      properties: {
        type: { type: "string", description: "Image format for the screenshot." },
        filename: { type: "string", description: "File name to save the screenshot to. If not specified, the screenshot is saved into the output directory." },
      },
    },
    annotations: { readOnlyHint: true },
  },
  { name: "browser_file_upload", description: "Upload one or multiple files", inputSchema: { type: "object", properties: { paths: { type: "array", description: "The absolute paths." } } } },
  { name: "browser_drop", description: "Drop files", inputSchema: { type: "object", properties: {} } },
  { name: "browser_console_messages", description: "Returns all console messages", inputSchema: { type: "object", properties: { filename: { type: "string", description: SAVES } } } },
  { name: "browser_navigate", description: "Navigate to a URL", inputSchema: { type: "object", properties: { url: { type: "string" } } } },
];

const modules = join(root, "node_modules");
mkdirSync(join(modules, "playwright-core", "lib"), { recursive: true });
writeFileSync(
  join(modules, "playwright-core", "lib", "coreBundle.js"),
  "class Kind { async launch() {} async connect() {} }\nexports.inprocess = { playwright: { chromium: new Kind() } };\n",
);
writeFileSync(
  join(root, "cli.js"),
  `const say = (message) => process.stdout.write(JSON.stringify(message) + "\\n");
let rest = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (text) => {
  rest += text;
  const lines = rest.split("\\n");
  rest = lines.pop();
  for (const line of lines) {
    const { id, method, params } = JSON.parse(line);
    if (method === "tools/list" && params?.broken) say({ jsonrpc: "2.0", id, error: { code: -32603, message: "no list" } });
    else if (method === "tools/list") {
      // A request of the server's own under the same id comes first.
      say({ jsonrpc: "2.0", id, method: "ping" });
      say({ jsonrpc: "2.0", id, result: { tools: ${JSON.stringify(TOOLS)} } });
    } else if (method === "tools/call") say({ jsonrpc: "2.0", id, result: { content: [{ type: "text", text: "called " + params.name }] } });
    else say({ jsonrpc: "2.0", id, result: { heard: method, tools: ${JSON.stringify(TOOLS)} } });
  }
});
process.stdin.on("end", () => process.exit(0));
`,
);

// A second stand-in, whose browser has pages: a step opens one or goes to one, and `test/…` has a page
// go on by itself, closes one, or ends the browser as a crash does, with nobody told of its pages.
const pages = join(root, "pages");
mkdirSync(join(pages, "node_modules", "playwright-core", "lib"), { recursive: true });
writeFileSync(
  join(pages, "node_modules", "playwright-core", "lib", "coreBundle.js"),
  `const { EventEmitter } = require("node:events");
class Page extends EventEmitter {
  constructor() { super(); this.at = "about:blank"; this.shut = false; }
  url() { return this.at; }
  isClosed() { return this.shut; }
  mainFrame() { return this; }
}
class Context extends EventEmitter {
  constructor() { super(); this.all = []; }
  pages() { return this.all.filter((page) => !page.shut); }
  async newPage() { const page = new Page(); this.all.push(page); this.emit("page", page); return page; }
}
class Started extends EventEmitter {
  async newContext() { return new Context(); }
  async close() { this.emit("disconnected"); }
}
class Kind { async launch() { return new Started(); } async connect() {} }
exports.inprocess = { playwright: { chromium: new Kind() } };
`,
);
writeFileSync(
  join(pages, "cli.js"),
  `const { chromium } = require("playwright-core/lib/coreBundle").inprocess.playwright;
const say = (message) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\\n");
let browser = null, context = null, on = null;
async function take({ id, method, params }) {
  if (method === "test/moves") context.pages()[params.page].at = params.to;
  else if (method === "test/shuts") context.pages()[params.page].shut = true;
  else if (method === "test/crashes") { browser.emit("disconnected"); browser = null; }
  else if (method === "test/opens") { browser = await chromium.launch({}); context = await browser.newContext({}); on = await context.newPage(); on.at = params.to; }
  else if (method === "tools/call") {
    const { url, tab } = params.arguments;
    if (!browser) { browser = await chromium.launch({}); context = await browser.newContext({}); on = await context.newPage(); }
    if (tab === "new") on = await context.newPage();
    else if (tab !== undefined) on = context.pages()[tab];
    if (url) on.at = url;
    return say({ id, result: { content: [{ type: "text", text: params.arguments.quiet ? "done" : "### Page\\n- Page URL: " + on.at }] } });
  }
  say({ id, result: {} });
}
let rest = "";
let queue = Promise.resolve();
process.stdin.setEncoding("utf8");
process.stdin.on("data", (text) => {
  rest += text;
  const lines = rest.split("\\n");
  rest = lines.pop();
  for (const line of lines) queue = queue.then(() => take(JSON.parse(line)));
});
process.stdin.on("end", () => process.exit(0));
`,
);

/** A keeper around a stand-in, with a way to ask it and what it tells Ruddy. */
function started(name, cli = join(root, "cli.js")) {
  const out = join(root, "out", name);
  mkdirSync(out, { recursive: true });
  const child = spawn(process.execPath, [KEEPER, out, cli, join(root, "ctl", name)], { stdio: ["pipe", "pipe", "inherit"] });
  keepers.push(child);
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const ended = new Promise((done) => child.on("close", done));
  return {
    out,
    send: (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`),
    next: async () => JSON.parse((await lines.next()).value),
    /** Waits until Ruddy is told of these addresses: the page the agent is on, and the others. */
    async tells(url, tabs = []) {
      let said;
      for (const until = Date.now() + 5000; Date.now() < until; await wait(25)) {
        try {
          said = JSON.parse(readFileSync(join(root, "ctl", name, `${child.pid}.json`), "utf8"));
        } catch {
          continue;
        }
        if (said.url === url && JSON.stringify(said.tabs) === JSON.stringify(tabs)) return said;
      }
      assert.deepEqual({ url: said?.url, tabs: said?.tabs }, { url, tabs });
    },
    async end() {
      child.stdin.end();
      assert.equal(await ended, 0);
    },
  };
}

test("the list of tools says which files the browser may touch, and changes nothing else", async () => {
  const { out, send, next, end } = started("lists");
  // Ids may be words, as well as numbers.
  for (const id of [1, "two"]) {
    send({ id, method: "tools/list", params: {} });
    assert.deepEqual(await next(), { jsonrpc: "2.0", id, method: "ping" });
    const { result } = await next();
    const tool = Object.fromEntries(result.tools.map((tool) => [tool.name, tool]));
    assert.deepEqual(result.tools.map((tool) => tool.name), TOOLS.map((tool) => tool.name));

    const shot = tool.browser_take_screenshot;
    assert.ok(shot.description.startsWith("Take a screenshot of the current page. You get the picture back only without `filename`"), shot.description);
    assert.ok(shot.description.includes(`only be saved in ${out},`) && shot.description.includes("copy one that is to be kept into the project"), shot.description);
    assert.equal(shot.inputSchema.properties.filename.description, "File name to save the screenshot to, in place of getting the picture back.");
    assert.deepEqual([shot.inputSchema.properties.type, shot.annotations], [TOOLS[0].inputSchema.properties.type, TOOLS[0].annotations]);

    assert.equal(tool.browser_file_upload.description, `Upload one or multiple files. Only files in ${out} can be uploaded: copy a file there first.`);
    assert.equal(tool.browser_drop.description, `Drop files. Only files in ${out} can be dropped: copy a file there first.`);
    assert.equal(tool.browser_console_messages.description, "Returns all console messages");
    assert.equal(tool.browser_console_messages.inputSchema.properties.filename.description, SAVES.replace("the workspace root", "the browser's own folder, not the project"));
    assert.deepEqual(tool.browser_navigate, TOOLS[4]);
  }
  await end();
});

test("everything else passes as the server said it", async () => {
  const { send, next, end } = started("passes");
  // Another answer that has tools in it is not the list.
  send({ id: 1, method: "initialize" });
  assert.deepEqual(await next(), { jsonrpc: "2.0", id: 1, result: { heard: "initialize", tools: TOOLS } });
  // A refused list stays refused, and its id is free for a step.
  send({ id: 2, method: "tools/list", params: { broken: true } });
  assert.deepEqual(await next(), { jsonrpc: "2.0", id: 2, error: { code: -32603, message: "no list" } });
  send({ id: 2, method: "tools/call", params: { name: "browser_snapshot", arguments: {} } });
  assert.deepEqual(await next(), { jsonrpc: "2.0", id: 2, result: { content: [{ type: "text", text: "called browser_snapshot" }] } });
  // One given up is no longer waited for.
  send({ id: 3, method: "notifications/cancelled", params: { requestId: 9 } });
  assert.equal((await next()).result.heard, "notifications/cancelled");
  await end();
});

/** A keeper whose browser has pages. `step` is one of the agent's; `does` is what happens with none. Each waits for its answer. */
function withPages(name) {
  const keeper = started(name, join(pages, "cli.js"));
  let id = 0;
  return {
    ...keeper,
    async step(given) {
      keeper.send({ id: ++id, method: "tools/call", params: { name: "browser_navigate", arguments: given } });
      assert.equal((await keeper.next()).id, id);
    },
    async does(what, params = {}) {
      keeper.send({ id: ++id, method: `test/${what}`, params });
      assert.equal((await keeper.next()).id, id);
    },
  };
}

test("Ruddy is told the page's address as it is now, not as the last step left it", async () => {
  const { tells, step, does, end } = withPages("moves");
  assert.equal((await tells(null)).open, false);
  await step({ url: "http://localhost:5173/scores" });
  assert.equal((await tells("http://localhost:5173/scores")).open, true);
  // The page goes on by itself, twice, with no step in between.
  await does("moves", { page: 0, to: "http://localhost:5173/scores?sort=top" });
  await tells("http://localhost:5173/scores?sort=top");
  await does("moves", { page: 0, to: "http://localhost:5173/players#3" });
  await tells("http://localhost:5173/players#3");
  // An answer that names no page does not take it back to the last one that did.
  await step({ quiet: true });
  await tells("http://localhost:5173/players#3");
  await end();
});

test("the other pages are listed, each once, and only those that open elsewhere", async () => {
  const { tells, step, does, end } = withPages("tabs");
  await step({ url: "http://localhost:5173/" });
  await step({ tab: "new", url: "https://vite.dev/config" });
  await tells("https://vite.dev/config", ["http://localhost:5173/"]);
  await step({ tab: "new", url: "http://localhost:5173/scores" });
  await step({ tab: "new", url: "data:text/html,<h1>Here</h1>" });
  await step({ tab: "new", url: "about:blank" });
  await step({ tab: "new", url: "file:///project/report.html" });
  await step({ tab: 0 });
  await tells("http://localhost:5173/", ["https://vite.dev/config", "http://localhost:5173/scores", "file:///project/report.html"]);
  // Two at one address are one, and one at the agent's own address is none.
  await does("moves", { page: 2, to: "https://vite.dev/config" });
  await does("moves", { page: 5, to: "http://localhost:5173/" });
  await tells("http://localhost:5173/", ["https://vite.dev/config"]);
  // It stays the agent's page though another has come to be at the address its last step named.
  await does("moves", { page: 0, to: "http://localhost:5173/new" });
  await step({ quiet: true });
  await tells("http://localhost:5173/new", ["http://localhost:5173/", "https://vite.dev/config"]);
  // The agent's page is closed: another one is where it is now.
  await does("shuts", { page: 0 });
  await tells("http://localhost:5173/", ["https://vite.dev/config"]);
  for (let at = 0; at < 30; at++) await step({ tab: "new", url: `http://localhost:${6000 + at}/` });
  const many = ["https://vite.dev/config", "http://localhost:5173/", ...Array.from({ length: 29 }, (_, at) => `http://localhost:${6000 + at}/`)];
  const { tabs } = await tells("http://localhost:6029/", many.slice(0, 20));
  assert.equal(tabs.length, 20);
  await end();
});

test("a page written out in its address is told by its kind only", async () => {
  const { tells, step, end } = withPages("inline");
  await step({ url: `data:text/html,${"a".repeat(3_000_000)}` });
  const { url } = await tells(`data:text/html,${"a".repeat(49)}`);
  assert.equal(url.length, 64);
  await step({ url: `blob:http://localhost:5173/${"b".repeat(200)}` });
  assert.equal((await tells(`blob:http://localhost:5173/${"b".repeat(37)}`)).url.length, 64);
  // An address that can be opened is never cut: cut, it would open another page.
  const long = `http://localhost:5173/?q=${"c".repeat(9000)}`;
  await step({ url: long });
  await tells(long);
  await end();
});

test("a browser that ended takes its page along", async () => {
  const { tells, step, does, end } = withPages("crash");
  await step({ url: "http://localhost:5173/old" });
  await step({ tab: "new", url: "http://localhost:5173/older" });
  await does("crashes");
  assert.deepEqual((({ open, tabs }) => ({ open, tabs }))(await tells("http://localhost:5173/older")), { open: false, tabs: [] });
  // The next one is at its own page before any step has said so, though the old page never said it was closed.
  await does("opens", { to: "http://localhost:5173/new" });
  assert.equal((await tells("http://localhost:5173/new")).open, true);
  await end();
});
