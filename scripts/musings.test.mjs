import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  MUSING_EVERY_MS,
  MUSING_HOLD_MS,
  MUSINGS,
  MUSINGS_BY_KIND,
  liveMusing,
  musingFor,
  musingKindFor,
  musingKindForWork,
  musingPhase,
  musingSlot,
} from "../src/lib/musings.ts";

const KINDS = ["craft", "code", "game", "movie", "writing", "research", "review"];
const drawn = JSON.parse(readFileSync(new URL("../src/assets/loading-icons.json", import.meta.url), "utf8"));

const team = (members) => ({ members: Object.fromEntries(Object.entries(members).map(([id, tags]) => [id, { on: true, tags }])) });

test("every kind has its phrases, twenty-four to a kind and six to a picture", () => {
  assert.deepEqual(Object.keys(MUSINGS_BY_KIND).sort(), [...KINDS].sort());
  for (const kind of KINDS) {
    const musings = MUSINGS_BY_KIND[kind];
    assert.equal(musings.length, 24, kind);
    const icons = new Map();
    for (const m of musings) icons.set(m.icon, (icons.get(m.icon) ?? 0) + 1);
    assert.equal(icons.size, 4, kind);
    for (const [icon, n] of icons) assert.equal(n, 6, `${kind} ${icon}`);
  }
  assert.equal(MUSINGS.length, 168);
  assert.equal(new Set(MUSINGS.map((m) => m.icon)).size, 28);
});

test("no phrase twice, and only plain apostrophes", () => {
  const texts = MUSINGS.map((m) => m.text);
  assert.equal(new Set(texts).size, texts.length);
  for (const text of texts) assert.doesNotMatch(text, /[\u2018\u2019]/, text);
  assert.ok(texts.includes("Turning the potter's wheel"));
  assert.ok(texts.includes("Gilding the player's crown"));
  assert.ok(texts.includes("Cueing the curtain's rise"));
});

test("every phrase's picture is drawn in loading-icons.json", () => {
  const missing = [...new Set(MUSINGS.map((m) => m.icon))].filter((icon) => typeof drawn.icons[icon] !== "string");
  assert.deepEqual(missing, []);
});

test("a turn keeps its phrase, and a kind draws from its own", () => {
  for (const kind of KINDS) {
    const since = 1_000_000 + KINDS.indexOf(kind);
    const first = musingFor(since, kind);
    assert.ok(MUSINGS_BY_KIND[kind].includes(first), kind);
    for (let i = 0; i < 5; i++) assert.equal(musingFor(since, kind), first);
  }
  // With no kind, the old crafts.
  assert.ok(MUSINGS_BY_KIND.craft.includes(musingFor(2_000_000)));
});

test("the next turn never has the same phrase or picture", () => {
  for (const kind of KINDS) {
    let last = musingFor(3_000_000, kind);
    for (let since = 3_000_001; since < 3_000_200; since++) {
      const next = musingFor(since, kind);
      assert.notEqual(next.text, last.text);
      assert.notEqual(next.icon, last.icon);
      last = next;
    }
  }
});

test("the slot moves on every so often, counted from the turn's start", () => {
  assert.ok(MUSING_EVERY_MS >= 15_000 && MUSING_EVERY_MS <= 20_000);
  const since = 5_000_000;
  assert.equal(musingSlot(since, since), 0);
  assert.equal(musingSlot(since, since + MUSING_EVERY_MS - 1), 0);
  assert.equal(musingSlot(since, since + MUSING_EVERY_MS), 1);
  assert.equal(musingSlot(since, since + 5 * MUSING_EVERY_MS + 3), 5);
  // A clock a little behind the turn's start: still the first.
  assert.equal(musingSlot(since, since - 2_000), 0);
});

test("a running turn's phrase holds for its slot, then gives way to another", () => {
  for (const kind of KINDS) {
    const thread = `hold-${kind}`;
    const since = 6_000_000;
    let last = null;
    for (let slot = 0; slot < 40; slot++) {
      const now = musingFor(since, kind, slot, thread);
      assert.ok(MUSINGS_BY_KIND[kind].includes(now), kind);
      // Drawn again in the same slot, as a redraw or the thread opened again: the same.
      for (let i = 0; i < 3; i++) assert.equal(musingFor(since, kind, slot, thread), now);
      if (last) {
        assert.notEqual(now.text, last.text, `${kind} slot ${slot}`);
        assert.notEqual(now.icon, last.icon, `${kind} slot ${slot}`);
      }
      last = now;
    }
  }
});

