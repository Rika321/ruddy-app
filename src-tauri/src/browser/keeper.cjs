// Starts one run's browser server (`@playwright/mcp`) in this same process, and looks after the
// hidden Chrome it opens, so that Ruddy can say which are open and close one (`browsers.rs`):
//
// - what Ruddy lists is kept in `<ctl>/<pid>.json`: whether Chrome is open, at which page and with
//   which others, whether a step is under way, and when the last one ended;
// - Ruddy asks for a browser to be closed with `<ctl>/<pid>.ask`, which says why. A step under way
//   is never cut: it closes after it. One that is only unused stays while it downloads, or while a
//   form on its page holds what the agent typed;
// - a browser closed this way comes back with the agent's next step: the same pages, window size
//   and sign-ins. The step's answer tells the agent so;
// - the server's list of tools says which files the browser may touch and when a picture comes
//   back, which its own words leave out or have wrong here. So no agent's prompt has to;
// - Chrome carries a switch of Ruddy's, which Chrome does not know and leaves alone. One left
//   behind by a server that was killed is found by it (`strays.rs`).
//
// Started as `node keeper.cjs <out> <cli.js> <ctl> [the server's own flags]`. It leans on how the
// pinned version starts Chrome (`launch`) and asks for pages (`newContext`): checked against 0.0.86.
"use strict";

const childProcess = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const path = require("node:path");
const { PassThrough } = require("node:stream");

const [out, cli, ctl] = process.argv.splice(2, 3);
process.argv.splice(1, 1, cli);
// The server takes the folder it starts in as its workspace: the run's own, not the project.
process.chdir(out);

