// The script that starts an agent's browser (src-tauri/src/browser/keeper.cjs), around a stand-in
// for Playwright's server: what passes through it, and what it changes on the way.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const KEEPER = fileURLToPath(new URL("../src-tauri/src/browser/keeper.cjs", import.meta.url));
const root = realpathSync(mkdtempSync(join(tmpdir(), "ruddy-keeper-")));
after(() => rmSync(root, { recursive: true, force: true }));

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

/** A keeper around the stand-in, with a way to ask it. */
function started(name) {
  const out = join(root, "out", name);
  mkdirSync(out, { recursive: true });
  const child = spawn(process.execPath, [KEEPER, out, join(root, "cli.js"), join(root, "ctl", name)], { stdio: ["pipe", "pipe", "inherit"] });
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const ended = new Promise((done) => child.on("close", done));
  return {
    out,
    send: (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`),
    next: async () => JSON.parse((await lines.next()).value),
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