test("a phrase comes back only after most of its kind have shown", () => {
  for (const kind of KINDS) {
    const thread = `round-${kind}`;
    const seen = [];
    for (let slot = 0; slot < 200; slot++) seen.push(musingFor(7_000_000, kind, slot, thread).text);
    // Most of a bag before any comes back: twenty, whatever the draws.
    assert.equal(new Set(seen.slice(0, 20)).size, 20, kind);
    // Never one of the last six again so soon.
    for (let i = 6; i < seen.length; i++) assert.ok(!seen.slice(i - 6, i).includes(seen[i]), `${kind} at ${i}`);
    // Over a long turn every phrase of the kind shows.
    assert.equal(new Set(seen).size, MUSINGS_BY_KIND[kind].length, kind);
  }
});

test("the thread's turns take up where the last left off", () => {
  // Turn after turn in one thread, each a few slots long: no phrase repeats until the bag is spent.
  const thread = "turns";
  const seen = [];
  for (let turn = 0; turn < 30; turn++) {
    const since = 8_000_000 + turn * 1_000_000;
    for (let slot = 0; slot < 1 + (turn % 3); slot++) seen.push(musingFor(since, "writing", slot, thread));
  }
  for (let i = 1; i < seen.length; i++) {
    assert.notEqual(seen[i].text, seen[i - 1].text, `at ${i}`);
    assert.notEqual(seen[i].icon, seen[i - 1].icon, `at ${i}`);
  }
  for (let i = 6; i < seen.length; i++) assert.ok(!seen.slice(i - 6, i).some((m) => m.text === seen[i].text), `at ${i}`);
  assert.equal(new Set(seen.slice(0, 20).map((m) => m.text)).size, 20);
});

test("other threads drawing in between do not bring a thread's last phrase back", () => {
  for (let round = 0; round < 50; round++) {
    const a = musingFor(9_000_000 + round * 2, "code", 0, "thread-a");
    // Another thread draws many, of the same kind.
    for (let i = 0; i < 5; i++) musingFor(9_500_000 + round * 10 + i, "code", 0, "thread-b");
    const next = musingFor(9_000_001 + round * 2, "code", 0, "thread-a");
    assert.notEqual(next.text, a.text);
    assert.notEqual(next.icon, a.icon);
  }
});

test("a new kind mid-turn draws from the new kind", () => {
  const thread = "kind-change";
  const craft = musingFor(10_000_000, "craft", 0, thread);
  const movie = musingFor(10_000_000, "movie", 0, thread);
  assert.ok(MUSINGS_BY_KIND.craft.includes(craft));
  assert.ok(MUSINGS_BY_KIND.movie.includes(movie));
});

test("a kind left and come back to keeps its own bag", () => {
  // A kind switched to and back draws from its own bag, not afresh: no repeat inside the bag.
  const thread = "bags";
  const code = [];
  for (let slot = 0; slot < 10; slot++) {
    code.push(musingFor(11_000_000, "code", slot, thread).text);
    musingFor(11_000_000, "research", slot, thread);
  }
  assert.equal(new Set(code).size, 10);
});

/* ---- What the agent is at ---- */

let n = 0;
const tool = (name, summary = "", state = "ok") => ({ kind: "tool", id: `t${n++}`, at: n, name, summary, state });
const text = (t = "Here is what I found") => ({ kind: "text", id: `x${n++}`, at: n, text: t });
const thought = () => ({ kind: "thought", id: `h${n++}`, at: n, text: "Let me think" });
const at = (...work) => musingKindForWork(work, "movie");

test("nothing done yet, or nothing that says: the thread's kind", () => {
  assert.equal(musingKindForWork([], "game"), "game");
  assert.equal(at({ kind: "notice", id: "n", at: 1, text: "Compacted" }), "movie");
  assert.equal(at({ kind: "checklist", id: "c", at: 1, steps: [] }), "movie");
  assert.equal(at(tool("TodoWrite", "Updated its task list")), "movie");
  assert.equal(at(tool("AskUserQuestion", "Asked you")), "movie");
});

test("thinking or writing the answer: the thread's kind", () => {
  assert.equal(at(tool("Read", "Read src/a.ts"), thought()), "movie");
  assert.equal(at(tool("Edit", "Edited src/a.ts"), text()), "movie");
});

