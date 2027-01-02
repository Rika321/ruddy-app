// The list of hidden browsers (src/lib/browsers.ts): which pages "Open all" opens, the order of the
// rows and when it holds still, and how an address is shown.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// The app's files import each other without an extension, as Vite reads them. What asks the app
// stands aside: nothing here does.
registerHooks({
  resolve(specifier, context, next) {
    if (specifier === "./api") return { url: "data:text/javascript,export const api = {};", shortCircuit: true };
    return next(specifier, context);
  },
});
const b = await import("../src/lib/browsers.ts");

const NOW = 1_800_000_000_000;
let made = 0;
const one = (url, more = {}) => ({
  id: `t/${++made}`,
  threadId: "t",
  name: "a thread",
  agent: "claude",
  address: url,
  url,
  tabs: [],
  mb: 200,
  doing: "used",
  closing: false,
  used: NOW,
  held: null,
  ...more,
});
const urls = (listed) => b.pagesOf(listed).map(({ url }) => url);
const ids = (listed) => listed.map(({ id }) => id);

test("Open all opens each page once, in the order of the list", () => {
  const listed = [
    one("http://localhost:5173/scores", { id: "a" }),
    one("http://localhost:5173", { id: "b" }),
    one("http://LOCALHOST:5173/", { id: "c" }),
    one("HTTP://localhost:5173/", { id: "d" }),
    one("https://vite.dev:443/config", { id: "e" }),
    one("https://vite.dev/config", { id: "f" }),
  ];
  assert.deepEqual(b.pagesOf(listed), [
    { url: "http://localhost:5173/scores", ids: ["a"] },
    // As the first has it, and every browser on it is known: each says so if it does not open.
    { url: "http://localhost:5173", ids: ["b", "c", "d"] },
    { url: "https://vite.dev:443/config", ids: ["e", "f"] },
  ]);
});

test("what tells two pages apart is kept: the query, the #, the last slash, the protocol, the letters of a path", () => {
  const all = [
    "http://localhost/a",
    "http://localhost/a/",
    "http://localhost/A",
    "http://localhost/a?x=1",
    "http://localhost/a?x=2",
    "http://localhost/a#one",
    "http://localhost/a#two",
    "https://localhost/a",
    "file:///a/index.html",
    "file:///b/index.html",
  ];
  assert.deepEqual(urls(all.map((url) => one(url))), all);
});

test("one that is closing, has closed or has no page to open is not counted, nor are other tabs", () => {
  const tabs = [{ url: "http://localhost/tab", address: "localhost/tab" }];
  const listed = [
    one("http://localhost/1", { closing: true }),
    one("http://localhost/2", { gone: true }),
    one(null, { address: "about:blank" }),
    one(null, { address: null, tabs }),
    one("http://localhost/3", { tabs }),
  ];
  assert.deepEqual(urls(listed), ["http://localhost/3"]);
  assert.deepEqual(urls([]), []);
});

test("it asks before it opens more than eight", () => {
  const pages = (count) => b.pagesOf(Array.from({ length: count }, (_, at) => one(`http://localhost:${5000 + at}/`))).length;
  assert.equal(b.ASK_OVER, 8);
  assert.equal(pages(8) > b.ASK_OVER, false);
  assert.equal(pages(9) > b.ASK_OVER, true);
  // Ten browsers on two pages are two pages.
  assert.equal(b.pagesOf(Array.from({ length: 10 }, (_, at) => one(`http://localhost:${5000 + (at % 2)}/`))).length, 2);
});

test("what waits for the user is first, then what is in use, then the rest, used last first", () => {
  const listed = [
    one("", { id: "old", doing: "unused", used: NOW - 900 }),
    one("", { id: "new", doing: "unused", used: NOW - 100 }),
    one("", { id: "x-step", doing: "step" }),
    one("", { id: "b-used", doing: "used", used: NOW - 50 }),
    one("", { id: "waits", doing: "waiting", used: NOW - 5000 }),
  ];
  const sorted = ids(b.arrange(listed, [], false));
  assert.deepEqual(sorted, ["waits", "b-used", "x-step", "new", "old"]);
  // Two in use do not change places as they take turns at a step.
  const turned = listed.map((row) => (row.id === "b-used" ? { ...row, doing: "step", used: NOW + 1 } : row.id === "x-step" ? { ...row, doing: "used", used: NOW + 2 } : row));
  assert.deepEqual(ids(b.arrange(turned, [], false)), sorted);
  // However the app lists them.
  assert.deepEqual(ids(b.arrange([...listed].reverse(), [], false)), sorted);
});