const TAG = `--ruddy-browser=${path.basename(ctl)}`;
const STATE = path.join(ctl, `${process.pid}.json`);
const ASK = path.join(ctl, `${process.pid}.ask`);
/** How often a request to close is looked for, while there is a browser to close. */
const LOOK = 300;
/** Steps that leave something on the page that a new copy of it would not have, and code that does. */
const TYPES = new Set(["type", "fill_form", "select_option", "file_upload", "drop", "press_key"]);
const TYPING = /\.(fill|type|press|pressSequentially|insertText|selectOption|setInputFiles|check)\(/;
/** Where an answer says which page the agent is on: after a step, or in the list of tabs. */
const AT = /^- (?:Page URL: (\S.*)|\d+: \(current\) \[.*\]\((\S*)\).*)$/m;

/** The server's browser while it is open, the pages in it, and its process. */
let browser = null;
let context = null;
let chrome = null;
/** The page the agent is on. Its address changes between steps too, e.g. as the page itself goes on to another view. */
let current = null;
/** The steps under way, by the id of the agent's request. */
const steps = new Map();
let used = Date.now();
let url = null;
let typed = false;
let downloads = 0;
/** Why it stayed open when it was last asked to close for not being used. */
let held = null;
/** How the agent asked for pages to be shown, e.g. in dark. */
let media = {};
/** Why it closes once the steps under way are over, and the closing itself. */
let asked = null;
let closing = null;
/** What a browser Ruddy closed had open, for when the agent needs it again. */
let kept = null;
/** What the next answer tells the agent: its browser was closed, and is back. */
let note = null;

const within = (work, ms) =>
  new Promise((done, fail) => {
    const timer = setTimeout(() => fail(new Error("too slow")), ms);
    Promise.resolve(work).then(done, fail).finally(() => clearTimeout(timer));
  });

// ---- What Ruddy lists

/** The address of the page the agent is on, as it is now. */
const live = () => (current && !current.isClosed() ? current.url() : (openPages()[0] ?? url));
/** A page written out in its address can hold megabytes, and cannot be opened elsewhere: its kind is enough. */
const short = (at) => (/^(data|blob):/.test(at ?? "") ? at.slice(0, 64) : at);

/** The other pages that could be opened elsewhere, each once. */
function others(at) {
  return [...new Set(openPages())].filter((one) => one !== at && /^(https?|file):/.test(one)).slice(0, 20);
}

let told = "";
function tell() {
  const open = Boolean(browser);
  const at = live();
  const state = JSON.stringify({
    pid: process.pid,
    open,
    busy: steps.size > 0,
    closing: Boolean(asked || closing),
    url: short(at),
    tabs: open ? others(at) : [],
    used,
    held,
    chrome: open ? (chrome?.pid ?? null) : null,
  });
  if (state === told) return;
  try {
    fs.mkdirSync(ctl, { recursive: true });
    // Moved into place, so Ruddy never reads half of it.
    fs.writeFileSync(`${STATE}.part`, state);
    fs.renameSync(`${STATE}.part`, STATE);
    told = state;
  } catch {
    // Windows refuses while Ruddy reads it. It is told at the next look.
  }
}

process.on("exit", () => {
  for (const file of [STATE, `${STATE}.part`, ASK]) fs.rmSync(file, { force: true });
});

// ---- Chrome, as the server starts it

const spawn = childProcess.spawn;
childProcess.spawn = function (command, args, ...rest) {
  const child = spawn.call(this, command, args, ...rest);
  if (Array.isArray(args) && args.includes(TAG)) chrome = child;
  return child;
};

const { inprocess } = createRequire(cli)("playwright-core/lib/coreBundle");
const kind = Object.getPrototypeOf(inprocess.playwright.chromium);
const { launch, connect } = kind;

kind.launch = async function (options) {
  const started = await launch.call(this, { ...options, args: [...(options?.args ?? []), TAG] });
  browser = started;
  started.on("disconnected", () => {
    if (browser !== started) return;
    browser = context = current = null;
    asked = null;
    downloads = 0;
    typed = false;
    tell();
  });
  tell();
  return withPages(started);
};

// The server talks to the browser it started through a connection of its own.
kind.connect = async function (...given) {
  return withPages(await connect.apply(this, given));
};

/** Has the first set of pages asked of `connected` be what Ruddy closed, when it closed one. */
function withPages(connected) {
  const make = connected.newContext;
  let first = true;
  connected.newContext = async function (options) {
    if (!first) return make.call(this, options);
    first = false;
    const before = kept;
    kept = null;
    const shown = before ? { ...options, ...before.looks, ...(before.viewport && { viewport: before.viewport }) } : options;
    const made = before?.storage
      ? await make.call(this, { ...shown, storageState: before.storage }).catch(() => make.call(this, shown))
      : await make.call(this, shown);
    context = made;
    made.on("page", follow);
    if (before) await reopen(made, before);
    return made;
  };
  return connected;
}

function follow(page) {
  // What was typed went with the page it was typed into.
  page.on("framenavigated", (frame) => {
    if (frame === page.mainFrame()) typed = false;
  });
  page.on("download", (download) => {
    downloads++;
    download
      .failure()
      .catch(() => {})
      .finally(() => {
        downloads = Math.max(0, downloads - 1);
      });
  });
}

/** Opens the pages a closed browser had, the one the agent was on first: the server takes that one as the current tab. */
async function reopen(made, before) {
  const going = [...steps.values()];
  // About to open another page, or to close: the old one is not needed.
  if (going.length > 0 && going.every((step) => step === "navigate" || step === "close")) return;
  const opened = await Promise.all(
    // Made one after the other, so they keep their order, and loaded together.
    (await before.pages.reduce(async (list, at) => [...(await list), [at, await made.newPage()]], Promise.resolve([]))).map(async ([at, page]) => {
      if (before.print) await page.emulateMedia({ media: before.print }).catch(() => {});
      // As the server opens one: it is there once its document is, and gets a moment for the rest.
      const there = await page.goto(at, { waitUntil: "domcontentloaded", timeout: 15_000 }).then(() => true, () => false);
      if (there) await page.waitForLoadState("load", { timeout: 5000 }).catch(() => {});
      return there;
    }),
  );
  if (opened.length === 0) return;
  const why = before.why === "user" ? "The user closed this browser" : "This browser was closed while it was not in use";
  note = opened[0]
    ? `${why}. It is open again at ${before.pages[0]}, with its cookies and storage. Text typed into the page and earlier element refs are gone: take a new snapshot before you act on the page.`
    : `${why}, and ${before.pages[0]} could not be opened again. Open the page you need.`;
}

// ---- Closing it

/** The pages that are open, the one the agent is on first. */
function openPages() {
  const all = (context?.pages() ?? []).map((page) => page.url()).filter((at) => at && !/^(about:blank|chrome-error:)/.test(at));
  const at = all.indexOf(url);
  return at > 0 ? [all[at], ...all.slice(0, at), ...all.slice(at + 1)] : all;
}

/** The open page with this address. Of several, the one the agent is on already. */
function pageAt(at) {
  const there = (context?.pages() ?? []).filter((page) => page.url() === at);
  return there.includes(current) ? current : (there[0] ?? null);
}

/** The browser's sign-ins. A page that does not answer, e.g. one with a dialog open, still leaves the cookies. */
function storage() {
  // IndexedDB too: some sites keep their sign-in there.
  return within(context.storageState({ indexedDB: true }), 4000)
    .catch(() => within(context.cookies(), 1000).then((cookies) => ({ cookies, origins: [] })))
    .catch(() => null);
}

/** Closes the browser now, and keeps what it takes to open it again. The agent's steps wait meanwhile. */
function close(why) {
  if (!browser || closing) return;
  const started = browser;
  const process = chrome;
  closing = (async () => {
    const pages = openPages();
    const { media: print, ...looks } = media;
    const viewport = context?.pages()[0]?.viewportSize() ?? null;
    kept = { why, pages, viewport, print, looks, storage: context ? await storage() : null };
    // Chrome that does not answer is ended.
    await within(started.close(), 5000).catch(() => process?.kill("SIGKILL"));
  })()
    .catch(() => {})
    .finally(() => {
      closing = null;
      asked = null;
      tell();
    });
  tell();
}

/** Whether a form on a page still holds something the agent put there. */
async function holdsText() {
  if (!typed || !context) return false;
  const filled = () =>
    [...document.querySelectorAll("input, textarea, [contenteditable='true'], [contenteditable='']")].some((field) => {
      if (field.disabled || field.type === "hidden") return false;
      if (field.type === "checkbox" || field.type === "radio") return field.checked !== field.defaultChecked;
      if (["button", "submit", "reset", "image"].includes(field.type)) return false;
      return (field.value ?? field.textContent ?? "").trim() !== "";
    });
  const pages = await Promise.all(context.pages().map((page) => within(page.evaluate(filled), 2000).catch(() => true)));
  return pages.some(Boolean);
}

async function look() {
  tell();
  if (!browser || closing) return;
  let why;
  try {
    why = fs.readFileSync(ASK, "utf8").trim();
    fs.rmSync(ASK, { force: true });
  } catch {
    return;
  }
  if (why === "user" || why === "over") {
    asked = why;
    if (steps.size === 0) close(why);
    else tell();
    return;
  }
  // Only unused: "idle", or "hour" once a filled-in form has had its time.
  if (steps.size > 0) return;
  held = downloads > 0 ? "download" : why !== "hour" && (await holdsText()) ? "text" : null;
  if (!held && steps.size === 0) close("idle");
}
setInterval(look, LOOK).unref();

// ---- What the agent is told of the tools

/** Said after what a tool says of itself. */
const TOLD = {
  browser_take_screenshot:
    `You get the picture back only without \`filename\`: leave it out unless the user asked for a file. A file can only be saved in ${out}, which is deleted after the run: copy one that is to be kept into the project.`,
  browser_file_upload: `Only files in ${out} can be uploaded: copy a file there first.`,
  browser_drop: `Only files in ${out} can be dropped: copy a file there first.`,
};

/** The server's list of its tools, with what holds here in place of what does not. */
function described(message) {
  const tools = message.result?.tools;
  if (!Array.isArray(tools)) return;
  for (const tool of tools) {
    if (Object.hasOwn(TOLD, tool?.name)) tool.description = `${(tool.description ?? "").replace(/[^.]$/, "$&.")} ${TOLD[tool.name]}`.trim();
    const file = tool?.inputSchema?.properties?.filename;
    if (typeof file?.description !== "string") continue;
    file.description =
      tool.name === "browser_take_screenshot"
        ? "File name to save the screenshot to, in place of getting the picture back."
        : // The server's workspace is the run's own folder. An agent takes it for the project.
          file.description.replace("the workspace root", "the browser's own folder, not the project");
  }
}

// ---- The agent's steps, on their way to the server and back

const agent = process.stdin;
const server = new PassThrough();
Object.defineProperty(process, "stdin", { value: server, configurable: true });

function lines(take) {
  let rest = "";
  return (text) => {
    rest += text;
    const whole = rest.split("\n");
    rest = whole.pop();
    for (const line of whole) take(line);
  };
}

function parsed(line) {
  try {
    return JSON.parse(line);
  } catch {
    return null;
  }
}

/** The agent's requests for the list of tools, by their ids, until each is answered. */
const lists = new Set();

async function pass(line) {
  const message = parsed(line);
  if (message?.method === "tools/list") {
    lists.add(message.id);
  } else if (message?.method === "tools/call") {
    // One that is closing closes first: the step then opens it again.
    while (closing) await closing;
    const step = String(message.params?.name ?? "").replace(/^browser_/, "");
    steps.set(message.id, step);
    held = null;
    if (TYPES.has(step) || (step === "run_code_unsafe" && TYPING.test(message.params?.arguments?.code ?? ""))) typed = true;
    if (step === "close") kept = null;
    if (step === "emulate_media") media = Object.fromEntries(Object.entries({ ...media, ...message.params?.arguments }).filter(([, value]) => value != null));
    tell();
  } else if (message?.method === "notifications/cancelled") {
    // A step given up gets no answer.
    lists.delete(message.params?.requestId);
    ended(message.params?.requestId);
  }
  server.write(`${line}\n`);
}

function ended(id) {
  if (!steps.delete(id)) return;
  used = Date.now();
  if (steps.size === 0 && asked) setImmediate(() => steps.size === 0 && asked && close(asked));
  tell();
}

/** An answer of the server's, as the agent gets it. */
function answer(line) {
  if (steps.size === 0 && lists.size === 0) return line;
  const message = parsed(line);
  // The server has requests of its own, whose ids may be the same as the agent's.
  if (message && !message.method && lists.delete(message.id)) {
    described(message);
    return JSON.stringify(message);
  }
  if (!message || !steps.has(message.id)) return line;
  const content = message.result?.content;
  const said = Array.isArray(content) ? content.map((part) => part.text ?? "").join("\n") : "";
  const at = AT.exec(said);
  const now = (at?.[1] ?? at?.[2])?.trim();
  url = now ?? url;
  if (!openPages().includes(url)) url = openPages()[0] ?? url;
  // An answer that names no page is about the one it was on.
  current = pageAt(now) ?? (current && !current.isClosed() ? current : pageAt(url));
  ended(message.id);
  if (!note || !Array.isArray(content)) return line;
  content.unshift({ type: "text", text: note });
  note = null;
  return JSON.stringify(message);
}

let queue = Promise.resolve();
agent.setEncoding("utf8");
agent.on("data", lines((line) => (queue = queue.then(() => pass(line)))));
// The agent has gone: the server closes its browser and goes too.
agent.on("close", () => queue.then(() => server.end()));

const write = process.stdout.write;
let answers = "";
process.stdout.write = function (text, encoding, done) {
  let whole = "";
  answers += typeof text === "string" ? text : Buffer.from(text).toString("utf8");
  for (let at = answers.indexOf("\n"); at >= 0; at = answers.indexOf("\n")) {
    whole += `${answer(answers.slice(0, at))}\n`;
    answers = answers.slice(at + 1);
  }
  return write.call(process.stdout, whole, "utf8", typeof encoding === "function" ? encoding : done);
};

tell();
require(cli);