test("looking things up reads as research", () => {
  for (const name of ["Read", "Grep", "Glob", "WebFetch", "WebSearch", "ToolSearch"]) assert.equal(at(tool(name, "x")), "research", name);
  assert.equal(at(tool("mcp__playwright__browser_navigate", "Opened example.com")), "research");
  assert.equal(at(tool("mcp__ruddy-browser__browser_snapshot", "Looked at the page")), "research");
  assert.equal(at(tool("mcp__claude-in-chrome__computer", "Clicked")), "research");
  assert.equal(at(tool("mcp__browser__take_screenshot", "Took a screenshot")), "research");
});

test("changing code reads as code, changing a document as writing", () => {
  for (const name of ["Edit", "MultiEdit", "Write", "NotebookEdit"]) assert.equal(at(tool(name, "Edited src/lib/musings.ts")), "code", name);
  assert.equal(at(tool("Write", "Wrote src-tauri/src/team.rs")), "code");
  assert.equal(at(tool("Edit", "Edited README.md")), "writing");
  assert.equal(at(tool("Write", "Wrote docs/guide.mdx")), "writing");
  assert.equal(at(tool("Write", "Wrote notes.txt")), "writing");
  assert.equal(at(tool("Edit", "Edited docs/index.rst")), "writing");
  assert.equal(at(tool("Write", "Wrote Letter.DOCX")), "writing");
  assert.equal(at(tool("Write", "Wrote brief.doc")), "writing");
  // Not a document by a word in the middle of a name.
  assert.equal(at(tool("Edit", "Edited src/markdown.ts")), "code");
  assert.equal(at(tool("Artifact", "Published report.html")), "writing");
});

test("commands: tests and checks read as review, the rest as code", () => {
  for (const command of [
    "Ran npm test",
    "Ran node --test scripts/musings.test.mjs",
    "Ran npx vitest run",
    "Ran jest --watch=false",
    "Ran pytest -q",
    "Ran cargo test --lib",
    "Ran npx tsc --noEmit",
    "Ran npm run lint",
    "Ran npx eslint src",
    "Ran cargo clippy",
    "Ran cargo check",
    "Ran git diff --stat",
    "Ran npm audit",
    "Ran ./verify.sh",
    "Ran npm run typecheck",
  ]) assert.equal(at(tool("Bash", command)), "review", command);
  for (const command of ["Ran npm run build", "Ran ls -la", "Ran python3 scripts/make.py", "Ran git status", "Ran cargo build --release"]) {
    assert.equal(at(tool("Bash", command)), "code", command);
  }
  // Words inside others are not them: "latest" is not test, "checkout" not check.
  assert.equal(at(tool("Bash", "Ran npm i foo@latest")), "code");
  assert.equal(at(tool("Bash", "Ran git checkout main")), "code");
});

test("a manager's team commands, helpers and asked agents: the thread's kind", () => {
  assert.equal(at(tool("Bash", "Ran ruddy wait")), "movie");
  assert.equal(at(tool("Bash", "Ran ruddy spawn codex --name cut")), "movie");
  assert.equal(at(tool("Bash", "Ran ruddy-cli team wait")), "movie");
  assert.equal(at(tool("Bash", "Ran cd /work && ruddy ask claude 'test it'")), "movie");
  assert.equal(at(tool("Bash", "Ran '/Applications/Ruddy.app/Contents/MacOS/ruddy' team abc spawn")), "movie");
  assert.equal(at(tool("Task", "Started a helper: find the bug")), "movie");
  assert.equal(at(tool("Agent", "Started a helper: test it")), "movie");
  assert.equal(at({ kind: "asked", id: "a", at: 1, thread: "t", name: "cut", agent: "codex" }), "movie");
  // A program whose name only starts with ruddy is a command like any other.
  assert.equal(at(tool("Bash", "Ran ruddy-website/build.sh")), "code");
});

test("a step still running counts before what came after it", () => {
  // Tests running while the agent reads and thinks: still review.
  assert.equal(at(tool("Bash", "Ran cargo test", "running"), tool("Read", "Read src/a.rs"), thought()), "review");
  // Of two running, the newest.
  assert.equal(at(tool("Bash", "Ran cargo test", "running"), tool("Grep", "Searched for foo", "running")), "research");
  // A running team wait keeps the thread's kind, though an edit came before it.
  assert.equal(at(tool("Edit", "Edited a.ts"), tool("Bash", "Ran ruddy wait", "running")), "movie");
  // Finished steps before the last do not count.
  assert.equal(at(tool("Bash", "Ran npm test"), tool("Edit", "Edited a.ts")), "code");
});