test("while the list is held the rows keep their places, and new ones come last", () => {
  const order = ["one", "two", "three"];
  const now = [
    one("", { id: "new-waits", doing: "waiting" }),
    one("", { id: "three", doing: "waiting" }),
    one("", { id: "new-idle", doing: "unused" }),
    one("", { id: "one", doing: "unused", used: 0 }),
    one("", { id: "two", doing: "step" }),
  ];
  assert.deepEqual(ids(b.arrange(now, order, true)), ["one", "two", "three", "new-waits", "new-idle"]);
  assert.deepEqual(ids(b.arrange(now, order, false)), ["new-waits", "three", "two", "new-idle", "one"]);
  // One that closes while it is held leaves no hole, and the rest stay.
  const gone = b.follow(b.arrange(now, order, true), now.filter(({ id }) => id !== "two"));
  const held = b.arrange(gone, ["one", "two", "three", "new-waits", "new-idle"], true);
  assert.deepEqual(held.map(({ id, gone }) => [id, Boolean(gone)]), [["one", false], ["two", true], ["three", false], ["new-waits", false], ["new-idle", false]]);
});

test("one that closed stays as it was, and comes back as itself when the agent opens it again", () => {
  const was = one("http://localhost/1", { id: "a", mb: 351 });
  const [gone] = b.follow([was], []);
  assert.deepEqual(gone, { ...was, gone: true });
  assert.equal(b.follow([gone], [])[0], gone);
  const back = { ...was, mb: 90 };
  assert.deepEqual(b.follow([{ ...gone, out: true }], [back]), [back]);
});

test("a name and password never show, and an @ that is the page's own does", () => {
  for (const [address, shown] of [
    ["ada:secret@staging.acme.dev/checkout", "staging.acme.dev/checkout"],
    ["https://ada:secret@staging.acme.dev/?to=b@c.dev", "https://staging.acme.dev/?to=b@c.dev"],
    ["token@acme.dev", "acme.dev"],
    ["a@b:c@acme.dev/x", "acme.dev/x"],
    ["localhost:5173/@fs/Users/ada/a@2x.png", "localhost:5173/@fs/Users/ada/a@2x.png"],
    ["localhost:5173?mail=a@b.c", "localhost:5173?mail=a@b.c"],
    ["localhost:5173#a@b", "localhost:5173#a@b"],
    ["file:///Users/ada/a@2x.png", "file:///Users/ada/a@2x.png"],
  ])
    assert.equal(b.withoutSignIn(address), shown);
  assert.equal(b.pageWords({ url: "https://ada:secret@acme.dev/a", address: "ada:secret@acme.dev/a" }), "acme.dev/a");
  assert.equal(b.pageWords({ url: "https://ada:secret@acme.dev/a", address: null }), "https://acme.dev/a");
  assert.equal(b.pageWords({ url: "http://a.dev", address: `a.dev/${"x".repeat(200)}` }).length, 81);
});

test("an address is its site and the rest", () => {
  for (const [address, site, rest] of [
    ["localhost:5173", "localhost:5173", ""],
    ["localhost:5173/scores?sort=top", "localhost:5173", "/scores?sort=top"],
    ["acme.dev?x=/a", "acme.dev", "?x=/a"],
    ["acme.dev#/a", "acme.dev", "#/a"],
    ["ada:secret@acme.dev/a", "acme.dev", "/a"],
    ["", "", ""],
  ])
    assert.deepEqual(b.splitAddress(address), { site, rest });
});

test("a file is its name and folder, whatever its name holds", () => {
  for (const [url, words] of [
    ["file:///Users/ada/Desktop/weekly%20report/index.html?light#top", "weekly report/index.html"],
    ["file:///C:/Users/ada/report.html", "ada/report.html"],
    ["file:///%E6%8A%A5%E5%91%8A/a.html", "报告/a.html"],
    ["file:///a.html", "a.html"],
    ["file:///", "/"],
    // Not codes, or half of one: shown as it stands, and nothing breaks.
    ["file:///tmp/100%.html", "tmp/100%.html"],
    ["file:///tmp/%E6%8A", "tmp/%E6%8A"],
  ])
    assert.equal(b.fileWords(url), words);
  assert.ok(b.isFile("file:///a") && !b.isFile("http://file/"));
});

test("a browser with nothing to open says why", () => {
  assert.deepEqual([null, "", "about:blank", "data:text/html,x", "blob:http://a/1", "chrome-error://chromewebdata"].map(b.noPage), [
    "No page yet",
    "No page yet",
    "No page yet",
    "Inline page",
    "Inline page",
    "Page did not load",
  ]);
  // Too long to open, say: its address still shows.
  assert.equal(b.noPage("acme.dev/a"), null);
});

test("how one stands is said in words where the dot does not say it", () => {
  const says = (more) => (({ dot, words }) => [dot, words])(b.standing(one("", more), NOW));
  assert.deepEqual(says({ doing: "waiting" }), ["ask", "Waiting for you"]);
  assert.deepEqual(says({ doing: "step" }), ["now", null]);
  assert.deepEqual(says({ doing: "unused", used: NOW - 6 * 60_000 }), ["idle", "6 min"]);
  assert.deepEqual(says({ doing: "unused", held: "download" }), ["now", "downloading"]);
  assert.deepEqual(says({ doing: "unused", closing: true }), ["idle", null]);
  assert.deepEqual(says({ doing: "step", closing: true }), ["now", "after this step"]);
});