/* ---- Held calmly ---- */

test("the line follows the agent only after the kind up has held a while", () => {
  assert.ok(MUSING_HOLD_MS >= 3_000 && MUSING_HOLD_MS <= 6_000);
  const t0 = 20_000_000;
  const thread = "phase";
  assert.deepEqual(musingPhase(thread, t0, "research", t0), { kind: "research", at: t0 });
  // A quick burst of other steps: no change before the hold is up.
  assert.equal(musingPhase(thread, t0, "code", t0 + 200).kind, "research");
  assert.equal(musingPhase(thread, t0, "review", t0 + 1_000).kind, "research");
  assert.equal(musingPhase(thread, t0, "code", t0 + MUSING_HOLD_MS - 1).kind, "research");
  // Held long enough: it follows, and holds the new kind in its turn.
  assert.deepEqual(musingPhase(thread, t0, "code", t0 + MUSING_HOLD_MS), { kind: "code", at: t0 + MUSING_HOLD_MS });
  assert.equal(musingPhase(thread, t0, "research", t0 + MUSING_HOLD_MS + 500).kind, "code");
  // Back where it was: nothing moves however long ago the last change was.
  assert.deepEqual(musingPhase(thread, t0, "code", t0 + 60_000), { kind: "code", at: t0 + MUSING_HOLD_MS });
  // Another turn, or another thread, starts on what it is at.
  assert.equal(musingPhase(thread, t0 + 1, "review", t0 + 60_000).kind, "review");
  assert.equal(musingPhase("other", t0, "writing", t0 + 60_000).kind, "writing");
});

test("the live phrase: steady through redraws, of the kind up, rotating while it stays", () => {
  const t0 = 30_000_000;
  const thread = "live";
  const first = liveMusing(thread, t0, "research", t0);
  assert.ok(MUSINGS_BY_KIND.research.includes(first));
  // Redrawn each second, as after switching threads and back: the same phrase.
  for (let s = 1; s < 18; s++) assert.equal(liveMusing(thread, t0, "research", t0 + s * 1_000), first);
  // A burst of edits inside the hold: still the same phrase.
  assert.equal(liveMusing(thread, t0, "code", t0 + 2_000), first);
  // The slot moves on: another research phrase, not the same words or picture.
  const second = liveMusing(thread, t0, "research", t0 + MUSING_EVERY_MS);
  assert.ok(MUSINGS_BY_KIND.research.includes(second));
  assert.notEqual(second.text, first.text);
  assert.notEqual(second.icon, first.icon);
  // The agent turns to code: a code phrase at once (the hold is long past), then held.
  const code = liveMusing(thread, t0, "code", t0 + MUSING_EVERY_MS + 5_000);
  assert.ok(MUSINGS_BY_KIND.code.includes(code));
  assert.equal(liveMusing(thread, t0, "research", t0 + MUSING_EVERY_MS + 6_000), code);
  // Its own rotation counts from when it turned to code, not from the turn's start.
  const turned = t0 + MUSING_EVERY_MS + 5_000;
  assert.equal(liveMusing(thread, t0, "code", turned + MUSING_EVERY_MS - 1), code);
  assert.notEqual(liveMusing(thread, t0, "code", turned + MUSING_EVERY_MS).text, code.text);
});

test("ready-made kinds, by id or name", () => {
  assert.equal(musingKindFor("Code"), "code");
  assert.equal(musingKindFor("game"), "game");
  assert.equal(musingKindFor("Game maker"), "game");
  assert.equal(musingKindFor("movie"), "movie");
  assert.equal(musingKindFor("MOVIE MAKER"), "movie");
  assert.equal(musingKindFor("Writing"), "writing");
  assert.equal(musingKindFor("research"), "research");
  assert.equal(musingKindFor("Review"), "review");
  const newer = {
    svg: ["SVG & Icons", "craft"],
    ui: ["UI & Frontend", "code"],
    animation: ["Animation", "movie"],
    slides: ["Slides & Deck", "writing"],
    data: ["Data & Viz", "research"],
    qa: ["Bug Hunt & QA", "review"],
  };
  for (const [id, [name, kind]] of Object.entries(newer)) {
    assert.equal(musingKindFor(id), kind, id);
    assert.equal(musingKindFor(name), kind, name);
  }
});

test("a kind you wrote, by its words", () => {
  assert.equal(musingKindFor("Short film"), "movie");
  assert.equal(musingKindFor("Board games"), "game");
  assert.equal(musingKindFor("Blog articles"), "writing");
  assert.equal(musingKindFor("API docs"), "writing");
  assert.equal(musingKindFor("Market data"), "research");
  assert.equal(musingKindFor("Security audit"), "review");
  assert.equal(musingKindFor("Code review"), "review");
  assert.equal(musingKindFor("Bug fixing"), "code");
  assert.equal(musingKindFor("Logo animations"), "movie");
  assert.equal(musingKindFor("Pitch deck"), "writing");
  assert.equal(musingKindFor("Sales charts"), "research");
  assert.equal(musingKindFor("New frontend"), "code");
  assert.equal(musingKindFor("UI review"), "review");
  assert.equal(musingKindFor("App icons"), "craft");
  // A word inside another is not it: "update" is not data, "display" not play.
  assert.equal(musingKindFor("Update display"), "craft");
});

test("a team of no kind, by what its workers are asked for", () => {
  assert.equal(musingKindFor(null, team({ claude: ["makes video"], codex: ["writes code"] })), "movie");
  assert.equal(musingKindFor(null, team({ claude: ["writes code"], codex: ["makes pictures", "makes sound"] })), "game");
  assert.equal(musingKindFor(null, team({ claude: ["reviews code", "careful"], codex: ["reviews code"] })), "review");
  // Reviews code, but writes it more: code.
  assert.equal(musingKindFor(null, team({ claude: ["writes code", "reviews code"], codex: ["writes code"] })), "code");
  assert.equal(musingKindFor(null, team({ agy: ["writes articles", "searches the web"], claude: ["writes docs"] })), "writing");
  assert.equal(musingKindFor(null, team({ claude: ["searches the web", "reads long files"], agy: ["writes articles"] })), "research");
  assert.equal(musingKindFor(null, team({ codex: ["fixes bugs"], dsh: ["writes tests"] })), "code");
  // A worker not asked does not count.
  assert.equal(musingKindFor(null, { members: { claude: { on: false, tags: ["makes video"] } } }), "craft");
  // A name that says nothing falls to the team.
  assert.equal(musingKindFor("Saturday", team({ claude: ["makes video"] })), "movie");
});

test("a team of no kind, by the newer capabilities", () => {
  const kinds = {
    movie: ["reviews video", "makes animations"],
    game: ["playtests"],
    review: ["reviews visuals", "tests the app", "fact-checks", "spots sabotage", "trims bloat", "audits security", "reviews copy"],
    writing: ["edits writing", "writes copy", "writes specs", "makes slides"],
    research: ["explores codebases", "watches video", "makes charts"],
    code: ["designs systems", "optimizes code", "builds frontends", "automates tasks"],
    craft: ["makes SVGs"],
  };
  for (const [kind, tags] of Object.entries(kinds)) for (const tag of tags) assert.equal(musingKindFor(null, team({ claude: [tag] })), kind, tag);
  // Coders who also check, or look round the code first, are still at code.
  assert.equal(musingKindFor(null, team({ claude: ["writes code", "reviews code", "spots sabotage"], codex: ["fixes bugs", "optimizes code", "tests the app"], dsh: ["writes tests"] })), "code");
  assert.equal(musingKindFor(null, team({ claude: ["writes code", "explores codebases"], codex: ["writes code"] })), "code");
  // A game's workers animate too.
  assert.equal(musingKindFor(null, team({ claude: ["writes code", "makes sound"], agy: ["makes pictures", "makes animations"] })), "game");
  // A team kept with the tag's older name reads the same.
  assert.equal(musingKindFor(null, team({ claude: ["spots poison"] })), "review");
  // Asked to check more than to write: review.
  assert.equal(musingKindFor(null, team({ claude: ["reviews code", "spots sabotage"], codex: ["writes code"] })), "review");
});

test("nothing to go by: the old crafts", () => {
  assert.equal(musingKindFor(null), "craft");
  assert.equal(musingKindFor(undefined, null), "craft");
  assert.equal(musingKindFor("", { members: {} }), "craft");
  assert.equal(musingKindFor("Odds and ends"), "craft");
});
