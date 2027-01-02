// Sample data for the browser preview (`npm run dev` without the desktop shell).
// Nothing here runs an agent; the desktop app uses the Rust backend instead.

import type { Api, KeptDraft, Loaded, PreviewFile } from "./api";
import { fromFile, isPaste, lines, previewOf } from "./attachments";
import { asksUser } from "./answers";
import { AGENT_NAMES } from "./format";
import { demoPiAgent, demoPiApi, piOffered } from "./demoPi";
import { agyCarryOut, agyOffered, agyPlanThreads, demoAgyAgent, demoAgyApi } from "./demoAgy";
import { demoGrokAgent, grokCarryOut, grokOffered, grokThreads } from "./demoGrok";
import { hasSample, sample, sampleUrl } from "./demoPictures";
import { duckProject, duckThreads, teamFields, teamSample } from "./demoTeam";
import type { PageEvent } from "./pages";
import type { Detail, HelperItem } from "./details";
import { demoAssemble } from "./demoAssemble";
import { demoBrowsersApi } from "./demoBrowsers";
import { canAnswerAside, type SideChat, type SideExchange } from "./side";
import type {
  Marks,
  AgentOptions,
  AgentStatus,
  Attachment,
  BrowserStatus,
  BrowserSwitches,
  ComputerApp,
  PhoneView,
  DictationEvent,
  DraftAsk,
  Drafted,
  DictationLocale,
  VoiceRefusal,
  VoiceView,
  DiffLine,
  FileDiff,
  FileStatus,
  Item,
  Project,
  Ran,
  PullRequest,
  Review,
  SignInEvent,
  CliUpdate,
  AgentUsage,
  UsageView,
  UsageWindow,
  CliUpdateEvent,
  Thread,
  ThreadEvent,
  ThreadSummary,
  RetentionPolicy,
  Cleanable,
} from "./types";

const MIN = 60_000;
const now = Date.now();
let seq = 0;
const id = () => `demo-${++seq}`;

/** What each sent message carried, whole, as the app keeps it apart from the thread. */
const kept = new Map<string, Attachment[]>();

/** The apps every thread may use without asking, as the app keeps them in computer/allowed.json. */
let demoAlwaysApps: ComputerApp[] = [{ id: "org.blenderfoundation.blender", name: "Blender" }];
const alwaysListeners = new Set<(apps: ComputerApp[]) => void>();
const alwaysChanged = () => alwaysListeners.forEach((listener) => listener(structuredClone(demoAlwaysApps)));
/** The two switches of Settings › Browser, and what the browser's own says of it (`browser.rs`). */
let demoSwitches: BrowserSwitches = { hidden: true, hiddenHeld: false, chrome: true, chromeHeld: false, extension: "found" };
const demoBrowserHandlers = new Set<(status: BrowserStatus) => void>();
const demoBrowserStatus = (): BrowserStatus =>
  demoSwitches.hidden
    ? { ready: true, hint: null, detail: "Agents can open pages and take screenshots. Each run gets a hidden browser of its own." }
    : { ready: false, hint: "off", detail: "Turned off in Settings." };
/**
 * The phone, as Settings shows it: Codex's and Grok Build's remotes on with one iPhone each, and
 * Claude Code's and Antigravity's on (`phone.rs`). `?grokphone=asks` shows a phone asking to pair
 * with Grok Build, `elsewhere`, `account` and `errored` what stands in its way.
 */
let demoPhone: PhoneView = {
  codex: true,
  claude: true,
  agy: true,
  grok: true,
  keepGoing: false,
  agyKeepGoing: false,
  codexState: "connected",
  codexError: null,
  serverName: "MacBook-Pro.local",
  serverVersion: "0.163.0-alpha.10.2",
  cliVersion: "0.171.0",
  devices: [{ id: "cli_aaaf3057", name: "iOS 26.6.2 iPhone", model: "iPhone", platform: "ios", lastSeen: Date.now() - 2 * 60_000 }],
  updating: false,
  claudeThreads: 2,
  claudeError: null,
  agyState: "connected",
  agyError: null,
  agyInstance: "macbook-pro",
  agyUrl: "https://antigravity.google.com/r/5b0e4c1a-7d52-4c3e-9f86-2a1d0c9e7b34-v2",
  agyAccount: "you@gmail.com",
  agyVersion: "1.6.4",
  agyActiveTurns: 0,
  grokState: "connected",
  grokError: null,
  grokName: "MacBook-Pro.local",
  grokDevices: [{ thumbprint: "grok-iphone-1", label: "iPhone", lastSeen: Date.now() - 4 * 60_000 }],
  grokApprovals: [],
  grokTakeOverAs: null,
};
const grokPhoneAt = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("grokphone");
if (grokPhoneAt === "asks") demoPhone.grokApprovals = [{ challengeId: "grok-ask-1", label: "Pixel 11", code: "482 913" }];
if (grokPhoneAt === "elsewhere") demoPhone.grokState = "elsewhere";
if (grokPhoneAt === "account") Object.assign(demoPhone, { grokState: "otherAccount", grokTakeOverAs: "you@example.com" });
if (grokPhoneAt === "errored") Object.assign(demoPhone, { grokState: "errored", grokError: "Grok Build’s remote control did not start." });
const phoneListeners = new Set<(view: PhoneView) => void>();
const phoneChanged = () => phoneListeners.forEach((listener) => listener(structuredClone(demoPhone)));
/** Grok Build's remote control takes a moment to come up, as Antigravity's daemon does. */
function grokPhoneStarts() {
  demoPhone = { ...demoPhone, grok: true, grokState: "starting", grokError: null, grokTakeOverAs: null };
  window.setTimeout(() => {
    if (demoPhone.grokState !== "starting") return;
    demoPhone = { ...demoPhone, grokState: "connected" };
    phoneChanged();
  }, 1200);
}
/** Each thread's side chat, kept while the preview is open, as the app keeps them on disk. */
const sideChats = new Map<string, SideExchange[]>();
const sideListeners = new Set<(chat: SideChat) => void>();
const sideChanged = (threadId: string) =>
  sideListeners.forEach((listener) => listener({ threadId, exchanges: structuredClone(sideChats.get(threadId) ?? []) }));
const sameApp = (a: ComputerApp, b: ComputerApp) => a.id.toLowerCase() === b.id.toLowerCase() || a.name.toLowerCase() === b.name.toLowerCase();
/** As apps.rs words a step Ruddy let go ahead in an app. */
const appStep = (at: number, app: string, summary: string): Item => ({ kind: "tool", id: id(), at, name: "App", summary, state: "ok", app });

/** A spec written somewhere else and pasted in, for the sample thread that starts with one. */
const SPEC_PASTE = `# Settings export and import

Add a way to move Ruddy’s settings to another Mac.
Nothing leaves the Mac unless the user saves the file.

## Export
- Settings › General gets “Export settings…”
- Saves one JSON file:
  - agents on or off, in the order shown
  - default model and reasoning per agent
  - access mode, theme, sidebar and review widths
- Never writes sign-ins, keys or tokens
- Suggested name: ruddy-settings-2026-11-29.json

## Import
- “Import settings…” opens a file picker
- Before applying, list what will change:
    Theme: system → dark
    Codex: off → on
- Keys Ruddy doesn’t know are skipped and named
- A file from a newer Ruddy is refused, saying
  which version wrote it

## Not now
- Syncing between Macs
- Threads, projects or pictures

## Checks
- Round trip: export, wipe, import, compare
- No sign-in or key ever appears in the file
- A newer file is refused with its version
- Unknown keys are listed, the rest applied`;
kept.set("m-paste", [
  { kind: "text", name: "Pasted text", mediaType: "text/plain", data: SPEC_PASTE, detail: lines(SPEC_PASTE), thumb: null },
]);

// Files the Page tab opens, by the end of their path, and what a message carried.
const DEMO_DOC = `---
name: preview
status: draft
---

# Opening files in Ruddy

A click on a file shows it in the **Page** tab, beside the thread. Hold ⌘ to open it in its app.

| File | Shown as |
| --- | --- |
| \`.md\` | A document, or its source |
| \`.ts\`, \`.json\`, \`.log\` | Code, with line numbers |
| \`.png\`, \`.svg\` | A picture that zooms |

- [The code that does it](../src/preview.ts)
- [A picture](../shots/composer-running.png)
- [A file outside the project](~/notes/private.md)

\`\`\`ts
showPage({ kind: "preview", path });
\`\`\`
`;
const DEMO_CODE = `/* A file drawn in the Page tab,
   by Ruddy itself. */
import { showPage } from "./pages";

export type Kind = "markdown" | "text" | "image";

/** How the tab draws a file of this name. */
export function kindOf(path: string): Kind | null {
  const ending = path.split(".").pop()?.toLowerCase();
  if (ending === "md") return "markdown";
  return ending === "png" ? "image" : ending ? "text" : null;
}

export const open = (path: string) => showPage({ kind: "preview", path });
`;
const DEMO_FILES: Record<string, string> = {
  "docs/preview.md": DEMO_DOC,
  "src/preview.ts": DEMO_CODE,
  "logs/build.log": Array.from({ length: 12_000 }, (_, n) => `[${String(n).padStart(5, "0")}] compiled module ${n % 211} in ${(n * 37) % 90} ms`).join("\n"),
};

/** A PDF of one page, written by hand. */
function demoPdf(words: string): string {
  const draw = `BT /F1 28 Tf 60 700 Td (${words}) Tj ET`;
  const objects = [
    "<</Type/Catalog/Pages 2 0 R>>",
    "<</Type/Pages/Kids[3 0 R]/Count 1>>",
    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
    `<</Length ${draw.length}>>stream\n${draw}\nendstream`,
    "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
  ];
  let pdf = "%PDF-1.4\n";
  const at = objects.map((object, n) => {
    const from = pdf.length;
    pdf += `${n + 1} 0 obj${object}endobj\n`;
    return from;
  });
  const table = at.map((from) => `${String(from).padStart(10, "0")} 00000 n \n`).join("");
  return `${pdf}xref\n0 6\n0000000000 65535 f \n${table}trailer<</Size 6/Root 1 0 R>>\nstartxref\n${pdf.length}\n%%EOF`;
}
const DEMO_SHOT = '<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="800"><rect width="1200" height="800" fill="#fff8e8"/><circle cx="600" cy="400" r="220" fill="#e9b949"/></svg>';
kept.set("m-files", [
  { kind: "image", name: "sun.svg", mediaType: "image/svg+xml", data: btoa(DEMO_SHOT), detail: "", thumb: null },
  { kind: "pdf", name: "brief.pdf", mediaType: "application/pdf", data: btoa(demoPdf("What to build")), detail: "1 page", thumb: null },
  { kind: "text", name: "notes.md", mediaType: "text/markdown", data: DEMO_DOC, detail: lines(DEMO_DOC), thumb: null },
  { kind: "file", name: "hello.mp3", mediaType: "audio/mpeg", data: "/Users/you/Music/hello.mp3", detail: "Sound · 41 KB", thumb: null },
  { kind: "file", name: "budget.xlsx", mediaType: "", data: "/Users/you/Documents/budget.xlsx", detail: "File · 18 KB", thumb: null },
]);

// What the tour's commands printed, by step: the preview keeps no files.
const printed = new Map<string, string>();
const FAILED_TEST = `   Compiling router v0.4.2 (/Users/you/code/ruddy-app/router)
    Finished \`test\` profile [unoptimized + debuginfo] target(s) in 3.91s
     Running unittests src/lib.rs (target/debug/deps/router-5c1f0e2a9b8d7e61)

running 14 tests
test rules::tests::a_rule_without_a_window_falls_back ... ok
test rules::tests::an_empty_config_routes_nothing ... ok
test rules::tests::the_first_match_wins ... ok
test rules::tests::windows_are_read_in_minutes ... FAILED
test config::tests::defaults_are_filled_in ... ok
test config::tests::unknown_keys_are_listed ... ok

failures:

---- rules::tests::windows_are_read_in_minutes stdout ----
thread 'rules::tests::windows_are_read_in_minutes' panicked at router/src/rules.rs:212:9:
assertion \`left == right\` failed
  left: 300
 right: 5

failures:
    rules::tests::windows_are_read_in_minutes

test result: FAILED. 13 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s

error: test failed, to rerun pass \`-p router --lib\``;
const PASSED_TEST = `    Finished \`test\` profile [unoptimized + debuginfo] target(s) in 0.42s
     Running unittests src/lib.rs (target/debug/deps/router-5c1f0e2a9b8d7e61)

running 14 tests
test config::tests::defaults_are_filled_in ... ok
test config::tests::unknown_keys_are_listed ... ok
test rules::tests::a_rule_without_a_window_falls_back ... ok
test rules::tests::an_empty_config_routes_nothing ... ok
test rules::tests::the_first_match_wins ... ok
test rules::tests::windows_are_read_in_minutes ... ok
test rules::tests::windows_are_read_in_seconds_when_marked ... ok
test window::tests::a_window_of_zero_is_refused ... ok
test window::tests::minutes_and_seconds_are_told_apart ... ok
test window::tests::the_window_moves_with_the_clock ... ok
test window::tests::two_windows_overlap_by_their_ends ... ok
test window::tests::windows_are_kept_in_order ... ok
test window::tests::windows_of_a_day_wrap_at_midnight ... ok
test window::tests::windows_say_when_they_close ... ok

test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

   Doc-tests router

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`;

/** A command step of the tour, with what it printed kept for its card. */
function ran(at: number, command: string, output: string, run: Omit<Ran, "command" | "bytes">): Extract<Item, { kind: "tool" }> {
  const step = id();
  if (output) printed.set(step, output);
  const state = run.code === 0 ? "ok" : "error";
  return { kind: "tool", id: step, at, name: "Bash", summary: `Ran ${command}`, state, run: { command, bytes: output.length, ...run } };
}

// What the tour's Claude Code steps read, changed and returned, by step (details.rs reads Claude Code's record).
const detailed = new Map<string, Detail>();

/** A step of the tour with what opening it shows. */
function seen(at: number, name: string, summary: string, detail: Detail, marks?: Marks): Extract<Item, { kind: "tool" }> {
  const step = id();
  detailed.set(step, detail);
  return { kind: "tool", id: step, at, name, summary, state: "ok", ...(marks && { marks }) };
}

/** A helper's own step, with what opening it shows. */
function inner(name: string, summary: string, detail: Detail, marks?: Marks): HelperItem {
  const step = id();
  detailed.set(step, detail);
  return { kind: "step", id: step, name, summary, state: "ok", ...(marks && { marks }) };
}

const projects: Project[] = [
  { id: "p-ruddy", name: "ruddy-app", path: "/Users/you/code/ruddy-app", addedAt: now },
  { id: "p-api", name: "api-gateway", path: "/Users/you/code/api-gateway", addedAt: now },
  { id: "p-docs", name: "docs-site", path: "/Users/you/code/docs-site", addedAt: now },
  { id: "p-infra", name: "infra-scripts", path: "/Users/you/code/infra-scripts", addedAt: now },
];

function thread(partial: Partial<Thread> & Pick<Thread, "id" | "projectId" | "title">): Thread {
  const made: Thread = {
    agent: "claude",
    sessionId: null,
    model: "claude-opus-5-5",
    parentId: null,
    createdAt: partial.items?.[0]?.at ?? partial.lastActiveAt ?? Date.now(),
    lastActiveAt: now,
    status: "idle",
    items: [],
    ...partial,
  };
  // As in the app: each message after the first says where the turn before it ended, so a fork can be cut there.
  let asked = 0;
  for (const item of made.items) {
    if (item.kind === "user" && !item.followUp && asked++ > 0) item.after ??= `${made.id}-turn-${asked - 1}`;
  }
  return made;
}

/** As in the app, in short: what a fork takes along, cut before a message, or before the turn under way. */
function cutOf(parent: Thread, at: string | null): { items: Item[]; text: string; at: string | null } {
  const busy = parent.status === "working" || parent.status === "waiting";
  const read = parent.items.flatMap((item, index) => (item.kind === "user" && !item.followUp ? [index] : []));
  let before = parent.items.length;
  let text = "";
  if (at) {
    const index = parent.items.findIndex((item) => item.kind === "user" && !item.followUp && item.id === at);
    const asked = parent.items[index];
    if (!asked || asked.kind !== "user") throw "That message has not reached the agent, so there is nothing to fork from.";
    before = index;
    text = asked.text;
  }
  if (busy && read.length > 0) before = Math.min(before, read[read.length - 1]);
  const items = structuredClone(parent.items.slice(0, before)).filter((item) => !(item.kind === "user" && item.followUp));
  for (const item of items) if (item.kind === "approval" && item.state === "pending") item.state = "expired";
  if (!items.some((item) => item.kind === "user")) {
    throw busy && !at
      ? "Its first turn is still under way, so there is nothing to fork yet."
      : "Nothing comes before this message, so there is nothing to fork.";
  }
  const cutBefore = parent.items[before];
  return { items, text, at: at ?? (cutBefore?.kind === "user" ? cutBefore.id : null) };
}

// Long samples, so the preview shows how replies, steps and plans are drawn.

const TOUR_REPLY = [
  "Here's how routing stands now:",
  "",
  "- **Rules:** `router/rules.rs` continues a thread when you reply inside the window.",
  "- **Setting:** the window is now `resume_window_min`, with a default of `5`.",
  "- **Tests:** 12 pass. One is skipped until worktrees land.",
  "",
  "## What changed",
  "",
  "| File | Change | Lines |",
  "|---|---|---:|",
  "| `router/rules.rs` | reads the window from the config | +2 −1 |",
  "| `router/config.rs` | new `resume_window_min` field | +4 |",
  "",
  "The rule itself is short:",
  "",
  "```rust",
  "// A prompt sent soon after the last message stays in that thread.",
  "let window = Duration::from_secs(cfg.resume_window_min * 60);",
  "if last.idle() < window {",
  '    return Route::resume(last.id, "sent a few minutes after the last message");',
  "}",
  "```",
  "",
  "To run the tests yourself:",
  "",
  "```bash",
  "cargo test -p router -- --nocapture",
  "```",
  "",
  "### Next steps",
  "",
  "1. **Review the diff** in the panel on the right.",
  "2. **Pick the default.** Five minutes is a guess; see how [`Duration`](https://doc.rust-lang.org/std/time/struct.Duration.html) rounds if you want seconds.",
  "3. **Clean up:**",
  "   - remove the old `WINDOW_MIN` constant",
  "   - add a line to the README",
  "",
  "> Nothing is committed yet.",
].join("\n");

const LONG_ASK = [
  "Thanks. Before I review, a few notes on how I want the window to behave:",
  "",
  "- it should count from the last message of either side, not just mine",
  "- a thread that is waiting on an approval should never time out",
  "- branching a thread should not reset the clock on the original",
  "- the setting should live in the project, not in my home folder",
  "- five minutes feels short when I step away to read a diff",
  "- ten minutes feels long when I switch tasks quickly",
  "",
  "Is any of that different from what you built?",
].join("\n");

const PLAN = [
  "# Per-project resume window",
  "",
  "## Goal",
  "",
  "Let each project set how long a thread stays open to follow-ups.",
  "",
  "## Steps",
  "",
  "1. Add `resume_window_min` to `ProjectConfig`, defaulting to the global value.",
  "2. Read it in `router/rules.rs` in place of the global setting.",
  "3. Skip the window while a thread is waiting on an approval.",
  "4. Show the value in the route chip's reason, for example *sent 3 min after the last message*.",
  "",
  "## Files",
  "",
  "| File | Change |",
  "|---|---|",
  "| `router/config.rs` | new field and default |",
  "| `router/rules.rs` | read the per-project value |",
  "| `store.rs` | save it with the project |",
  "",
  "## Checks",
  "",
  "```bash",
  "cargo test -p router",
  "```",
  "",
  "- [x] No change to saved threads",
  "- [ ] Migration for projects saved before this setting",
  "",
  "## Left out",
  "",
  "A picker in the interface. That can follow once the rule is proven.",
].join("\n");

const CODEX_PLAN = [
  "# Check the version before a release",
  "",
  "## Summary",
  "",
  "`scripts/release.ts` stops early when the version in `package.json` is already published.",
  "",
  "## Changes",
  "",
  "- Read the version next to `--tag` in `parseArgs`.",
  "- Ask the registry for it with `npm view`, and stop with a clear message when it is there.",
  "- Leave `--dry-run` as it is: it lists the files and checks nothing.",
  "",
  "## Check",
  "",
  "- `npm run release` on a published version stops before the build.",
  "- A new version releases as before.",
].join("\n");

/** What Ruddy's backend puts under a plan of Codex's, whose picker says Plan and not the access. */
const CODEX_PLAN_NOTE =
  "Approved, Codex carries the plan out in Auto: it works inside this project and asks before going outside it or online.";

const threads: Thread[] = [
  // Claude Code's thinking, a helper's own steps, and what each step read or changed (details.rs).
  thread({
    id: "t-see",
    projectId: "p-ruddy",
    title: "Equipment engine",
    createdAt: now - 7 * MIN,
    status: "working",
    lastActiveAt: now,
    items: [
      { kind: "user", id: id(), at: now - 7 * MIN, text: "Make one engine for weapons and armour, and keep the shop prices the same." },
      { kind: "thought", id: id(), at: now - 7 * MIN + 6_000, ms: 6_000, text: "The shop has its own copy of the armour numbers, so moving the maths could change prices without anyone noticing. Before writing anything I need every place that adds damage or armour. combat.ts is big; a helper can sweep it while I read the shop." },
      { kind: "text", id: id(), at: now - 7 * MIN + 8_000, text: "Reading the shop and the equipment engine before moving anything into one place." },
      seen(now - 7 * MIN + 10_000, "Read", "Read src/game/shop.ts", { type: "read", path: "src/game/shop.ts", from: 12, total: 86, cut: false, lines: [
        "export const ARMOUR_PRICES = {",
        "  leather: { defence: 2, price: 40 },",
        "  chain:   { defence: 5, price: 120 },",
        "  plate:   { defence: 9, price: 300 },",
        "};",
        "",
        "export function priceOf(item: Item) {",
        "  return ARMOUR_PRICES[item.kind]?.price ?? item.base;",
        "}",
      ] }, { lines: 9 }),
      seen(now - 7 * MIN + 12_000, "Agent", "Started a helper: Find every place damage or armour is added", { type: "helper", running: false,
        task: "Find every place in src/game that adds weapon damage or armour defence. List file:line and the expression.",
        items: [
          inner("Bash", "Ran grep -n \"damage +=\" -r src/game", { type: "text", cut: false, text: "src/game/combat.ts:88:    damage += weapon.power * 1.5;\nsrc/game/combat.ts:141:    damage += crit ? weapon.power : 0;\nsrc/game/enemy.ts:37:    damage += this.level * 2;" }),
          inner("Read", "Read src/game/combat.ts", { type: "read", path: "src/game/combat.ts", from: 84, total: 212, cut: false, lines: [
            "function hit(attacker: Unit, target: Unit, weapon: Weapon) {",
            "  let damage = attacker.strength;",
            "  if (weapon) {",
            "    damage += weapon.power * 1.5;",
            "  }",
          ] }, { lines: 5 }),
          { kind: "note", text: "combat.ts reads armour in one place too." },
          inner("Read", "Read src/game/enemy.ts", { type: "read", path: "src/game/enemy.ts", from: 30, total: 64, cut: false, lines: ["  attack(target: Unit) {", "    let damage = this.base;", "    damage += this.level * 2;"] }, { lines: 3 }),
        ],
        said: "Damage is added in 3 places (combat.ts:88, combat.ts:141, enemy.ts:37). Armour defence is read in combat.ts:96 and copied as numbers in shop.ts:13–15.",
      }, { steps: 3 }),
      { kind: "text", id: id(), at: now - 4 * MIN, text: "The helper found damage added in three places and the armour numbers copied in the shop. Moving them into `bonus.ts`." },
      seen(now - 3 * MIN, "Write", "Wrote src/game/bonus.ts", { type: "diff", path: "src/game/bonus.ts", added: 9, removed: 0, cut: false, hunks: [{ oldStart: 0, newStart: 1, lines: [
        "+export const ARMOUR = {", "+  leather: 2,", "+  chain: 5,", "+  plate: 9,", "+};", "+",
        "+export function applyBonus(base: number, weapon?: Weapon) {", "+  return weapon ? base + weapon.power * 1.5 : base;", "+}",
      ] }] }, { added: 9, removed: 0 }),
      seen(now - 3 * MIN + 4_000, "Edit", "Edited src/game/combat.ts", { type: "diff", path: "src/game/combat.ts", added: 1, removed: 4, cut: false, hunks: [{ oldStart: 85, newStart: 85, lines: [
        " function hit(attacker: Unit, target: Unit, weapon: Weapon) {",
        "-  let damage = attacker.strength;", "-  if (weapon) {", "-    damage += weapon.power * 1.5;", "-  }",
        "+  let damage = applyBonus(attacker.strength, weapon);",
      ] }] }, { added: 1, removed: 4 }),
      seen(now - 2 * MIN, "Edit", "Edited src/game/shop.ts", { type: "diff", path: "src/game/shop.ts", added: 3, removed: 3, cut: false, hunks: [{ oldStart: 13, newStart: 13, lines: [
        "-  leather: { defence: 2, price: 40 },", "-  chain:   { defence: 5, price: 120 },", "-  plate:   { defence: 9, price: 300 },",
        "+  leather: { defence: ARMOUR.leather, price: 40 },", "+  chain:   { defence: ARMOUR.chain, price: 120 },", "+  plate:   { defence: ARMOUR.plate, price: 300 },",
      ] }] }, { added: 3, removed: 3 }),
      { kind: "text", id: id(), at: now - 1 * MIN, text: "Now running the tests on all three." },
      { kind: "tool", id: id(), at: now - 30_000, name: "Bash", summary: "Ran npm test", state: "running", run: { command: "npm test" } },
    ],
  }),
  // A thread with pages: a file the agent wrote, an artifact it published, and a link to a local server.
  thread({
    id: "t-page",
    projectId: "p-ruddy",
    title: "Remote P2P explainer",
    lastActiveAt: now - 2 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 3 * MIN, text: "Publish the connection explainer so I can share it." },
      {
        kind: "tool",
        id: id(),
        at: now - 3 * MIN + 9_000,
        name: "Write",
        summary: "Wrote docs/remote/preview.html",
        state: "ok",
        page: { kind: "file", path: "/Users/you/code/ruddy-app/docs/remote/preview.html" },
      },
      {
        kind: "tool",
        id: id(),
        at: now - 3 * MIN + 31_000,
        name: "Artifact",
        summary: "Published Remote P2P explainer",
        state: "ok",
        page: {
          kind: "artifact",
          url: "https://claude.ai/artifact/Hq7Zr2Vt9KpXw3NdB5yLmA",
          title: "Remote P2P · how the phone finds the laptop",
          version: 2,
        },
      },
      {
        kind: "text",
        id: id(),
        at: now - 2 * MIN,
        text: "The explainer is published. It walks through the three routes a phone can take to reach the laptop, in the order the harness tries them. The draft is also running at http://localhost:5173/remote if you want to see it with the site's own styles.",
      },
    ],
  }),
  thread({
    id: "t-tour",
    projectId: "p-ruddy",
    title: "Where routing stands",
    lastActiveAt: now - 4 * MIN,
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 8 * MIN,
        text: "Where does routing stand after the window change?",
      },
      { kind: "text", id: id(), at: now - 8 * MIN + 4_000, text: "I'll read the rule and its config, then run the tests." },
      { kind: "tool", id: id(), at: now - 8 * MIN + 6_000, name: "Read", summary: "Read router/rules.rs", state: "ok" },
      { kind: "tool", id: id(), at: now - 8 * MIN + 8_000, name: "Read", summary: "Read router/config.rs", state: "ok" },
      { kind: "tool", id: id(), at: now - 8 * MIN + 11_000, name: "Grep", summary: "Searched for WINDOW_MIN", state: "ok" },
      ran(now - 8 * MIN + 20_000, "cargo test -p router", FAILED_TEST, { code: 101, ms: 6_840 }),
      ran(now - 8 * MIN + 27_000, "git status --short", "", { code: 0, ms: 38 }),
      { kind: "text", id: id(), at: now - 8 * MIN + 31_000, text: "The first run failed on a stale build. Running it again with `--nocapture`." },
      ran(now - 8 * MIN + 33_000, "cargo test -p router -- --nocapture && cargo clippy -p router --all-targets -- -D warnings && git diff --stat HEAD~1 -- router/src/rules.rs router/src/window.rs", PASSED_TEST, { code: 0, ms: 2_410 }),
      { kind: "text", id: id(), at: now - 8 * MIN + 72_000, text: TOUR_REPLY },
      { kind: "user", id: id(), at: now - 5 * MIN, text: LONG_ASK },
      {
        kind: "text",
        id: id(),
        at: now - 4 * MIN,
        text: "Two of those differ: the clock counts **your** messages only, and the setting is global. The rest already holds.",
      },
    ],
  }),
  // A reply here sets the agent working again: its words come a few at a time, as Claude Code's and Codex's do.
  thread({
    id: "t-limit",
    projectId: "p-ruddy",
    title: "Headers on 429s",
    lastActiveAt: now - 40 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 44 * MIN, text: "Where does the API send its 429s from?" },
      { kind: "tool", id: id(), at: now - 44 * MIN + 3_000, name: "Grep", summary: "Searched for 429", state: "ok" },
      { kind: "tool", id: id(), at: now - 44 * MIN + 6_000, name: "Read", summary: "Read src/middleware/limit.ts", state: "ok" },
      { kind: "tool", id: id(), at: now - 44 * MIN + 9_000, name: "Read", summary: "Read src/server.ts", state: "ok" },
      {
        kind: "text",
        id: id(),
        at: now - 43 * MIN,
        text:
          "From `src/middleware/limit.ts`. The limiter counts requests per key in a one-minute window, and answers 429 with no headers at all.\n\n" +
          "- Each key has its own count, kept in memory.\n- The window starts again at the top of every minute.\n- `src/server.ts` puts the limiter in front of every route but `/health`.\n\n" +
          "So a client that is told 429 has no way to know how long to wait, and most of them retry at once.",
      },
    ],
  }),
  // Steps that returned pictures: screenshots, and an image file the agent read. A reply here sets it looking again.
  thread({
    id: "t-arrow",
    projectId: "p-ruddy",
    title: "Send arrow in dark mode",
    lastActiveAt: now - 10 * MIN + 52_000,
    items: [
      { kind: "user", id: id(), at: now - 12 * MIN, text: "The send arrow disappears in dark mode." },
      { kind: "tool", id: id(), at: now - 12 * MIN + 4_000, name: "Read", summary: "Read src/components/Composer.tsx", state: "ok" },
      { kind: "tool", id: id(), at: now - 12 * MIN + 7_000, name: "Grep", summary: "Searched for --text", state: "ok" },
      { kind: "tool", id: id(), at: now - 12 * MIN + 15_000, name: "Edit", summary: "Edited src/composer.css", state: "ok" },
      // The run's own browser (browser.rs): the agent looks up its tools, opens the app and looks at it.
      { kind: "tool", id: id(), at: now - 12 * MIN + 17_000, name: "ToolSearch", summary: "Looked up tools", state: "ok" },
      {
        kind: "tool",
        id: id(),
        at: now - 12 * MIN + 19_000,
        name: "mcp__ruddy-browser__browser_navigate",
        summary: "Opened localhost:1420",
        state: "ok",
      },
      {
        kind: "tool",
        id: id(),
        at: now - 12 * MIN + 22_000,
        name: "mcp__ruddy-browser__browser_take_screenshot",
        summary: "Took a screenshot localhost:1420",
        state: "ok",
        pictures: [sample("composer-light.jpg", 61)],
      },
      {
        kind: "tool",
        id: id(),
        at: now - 12 * MIN + 26_000,
        name: "mcp__ruddy-browser__browser_emulate_media",
        summary: "Switched the page to dark",
        state: "ok",
      },
      {
        kind: "tool",
        id: id(),
        at: now - 12 * MIN + 29_000,
        name: "mcp__ruddy-browser__browser_take_screenshot",
        summary: "Took a screenshot localhost:1420",
        state: "ok",
        pictures: [sample("composer-dark.jpg", 57)],
      },
      {
        kind: "text",
        id: id(),
        at: now - 12 * MIN + 38_000,
        text: "The arrow was drawn in `--text`, which turns cream in dark mode and vanished on the mustard button. It now uses `--on-primary`, which stays dark brown in both themes.",
      },
      {
        kind: "user",
        id: id(),
        at: now - 10 * MIN,
        text: "Does the stop button have the same problem while a turn runs?",
      },
      { kind: "text", id: id(), at: now - 10 * MIN + 3_000, text: "It is drawn differently from the send arrow. I'll compare it with the mock first." },
      { kind: "tool", id: id(), at: now - 10 * MIN + 5_000, name: "Read", summary: "Read src/styles.css", state: "ok" },
      { kind: "tool", id: id(), at: now - 10 * MIN + 8_000, name: "Grep", summary: "Searched for .halt", state: "ok" },
      {
        kind: "tool",
        id: id(),
        at: now - 10 * MIN + 12_000,
        name: "Read",
        summary: "Read mocks/composer-running.png",
        state: "ok",
        pictures: [sample("composer-running.png", 249, 1500, 912)],
      },
      {
        kind: "text",
        id: id(),
        at: now - 10 * MIN + 18_000,
        text: "The mock has a plain outlined button. Now the real one, in both themes, while a turn runs.",
      },
      {
        kind: "tool",
        id: id(),
        at: now - 10 * MIN + 19_000,
        name: "mcp__ruddy-browser__browser_navigate",
        summary: "Opened localhost:1420",
        state: "ok",
      },
      {
        kind: "tool",
        id: id(),
        at: now - 10 * MIN + 21_000,
        name: "mcp__ruddy-browser__browser_type",
        summary: "Typed in Message box",
        state: "ok",
      },
      { kind: "tool", id: id(), at: now - 10 * MIN + 22_000, name: "mcp__ruddy-browser__browser_click", summary: "Clicked Send", state: "ok" },
      {
        kind: "tool",
        id: id(),
        at: now - 10 * MIN + 24_000,
        name: "mcp__ruddy-browser__browser_take_screenshot",
        summary: "Took a screenshot localhost:1420",
        state: "ok",
        pictures: [sample("window-dark.jpg", 64)],
      },
      {
        kind: "tool",
        id: id(),
        at: now - 10 * MIN + 33_000,
        name: "mcp__ruddy-browser__browser_take_screenshot",
        summary: "Took a screenshot of Stop and Send buttons",
        state: "ok",
        pictures: [sample("buttons-dark.jpg", 22, 640, 400)],
      },
      {
        kind: "tool",
        id: id(),
        at: now - 10 * MIN + 37_000,
        name: "mcp__ruddy-browser__browser_emulate_media",
        summary: "Switched the page to light",
        state: "ok",
      },
      {
        kind: "tool",
        id: id(),
        at: now - 10 * MIN + 41_000,
        name: "mcp__ruddy-browser__browser_take_screenshot",
        summary: "Took a screenshot of Stop and Send buttons",
        state: "ok",
        pictures: [sample("buttons-light.jpg", 24, 640, 400)],
      },
      {
        kind: "text",
        id: id(),
        at: now - 10 * MIN + 52_000,
        text: "No, the stop button is fine. Its square is drawn in `--text` on a plain button, so it shows in both themes, and it matches the mock.",
      },
    ],
  }),
  thread({
    id: "t-plan",
    projectId: "p-ruddy",
    title: "Per-project resume window",
    status: "waiting",
    lastActiveAt: now - 30_000,
    items: [
      { kind: "user", id: id(), at: now - 2 * MIN, text: "Plan a per-project version of the resume window." },
      { kind: "tool", id: id(), at: now - 110_000, name: "Read", summary: "Read router/config.rs", state: "ok" },
      { kind: "tool", id: id(), at: now - 100_000, name: "Read", summary: "Read router/rules.rs", state: "ok" },
      { kind: "tool", id: id(), at: now - 90_000, name: "Read", summary: "Read store.rs", state: "ok" },
      {
        kind: "approval",
        id: id(),
        at: now - 30_000,
        tool: "ExitPlanMode",
        title: "Claude Code has a plan",
        detail: PLAN,
        canAlways: false,
        plan: true,
        state: "pending",
      },
    ],
  }),
  thread({
    id: "t-ask",
    projectId: "p-ruddy",
    title: "Sticker icons in the picker",
    status: "waiting",
    lastActiveAt: now - 20_000,
    items: [
      { kind: "user", id: id(), at: now - 2 * MIN, text: "Make the manager picker's icons match the rest of the app." },
      { kind: "tool", id: id(), at: now - 100_000, name: "Read", summary: "Read src/components/Icon.tsx", state: "ok" },
      { kind: "tool", id: id(), at: now - 30_000, name: "AskUserQuestion", summary: "Asked you", state: "running" },
      {
        kind: "approval",
        id: id(),
        at: now - 20_000,
        tool: "AskUserQuestion",
        title: "Claude Code asks",
        detail: "Which icons should be redrawn?\nWhere should they go?",
        canAlways: false,
        plan: false,
        ask: {
          questions: [
            {
              question: "Which icons should be redrawn?",
              header: "Icons",
              multiSelect: false,
              options: [
                { label: "Button and row icons", description: "Search, back, check, gauge, bolt, bubble, wand, plus, carets." },
                { label: "Only the chips", description: "Leave the rows as they are." },
              ],
            },
            {
              question: "Where should they go?",
              header: "Where",
              multiSelect: true,
              options: [
                { label: "Manager tab", description: "" },
                { label: "Model picker", description: "" },
                { label: "Settings", description: "" },
              ],
            },
          ],
        },
        state: "pending",
      },
    ],
  }),
  thread({
    id: "t-window",
    projectId: "p-ruddy",
    title: "Router rules · 10 min window",
    parentId: "t-rules",
    status: "waiting",
    lastActiveAt: now - MIN,
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 3 * MIN,
        text: "Try the rules again with a 10 minute window, but keep the 5 minute version.",
      },
      { kind: "text", id: id(), at: now - 3 * MIN, text: "I'll make the window a setting so this copy can use 10 minutes." },
      { kind: "tool", id: id(), at: now - 2 * MIN, name: "Edit", summary: "Edited router/rules.rs", state: "ok" },
      { kind: "tool", id: id(), at: now - 2 * MIN, name: "Edit", summary: "Edited router/config.rs", state: "ok" },
      {
        kind: "text",
        id: id(),
        at: now - 2 * MIN,
        text: "The window is now a setting with a default of 5, and this copy sets it to 10. The original thread and its files are unchanged.",
      },
      {
        kind: "approval",
        id: id(),
        at: now - MIN,
        tool: "Bash",
        title: "Claude Code wants to run a command",
        detail: "cargo test -p router",
        canAlways: true,
        plan: false,
        state: "pending",
      },
    ],
  }),
  // A thread on Codex carried on from the phone: a turn done while Ruddy was away, and one under way
  // whose command the phone allowed first (`phone.rs`).
  thread({
    id: "t-phone",
    projectId: "p-ruddy",
    title: "Tidy the changelog",
    agent: "codex",
    model: "gpt-6.2-sol",
    status: "working",
    lastActiveAt: now - 1 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 50 * MIN, text: "Sort CHANGELOG.md by version, newest first." },
      { kind: "tool", id: id(), at: now - 50 * MIN, name: "Edit", summary: "Edited CHANGELOG.md", state: "ok" },
      { kind: "text", id: id(), at: now - 49 * MIN, text: "Sorted: 0.4.0 is on top now, and each version keeps its own notes." },
      { kind: "notice", id: id(), at: now - 20 * MIN, text: "While Ruddy was away" },
      { kind: "user", id: id(), at: now - 20 * MIN, text: "Add today's date to the 0.4.0 heading", by: "phone", device: "iPhone" },
      { kind: "tool", id: id(), at: now - 20 * MIN, name: "Edit", summary: "Edited CHANGELOG.md", state: "ok" },
      { kind: "text", id: id(), at: now - 19 * MIN, text: "The 0.4.0 heading now reads `## 0.4.0 · 2 December`." },
      { kind: "user", id: id(), at: now - 2 * MIN, text: "Check the links in it still work", by: "phone", device: "iPhone" },
      {
        kind: "approval",
        id: id(),
        at: now - 2 * MIN,
        tool: "Bash",
        title: "Codex wants to run a command",
        detail: "npx markdown-link-check CHANGELOG.md",
        canAlways: false,
        plan: false,
        state: "elsewhere",
      },
      { kind: "tool", id: id(), at: now - 1 * MIN, name: "Bash", summary: "Ran npx markdown-link-check CHANGELOG.md", state: "running" },
    ],
  }),
  // A thread on Codex, waiting on a command. Codex names its own "always", and says where it is kept.
  thread({
    id: "t-dry-run",
    projectId: "p-ruddy",
    title: "Add a dry run to the release script",
    agent: "codex",
    model: "gpt-6.2-sol",
    status: "waiting",
    lastActiveAt: now - 4 * MIN,
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 9 * MIN,
        text: "Add a --dry-run flag to scripts/release.ts that prints what it would publish.",
      },
      { kind: "tool", id: id(), at: now - 9 * MIN, name: "Read", summary: "Read scripts/release.ts", state: "ok" },
      { kind: "tool", id: id(), at: now - 8 * MIN, name: "Edit", summary: "Edited scripts/release.ts", state: "ok" },
      {
        kind: "text",
        id: id(),
        at: now - 8 * MIN,
        text: "`release.ts` now takes `--dry-run`: it builds, lists the files it would publish, and stops before it uploads anything.",
      },
      { kind: "user", id: id(), at: now - 5 * MIN, text: "Build it and try the dry run." },
      { kind: "tool", id: id(), at: now - 5 * MIN, name: "Read", summary: "Read package.json", state: "ok" },
      { kind: "tool", id: id(), at: now - 5 * MIN, name: "Read", summary: "Read scripts/release.ts", state: "ok" },
      { kind: "tool", id: id(), at: now - 5 * MIN, name: "Grep", summary: "Searched for dryRun", state: "ok" },
      {
        kind: "text",
        id: id(),
        at: now - 4 * MIN,
        text: "The build writes to `dist`, and this thread is read only, so I need your OK to run it.",
      },
      { kind: "tool", id: id(), at: now - 4 * MIN, name: "Bash", summary: "Ran npm run build", state: "running" },
      {
        kind: "approval",
        id: id(),
        at: now - 4 * MIN,
        tool: "Bash",
        title: "Codex wants to run a command",
        detail: "npm run build",
        canAlways: true,
        plan: false,
        alwaysLabel: "Always allow npm run build",
        alwaysNote:
          "Always is kept in Codex’s own rules, not in this project: commands that start with `npm run build` stop asking wherever you use Codex, your terminal included.",
        state: "pending",
      },
    ],
  }),
  // A thread on Codex using apps on the computer: Preview is allowed for the thread, so its steps went
  // ahead as lines, and QuickTime Player asks once, with the first step it would take.
  thread({
    id: "t-apps",
    projectId: "p-docs",
    title: "Check the walkthrough video",
    agent: "codex",
    model: "gpt-6.2-sol",
    status: "waiting",
    lastActiveAt: now - 1 * MIN,
    apps: [{ id: "com.apple.Preview", name: "Preview" }],
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 6 * MIN,
        text: "Look at the poster frame in Preview, then play static/walkthrough.mp4 in QuickTime Player and check the captions show at 0:42.",
      },
      {
        kind: "approval",
        id: id(),
        at: now - 6 * MIN + 4_000,
        tool: "mcp__cua_repl__get_app_state",
        title: "Codex wants to use Preview",
        detail: "Look at its window",
        canAlways: true,
        plan: false,
        app: "Preview",
        state: "allowed",
      },
      appStep(now - 5 * MIN, "Preview", "Looked at Preview"),
      appStep(now - 5 * MIN + 3_000, "Preview", "Clicked in Preview"),
      appStep(now - 5 * MIN + 6_000, "Preview", "Pressed a key in Preview"),
      appStep(now - 5 * MIN + 9_000, "Preview", "Looked at Preview"),
      {
        kind: "text",
        id: id(),
        at: now - 4 * MIN,
        text: "The poster frame is the title card, sharp at 1920 × 1080. Opening the video next.",
      },
      {
        kind: "approval",
        id: id(),
        at: now - 1 * MIN,
        tool: "mcp__cua_repl__press_key",
        title: "Codex wants to use QuickTime Player",
        detail: "Press a key",
        canAlways: true,
        plan: false,
        app: "QuickTime Player",
        state: "pending",
      },
    ],
  }),
  // A thread on DeepSeek Harness, waiting on a step outside the project. It asks for that one step, with a
  // reason of its own, and has no "always".
  thread({
    id: "t-gateway-token",
    projectId: "p-ruddy",
    title: "Rename the gateway token",
    agent: "dsh",
    model: "deepseek-account/deepseek-flash",
    status: "waiting",
    lastActiveAt: now - 3 * MIN,
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 5 * MIN,
        text: "Rename GATEWAY_TOKEN to GATEWAY_API_TOKEN here, and in the deploy script in ../infra-scripts.",
      },
      { kind: "tool", id: id(), at: now - 5 * MIN + 2_000, name: "Grep", summary: "Searched for GATEWAY_TOKEN", state: "ok" },
      { kind: "tool", id: id(), at: now - 5 * MIN + 4_000, name: "Edit", summary: "Edited src/lib/gateway.ts", state: "ok" },
      { kind: "tool", id: id(), at: now - 4 * MIN, name: "Read", summary: "Read /Users/you/code/infra-scripts/deploy.sh", state: "ok" },
      { kind: "tool", id: id(), at: now - 4 * MIN + 2_000, name: "Edit", summary: "Edited /Users/you/code/infra-scripts/deploy.sh", state: "error" },
      { kind: "tool", id: id(), at: now - 3 * MIN, name: "Edit", summary: "Edited /Users/you/code/infra-scripts/deploy.sh", state: "running" },
      {
        kind: "approval",
        id: id(),
        at: now - 3 * MIN,
        tool: "Edit",
        title: "DeepSeek Harness wants to change a file outside this project",
        detail: "/Users/you/code/infra-scripts/deploy.sh\n\nIts reason: The deploy script reads the token under its old name, and it is in another folder.",
        canAlways: false,
        plan: false,
        note: "Inside this project it works without asking. Each step outside it is asked for on its own: DeepSeek Harness has no Always.",
        state: "pending",
      },
    ],
  }),
  // A thread on DeepSeek Harness whose goal was stopped: the strip says so, and can carry it on.
  thread({
    id: "t-flaky-tests",
    projectId: "p-ruddy",
    title: "Get the flaky tests to pass",
    agent: "dsh",
    model: "deepseek-account/deepseek-v4-pro",
    status: "idle",
    lastActiveAt: now - 9 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 14 * MIN, text: "/goal every test passes three runs in a row" },
      { kind: "tool", id: id(), at: now - 14 * MIN + 3_000, name: "Bash", summary: "Ran npm test", state: "error" },
      {
        kind: "text",
        id: id(),
        at: now - 13 * MIN,
        text: "Two tests fail on some runs. Both wait on a real timer, so I am giving them a clock of their own.",
      },
      { kind: "tool", id: id(), at: now - 12 * MIN, name: "Edit", summary: "Edited src/lib/clock.test.ts", state: "ok" },
      { kind: "tool", id: id(), at: now - 10 * MIN, name: "Bash", summary: "Ran npm test", state: "ok" },
      { kind: "notice", id: id(), at: now - 9 * MIN, text: "Stopped." },
    ],
  }),
  // A thread on Antigravity whose last step was denied: Antigravity ends its turn there, and the step stays in sight.
  thread({
    id: "t-agy-denied",
    projectId: "p-ruddy",
    title: "Clean the build folder",
    agent: "agy",
    model: "gemini-4-neon",
    status: "idle",
    lastActiveAt: now - 6 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 8 * MIN, text: "The build folder is huge. Clean it up." },
      { kind: "tool", id: id(), at: now - 8 * MIN + 2_000, name: "Glob", summary: "Listed src-tauri/target", state: "ok" },
      {
        kind: "text",
        id: id(),
        at: now - 7 * MIN,
        text: "It is 19 GB of build output. Cargo makes it all again, so it can go.",
      },
      { kind: "tool", id: id(), at: now - 7 * MIN + 4_000, name: "Bash", summary: "Ran rm -rf src-tauri/target", state: "error" },
      {
        kind: "approval",
        id: id(),
        at: now - 7 * MIN + 5_000,
        tool: "Bash",
        title: "Antigravity wants to run a command",
        detail: "rm -rf src-tauri/target",
        canAlways: false,
        plan: false,
        state: "denied",
      },
      { kind: "notice", id: id(), at: now - 6 * MIN, text: "Antigravity ended the turn there." },
    ],
  }),
  // A thread on DeepSeek Harness in Plan: its plan is put up for review before anything is carried out.
  thread({
    id: "t-cache-plan",
    projectId: "p-ruddy",
    title: "Plan a cache for the model list",
    agent: "dsh",
    model: "deepseek-account/deepseek-v4-pro",
    status: "waiting",
    lastActiveAt: now - 2 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 4 * MIN, text: "Plan a cache for the model list, so the pickers open at once." },
      { kind: "tool", id: id(), at: now - 4 * MIN + 2_000, name: "Grep", summary: "Searched for agent_options", state: "ok" },
      { kind: "tool", id: id(), at: now - 3 * MIN, name: "Read", summary: "Read src/lib/options.ts", state: "ok" },
      {
        kind: "approval",
        id: id(),
        at: now - 2 * MIN,
        tool: "Plan",
        title: "DeepSeek Harness has a plan",
        detail:
          "# Cache the model list\n\n1. Keep what each agent last listed in `localStorage`, with when it was asked.\n2. Show the kept list at once, and ask the agent again behind it.\n3. Replace the list when the answer differs.\n4. Test: a kept list shows before the agent answers.",
        canAlways: false,
        plan: true,
        note: "Approved, DeepSeek Harness carries the plan out in This project: it works inside this project and asks before each step outside it.",
        state: "pending",
      },
    ],
  }),
  // A thread on Codex that ended its turn on a plan. Codex's turn is over; the card waits all the same.
  thread({
    id: "t-version-check",
    projectId: "p-ruddy",
    title: "Plan a version check for releases",
    agent: "codex",
    model: "gpt-6.2-sol",
    status: "waiting",
    lastActiveAt: now - 6 * MIN,
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 7 * MIN,
        text: "Plan a check in scripts/release.ts that stops when the version is already published.",
      },
      { kind: "tool", id: id(), at: now - 7 * MIN + 2_000, name: "Read", summary: "Read scripts/release.ts", state: "ok" },
      { kind: "tool", id: id(), at: now - 7 * MIN + 4_000, name: "Read", summary: "Read package.json", state: "ok" },
      { kind: "tool", id: id(), at: now - 7 * MIN + 6_000, name: "Grep", summary: "Searched for parseArgs", state: "ok" },
      {
        kind: "approval",
        id: id(),
        at: now - 7 * MIN + 12_000,
        tool: "Plan",
        title: "Codex has a plan",
        detail: CODEX_PLAN,
        canAlways: false,
        plan: true,
        note: CODEX_PLAN_NOTE,
        state: "pending",
      },
    ],
  }),
  thread({
    id: "t-rules",
    projectId: "p-ruddy",
    title: "Router rules",
    lastActiveAt: now - 12 * MIN,
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 14 * MIN,
        text: "Add a rule: if I reply within 5 minutes, keep me in the same thread.",
      },
      { kind: "tool", id: id(), at: now - 13 * MIN, name: "Edit", summary: "Edited router/rules.rs", state: "ok" },
      { kind: "text", id: id(), at: now - 12 * MIN, text: "Added. A prompt sent within 5 minutes of the last message continues that thread." },
    ],
  }),
  thread({
    id: "t-cards",
    projectId: "p-ruddy",
    title: "Session cards schema",
    lastActiveAt: now - 26 * 60 * MIN,
    items: [
      {
        kind: "user",
        id: id(),
        at: now - 26 * 60 * MIN,
        text: "What should a session card store so the router can match prompts?",
      },
      { kind: "text", id: id(), at: now - 26 * 60 * MIN, text: "A title, the goal, files touched, open questions and when it was last active." },
    ],
  }),
  thread({
    id: "t-rate",
    projectId: "p-api",
    title: "Rate limit headers",
    status: "working",
    lastActiveAt: now - 2 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 2 * MIN, text: "Return the standard rate limit headers on 429s." },
      { kind: "text", id: id(), at: now - 110_000, text: "Looking at how the limiter answers today." },
      { kind: "tool", id: id(), at: now - 100_000, name: "Grep", summary: "Searched for 429", state: "ok" },
      { kind: "tool", id: id(), at: now - 80_000, name: "Read", summary: "Read src/middleware/limit.ts", state: "ok" },
      { kind: "tool", id: id(), at: now - MIN, name: "Read", summary: "Read src/middleware/headers.ts", state: "running" },
    ],
  }),
  thread({
    id: "t-paste",
    projectId: "p-ruddy",
    // As in the app: a thread started with only a paste is named after its first words.
    title: "Settings export and import",
    lastActiveAt: now - 40 * MIN,
    items: [
      {
        kind: "user",
        id: "m-paste",
        at: now - 44 * MIN,
        text: "",
        attachments: [{ kind: "text", name: "Pasted text", detail: lines(SPEC_PASTE), thumb: null, preview: previewOf(SPEC_PASTE) }],
      },
      { kind: "tool", id: id(), at: now - 43 * MIN, name: "Edit", summary: "Edited src/components/Settings.tsx", state: "ok" },
      { kind: "tool", id: id(), at: now - 42 * MIN, name: "Write", summary: "Wrote src-tauri/src/settings.rs", state: "ok" },
      {
        kind: "text",
        id: id(),
        at: now - 40 * MIN,
        text: "Export and import are in. **Settings › General** now has **Export settings…**, which writes the agents’ switches, default models, reasoning, access mode, theme and pane widths to one JSON file. Sign-ins and keys stay out of it.",
      },
    ],
  }),
  // Files to open in the Page tab: what a message carried, and what a reply links to.
  thread({
    id: "t-files",
    projectId: "p-ruddy",
    title: "Open files beside the thread",
    lastActiveAt: now - 50 * MIN,
    items: [
      {
        kind: "user",
        id: "m-files",
        at: now - 52 * MIN,
        text: "Build this. The brief and a sketch are attached.",
        attachments: [
          { kind: "image", name: "sun.svg", detail: "", thumb: `data:image/svg+xml,${encodeURIComponent(DEMO_SHOT)}` },
          { kind: "pdf", name: "brief.pdf", detail: "1 page", thumb: null },
          { kind: "text", name: "notes.md", detail: lines(DEMO_DOC), thumb: null, preview: previewOf(DEMO_DOC) },
          { kind: "file", name: "hello.mp3", detail: "Sound · 41 KB", thumb: null },
          { kind: "file", name: "budget.xlsx", detail: "File · 18 KB", thumb: null },
        ],
      },
      {
        kind: "text",
        id: id(),
        at: now - 50 * MIN,
        text:
          "Done. The design is in [docs/preview.md](docs/preview.md) and the code in `src/preview.ts`.\n\n" +
          "- What it printed: [build.log](logs/build.log)\n- As a PDF: [report.pdf](docs/report.pdf)\n- A page: [index.html](site/index.html)\n" +
          "- The sheet: [budget.xlsx](docs/budget.xlsx)\n- Too long to show: [huge.log](logs/huge.log)\n- Here is how it looks: ![after](shots/composer-running.png)",
      },
    ],
  }),
  // As in the app: a turn that left a command running in the background is over all the same.
  thread({
    id: "t-load",
    projectId: "p-api",
    title: "Load test the limiter",
    lastActiveAt: now - 12 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 13 * MIN, text: "Run the load test against staging, and tell me how the limiter held up." },
      { kind: "tool", id: id(), at: now - 12 * MIN - 50_000, name: "Read", summary: "Read load/limit.js", state: "ok" },
      { kind: "tool", id: id(), at: now - 12 * MIN - 40_000, name: "Bash", summary: "Ran k6 run load/limit.js --out json=out/limit.json", state: "ok" },
      {
        kind: "text",
        id: id(),
        at: now - 12 * MIN,
        text: "The load test is running against staging. It takes about 20 minutes; I’ll read the results when it ends.",
      },
      {
        kind: "background",
        id: id(),
        at: now - 12 * MIN,
        task: "b7k2q9x1m",
        what: "Load test against staging",
        command: "k6 run load/limit.js --out json=out/limit.json",
        since: now - 12 * MIN - 40_000,
        state: "running",
      },
    ],
  }),
  // As in the app: when it ends, its card says so, and the agent takes a turn of its own to say what came of it.
  thread({
    id: "t-seed",
    projectId: "p-api",
    title: "Seed the staging database",
    lastActiveAt: now - 50 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 75 * MIN, text: "Seed staging with last week's anonymised data." },
      { kind: "tool", id: id(), at: now - 74 * MIN, name: "Bash", summary: "Ran ./scripts/seed.sh --env staging", state: "ok" },
      { kind: "text", id: id(), at: now - 74 * MIN + 20_000, text: "Seeding has started. It runs for a while; I’ll check the row counts when it’s done." },
      {
        kind: "background",
        id: id(),
        at: now - 74 * MIN + 20_000,
        task: "b2m8c4v0q",
        what: "Seed staging",
        command: "./scripts/seed.sh --env staging",
        since: now - 74 * MIN,
        state: "done",
        endedAt: now - 51 * MIN,
      },
      { kind: "woke", id: id(), at: now - 51 * MIN },
      { kind: "tool", id: id(), at: now - 51 * MIN + 10_000, name: "Bash", summary: "Ran psql $STAGING_URL -c 'select count(*) from orders'", state: "ok" },
      { kind: "text", id: id(), at: now - 50 * MIN, text: "Seeding finished in 23 minutes. Staging has 1.2 million orders and 48,000 accounts, the same as last week's export." },
    ],
  }),
  thread({ id: "t-docs", projectId: "p-docs", title: "Fix broken anchors", lastActiveAt: now - 3 * 24 * 60 * MIN }),
  thread({ id: "t-infra", projectId: "p-infra", title: "Rotate deploy keys", lastActiveAt: now - 15 * 24 * 60 * MIN }),
  // Archived 60 days ago, its logs cleaned 30 days later: steps keep their names, opening one shows the note.
  thread({
    id: "t-gutter",
    projectId: "p-ruddy",
    title: "Fix review gutter",
    lastActiveAt: now - 61 * 24 * 60 * MIN,
    archived: true,
    archivedAt: now - 60 * 24 * 60 * MIN,
    logsCleaned: true,
    items: [
      { kind: "user", id: id(), at: now - 61 * 24 * 60 * MIN, text: "The comment + sits over the line numbers in Review." },
      { kind: "tool", id: id(), at: now - 61 * 24 * 60 * MIN + 20_000, name: "Read", summary: "Read src/review.css", state: "ok" },
      { kind: "tool", id: id(), at: now - 61 * 24 * 60 * MIN + 40_000, name: "Edit", summary: "Edited src/components/Hunk.tsx", state: "ok" },
      {
        kind: "tool",
        id: id(),
        at: now - 61 * 24 * 60 * MIN + 60_000,
        name: "Bash",
        summary: "Ran npm test -- review",
        state: "ok",
        run: { command: "npm test -- review", bytes: 0, code: 0 },
      },
      { kind: "text", id: id(), at: now - 61 * 24 * 60 * MIN + 80_000, text: "Fixed. The gutter keeps its own column now and the + sits in it, so the numbers never hide behind it. Tests pass." },
    ],
  }),
  // Claude Code cleared this one's session after 30 days: opening it shows the banner above the box.
  thread({
    id: "t-story",
    projectId: "p-ruddy",
    title: "Trailer storyboard",
    lastActiveAt: now - 41 * 24 * 60 * MIN,
    items: [
      { kind: "user", id: id(), at: now - 41 * 24 * 60 * MIN, text: "Storyboard the 30-second trailer: six shots, one per feature." },
      {
        kind: "text",
        id: id(),
        at: now - 41 * 24 * 60 * MIN + 90_000,
        text: "Six shots are in `trailer/storyboard.md`, each with a frame size and a line of voice-over. Shot 4 is the tightest; say if it should breathe more.",
      },
    ],
  }),
];

/** Threads whose agent no longer has their session, until a new one is started. */
const expiredSessions = new Set(["t-story"]);

/** Storage as the sample has it, in bytes, and the rules (storage.rs keeps these in the app). */
const MB = 1_000_000;
let demoPolicy: RetentionPolicy = { autoArchiveDays: 30, cleanLogsDays: 30, autoDeleteDays: null };
let demoCleanable = { threads: 1348, bytes: 2_100 * MB };
const demoSizes = { threads: 420 * MB, outputs: 500 * MB, pictures: 1_300 * MB, attachments: 480 * MB };
/** What Clean up could take, by kind, from archived threads and from open ones not at work. */
const demoTake = {
  archived: { threads: 1348, outputs: 0, pictures: 900 * MB, attachments: 310 * MB },
  open: { threads: 190, outputs: 380 * MB, pictures: 260 * MB, attachments: 120 * MB },
};
type DemoTake = (typeof demoTake)["open"];
const demoCleanableOf = (parts: DemoTake[]): Cleanable => {
  // Archived outputs are kept in `demoCleanable`, which Clean archived logs also empties.
  const sum = (pick: (t: DemoTake) => number) => parts.reduce((n, t) => n + pick(t), 0);
  const outputsBytes = sum((t) => t.outputs) + (parts.includes(demoTake.archived) ? demoCleanable.bytes : 0);
  const picturesBytes = sum((t) => t.pictures);
  const attachmentsBytes = sum((t) => t.attachments);
  const threads = parts.reduce((n, t) => {
    const left = t === demoTake.archived ? demoCleanable.bytes + t.pictures + t.attachments : t.outputs + t.pictures + t.attachments;
    return left > 0 ? n + t.threads : n;
  }, 0);
  return { threads, outputsBytes, picturesBytes, attachmentsBytes };
};

// A thread Ruddy leads and the agents it asked, in a project of their own at the top (demoTeam.ts).
projects.unshift(duckProject(now));
threads.push(...duckThreads(now, id).map(thread));
// Antigravity's plans, checklists and walkthroughs, in the same project (demoAgy.ts).
threads.push(...agyPlanThreads(now, id).map(thread));
// Grok Build's, one with a plan that waits (demoGrok.ts).
threads.push(...grokThreads(now, id).map(thread));

// A film folder with no git: Review shows its media by when each file changed (git.rs folder_review).
// `?nogit=old` moves every file two days back, so Review opens on the latest day that has files.
const FILM_SHIFT =
  typeof location !== "undefined" && new URLSearchParams(location.search).get("nogit") === "old" ? 2 * 24 * 60 * MIN : 0;
const FILM_TURN = now - 25 * MIN;
projects.push({ id: "p-film", name: "moon-film", path: "/Users/you/Movies/moon-film", addedAt: now });
threads.push(
  thread({
    id: "t-film",
    projectId: "p-film",
    title: "Night sky shots for scene 6",
    agent: "codex",
    model: "gpt-6.2-astra",
    lastActiveAt: now - 2 * MIN,
    items: [
      { kind: "user", id: id(), at: FILM_TURN, text: "Draw the night sky shots for scene 6, then cut the rain under them." },
      { kind: "text", id: id(), at: now - 2 * MIN, text: "Scene 6 has four new sky shots, two cuts and the rain under them." },
    ],
  }),
);

// The Review panel's sample: a few kinds of change, with the files as they are
// now so "⋯ unmodified lines" can open, and stand-in pictures for the previews.

const RULES_NOW = [
  "//! The routing rules: which thread a new prompt belongs to.",
  "",
  "use crate::model::{Card, Route};",
  "use std::time::Duration;",
  "",
  "/// How a prompt was matched, for the chip under it.",
  "pub enum Why {",
  "    Recent,",
  "    Keywords(usize),",
  "    New,",
  "}",
  "",
  "pub struct Rules {",
  "    /// Minutes a thread stays open to follow-ups.",
  "    pub resume_window_min: u64,",
  "    pub min_shared_words: usize,",
  "}",
  "",
  "impl Default for Rules {",
  "    fn default() -> Self {",
  "        Rules { resume_window_min: 5, min_shared_words: 3 }",
  "    }",
  "}",
  "",
  "impl Rules {",
  "    pub fn decide(&self, cards: &[Card], prompt: &str) -> Option<(Route, Why)> {",
  "        let last = cards.iter().max_by_key(|c| c.last_active)?;",
  "        let window = Duration::from_secs(self.resume_window_min * 60);",
  '        log::debug!("resume window {}m", self.resume_window_min);',
  "        if last.idle() < window {",
  "            return Some((Route::resume(last), Why::Recent));",
  "        }",
  "        let best = cards",
  "            .iter()",
  "            .map(|c| (c, c.shared_words(prompt)))",
  "            .max_by_key(|(_, n)| *n)?;",
  "        if best.1 >= self.min_shared_words {",
  "            return Some((Route::resume(best.0), Why::Keywords(best.1)));",
  "        }",
  "        None",
  "    }",
  "}",
  "",
  "#[cfg(test)]",
  "mod tests {",
  "    use super::*;",
  "",
  "    #[test]",
  "    fn recent_threads_win() {",
  "        let rules = Rules::default();",
  "        assert_eq!(rules.resume_window_min, 5);",
  "    }",
  "}",
];

const CONFIG_NOW = [
  "//! Settings read from ~/.ruddy/config.toml.",
  "",
  "use serde::Deserialize;",
  "",
  "#[derive(Debug, Deserialize)]",
  "#[serde(default)]",
  "pub struct Config {",
  "    /// Minutes a thread stays open to follow-ups.",
  "    pub resume_window_min: u64,",
  "    pub model: Option<String>,",
  "}",
  "",
  "impl Default for Config {",
  "    fn default() -> Self {",
  "        Config {",
  "            resume_window_min: 5,",
  "            model: None,",
  "        }",
  "    }",
  "}",
];

const ROUTE_NOW = [
  'import type { Route } from "./types";',
  "",
  "/** Says where a prompt went, for the chip under it. */",
  "export function describe(route: Route): string {",
  '  if (route.action === "new") return "New thread";',
  '  return route.targetTitle ?? "Another thread";',
  "}",
];

const ROUTING_MD = [
  "# Routing",
  "",
  "Ruddy decides where each prompt goes, so you never pick a session.",
  "",
  "## The rules, in order",
  "",
  "1. A prompt sent within the resume window continues that thread.",
  "2. Otherwise it continues an older thread that shares enough words with it.",
  "3. Otherwise it starts a new thread.",
  "",
  "The window is 5 minutes unless `resume_window_min` says otherwise.",
  "",
  "## Moving a message",
  "",
  "Every routed message carries a chip that says where it went and why.",
  "Open it to move the message to another thread, or to a new one.",
  "",
  "## Not built yet",
  "",
  "- Asking a model when the rules cannot place a prompt.",
  "- Titles written by a model.",
  "",
  "See [the rules](../router/rules.rs) for the code.",
];

const README_NOW = [
  "# ruddy",
  "",
  "A small desktop app for coding agents, organised by project.",
  "",
  "## Getting started",
  "",
  "1. Install the agent CLIs you use and sign in to them.",
  "2. Open Ruddy and add a project folder.",
  "3. Start a thread and say what you want done.",
  "",
  "## Review",
  "",
  "Every change an agent makes shows up in **Review**, file by file.",
  "Comment on a line and send the comments back as your next message.",
  "",
  "## Licence",
  "",
  "MIT",
];

const CHIP_SVG = [
  '<svg xmlns="http://www.w3.org/2000/svg" width="260" height="64" viewBox="0 0 260 64">',
  '  <rect x="2" y="2" width="256" height="60" rx="30" fill="#fff8e8" stroke="#9a825f" stroke-width="2"/>',
  '  <circle cx="34" cy="32" r="13" fill="#e9b949"/>',
  '  <path d="M28 32h12M34 26l6 6-6 6" fill="none" stroke="#33271b" stroke-width="2.5" stroke-linecap="round"/>',
  '  <text x="58" y="38" font-family="-apple-system, sans-serif" font-size="17" font-weight="600" fill="#33271b">Continued: Router rules</text>',
  "</svg>",
];

/** A picture as a data URL, drawn here because the preview has no files to read. */
function svgUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function tile(fill: string, mark: string, label: string): string {
  return svgUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200" viewBox="0 0 320 200"><rect width="320" height="200" fill="#fff8e8"/><rect x="110" y="40" width="100" height="100" rx="24" fill="${fill}" stroke="#9a825f" stroke-width="4"/><circle cx="148" cy="82" r="8" fill="${mark}"/><circle cx="174" cy="82" r="8" fill="${mark}"/><rect x="140" y="104" width="42" height="12" rx="6" fill="${mark}"/><text x="160" y="176" text-anchor="middle" font-family="-apple-system, sans-serif" font-size="15" fill="#725f48">${label}</text></svg>`,
  );
}

const DEMO_NOW: Record<string, string[]> = {
  "router/rules.rs": RULES_NOW,
  "router/config.rs": CONFIG_NOW,
  "src/lib/route.ts": ROUTE_NOW,
  "docs/routing.md": ROUTING_MD,
  "README.md": README_NOW,
  "assets/route-chip.svg": CHIP_SVG,
};

const DEMO_PICTURES: Record<string, { before?: string; after?: string }> = {
  "assets/route-chip.svg": { after: svgUrl(CHIP_SVG.join("\n")) },
  "assets/review-panel.png": {
    after: svgUrl(
      '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200" viewBox="0 0 320 200"><rect width="320" height="200" fill="#fffdf7"/><rect x="16" y="16" width="288" height="168" rx="14" fill="#fff8e8" stroke="#9a825f" stroke-width="3"/><rect x="30" y="30" width="80" height="12" rx="6" fill="#33271b"/><g fill="#fffdf7" stroke="#decfaf" stroke-width="2"><rect x="30" y="54" width="260" height="56" rx="8"/><rect x="30" y="120" width="260" height="50" rx="8"/></g><rect x="32" y="74" width="256" height="10" fill="#dde9dd"/><rect x="32" y="86" width="256" height="10" fill="#f8ddd5"/><rect x="32" y="140" width="256" height="10" fill="#dde9dd"/></svg>',
    ),
  },
  "assets/app-icon.png": { before: tile("#c5dce4", "#33271b", "before"), after: tile("#e9b949", "#33271b", "after") },
  "assets/old-logo.png": { before: tile("#d6cdde", "#33271b", "old logo") },
};

/** The sample's sound files, as the notes of a short tune: before and after. */
const DEMO_SOUNDS: Record<string, { before?: number[]; after?: number[] }> = {
  "assets/sounds/hello.mp3": { after: [523.25, 659.25, 783.99, 1046.5] },
  "assets/sounds/ding.wav": { before: [880, 660], after: [660, 880, 1318.5] },
};
const tunes = new Map<string, string>();

/** A tune as a WAV, one soft note after another, made once and kept. */
function tune(notes: number[]): string {
  const key = notes.join(",");
  const made = tunes.get(key);
  if (made) return made;
  const rate = 16000;
  const each = Math.round(rate * 0.32);
  const count = each * notes.length;
  const view = new DataView(new ArrayBuffer(44 + count * 2));
  const text = (at: number, word: string) => [...word].forEach((c, i) => view.setUint8(at + i, c.charCodeAt(0)));
  text(0, "RIFF");
  view.setUint32(4, 36 + count * 2, true);
  text(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  text(36, "data");
  view.setUint32(40, count * 2, true);
  notes.forEach((hz, n) => {
    for (let i = 0; i < each; i++) {
      const fade = Math.min(1, i / 200) * Math.exp((-5 * i) / each);
      view.setInt16(44 + (n * each + i) * 2, Math.round(Math.sin((2 * Math.PI * hz * i) / rate) * fade * 9000), true);
    }
  });
  const url = URL.createObjectURL(new Blob([view.buffer], { type: "audio/wav" }));
  tunes.set(key, url);
  return url;
}

/** A demo diff from hunks of " ", "-" and "+" lines, numbered on both sides the way git.rs does it. */
function hunks(parts: { old: number; new: number; lines: string[] }[]): DiffLine[] {
  const out: DiffLine[] = [];
  parts.forEach((part, index) => {
    if (index > 0) out.push({ kind: "gap", old: null, new: null, text: "" });
    let before = part.old;
    let after = part.new;
    for (const line of part.lines) {
      const text = line.slice(1);
      if (line[0] === "+") out.push({ kind: "add", old: null, new: after++, text });
      else if (line[0] === "-") out.push({ kind: "del", old: before++, new: null, text });
      else out.push({ kind: "ctx", old: before++, new: after++, text });
    }
  });
  return out;
}

function reviewFile(path: string, status: FileStatus, lines: DiffLine[], more: Partial<FileDiff> = {}): FileDiff {
  return {
    path,
    status,
    binary: false,
    oldPath: null,
    added: lines.filter((l) => l.kind === "add").length,
    removed: lines.filter((l) => l.kind === "del").length,
    note: null,
    truncated: false,
    linesNow: DEMO_NOW[path]?.length ?? null,
    lines,
    ...more,
  };
}

const allAdded = (lines: string[]) => lines.map((line) => `+${line}`);

// Packages installed into the project's .venv, which git doesn't ignore: Review folds them into one row.
const SITE = ".venv/lib/python3.12/site-packages";
const DEMO_PACKAGES: Record<string, { version: string; files: Record<string, string[]> }> = {
  cairosvg: {
    version: "2.8.2",
    files: {
      ".venv/bin/cairosvg": ["#!/usr/bin/env python3", "from cairosvg.__main__ import main", "main()"],
      [`${SITE}/cairosvg-2.8.2.dist-info/METADATA`]: ["Metadata-Version: 2.4", "Name: CairoSVG", "Version: 2.8.2"],
      [`${SITE}/cairosvg/__init__.py`]: ['"""CairoSVG, an SVG converter based on Cairo."""', "", "from . import surface"],
      [`${SITE}/cairosvg/colors.py`]: ["COLORS = {", '    "aliceblue": (240 / 255, 248 / 255, 1, 1),', "}"],
      [`${SITE}/cairosvg/surface.py`]: ["class Surface:", '    """Base class for CairoSVG surfaces."""', "", "    def __init__(self, tree, output, dpi):", "        self.dpi = dpi"],
    },
  },
  defusedxml: {
    version: "0.7.1",
    files: {
      [`${SITE}/defusedxml-0.7.1.dist-info/METADATA`]: ["Metadata-Version: 2.1", "Name: defusedxml", "Version: 0.7.1"],
      [`${SITE}/defusedxml/__init__.py`]: ['"""Defuse XML bomb denial of service vulnerabilities."""'],
      [`${SITE}/defusedxml/ElementTree.py`]: ["from xml.etree.ElementTree import XMLParser", "", "class DefusedXMLParser(XMLParser):", "    pass"],
    },
  },
  webencodings: {
    version: "0.5.1",
    files: {
      [`${SITE}/webencodings-0.5.1.dist-info/METADATA`]: ["Metadata-Version: 2.0", "Name: webencodings", "Version: 0.5.1"],
      [`${SITE}/webencodings/__init__.py`]: ['"""Character encoding aliases for legacy web content."""', "", 'VERSION = "0.5.1"'],
    },
  },
};

const packageFiles = (name: string): FileDiff[] =>
  Object.entries(DEMO_PACKAGES[name]?.files ?? {}).map(([path, lines]) =>
    reviewFile(path, "added", lines.map((text, at) => ({ kind: "add", old: null, new: at + 1, text }))),
  );

const demoPackages = Object.entries(DEMO_PACKAGES).map(([name, { version, files }]) => ({
  name,
  version,
  files: Object.keys(files).length,
  added: Object.values(files).reduce((sum, lines) => sum + lines.length, 0),
}));

/** The sample's git, as the commit card changes it while the preview is open. */
const demoGit = {
  committed: new Set<string>(),
  branch: "main",
  upstream: "origin/main" as string | null,
  ahead: 0,
  pr: null as PullRequest | null,
  last: null as { hash: string; subject: string; message: string; paths: string[] } | null,
};

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** The sample review, less what the commit card committed, with the branch where it stands. */
function demoReview(): Review {
  return {
    ...review,
    branch: demoGit.branch,
    files: review.files.filter((file) => !demoGit.committed.has(file.path)),
    state: {
      upstream: demoGit.upstream,
      ahead: demoGit.ahead,
      remote: "origin",
      main: "main",
      last: demoGit.last && { hash: demoGit.last.hash, subject: demoGit.last.subject },
    },
    // Router rules changed these; the rest came from elsewhere.
    owners: { "router/rules.rs": ["t-rules"], "router/config.rs": ["t-rules"], "docs/routing.md": ["t-rules"] },
  };
}

/** A night sky, 1920×1080, with a moon or a sun of the given colour. */
function sky(moon: string, x: number, r: number, label: string): string {
  return svgUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1920 1080"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0b1026"/><stop offset="1" stop-color="#1d2a55"/></linearGradient></defs><rect width="1920" height="1080" fill="url(#g)"/><g fill="#fff" opacity=".8"><circle cx="210" cy="160" r="4"/><circle cx="520" cy="90" r="3"/><circle cx="830" cy="260" r="5"/><circle cx="1190" cy="140" r="3"/><circle cx="1480" cy="320" r="4"/><circle cx="1710" cy="110" r="3"/><circle cx="360" cy="420" r="3"/><circle cx="1010" cy="460" r="4"/></g><circle cx="${x}" cy="520" r="${r}" fill="${moon}"/><text x="80" y="1000" font-family="-apple-system, sans-serif" font-size="64" fill="#c9d3f2">${label}</text></svg>`,
  );
}

/** A long shooting script, so the viewer is seen reading the rest after the first lines. */
const SHOOTING_SCRIPT = [
  "# Shooting script",
  "",
  ...Array.from({ length: 64 }, (_, n) => [
    `## Shot ${n + 1}`,
    `Sky ${["clear", "hazy", "with thin cloud", "full of stars"][n % 4]}; the moon at ${10 + ((n * 7) % 80)}% of the frame.`,
    `Hold for ${2 + (n % 5)} seconds, then cut.`,
    "",
  ]).flat(),
];

const FILM_LINES: Record<string, string[]> = {
  "script/shooting.md": SHOOTING_SCRIPT,
  "script/scene-06.fountain": ["EXT. RIVER BANK - NIGHT", "", "THE POET raises his cup to the moon.", "", "THE POET", "Three of us now: the moon, my shadow and I."],
  "notes/shots.md": ["# Scene 6 shots", "", "- j06a: wide sky, no moon yet", "- j06b: the moon rises over the river", "- j06c: close on the cup"],
  "subs/scene-05.srt": ["1", "00:00:01,000 --> 00:00:03,500", "Among the flowers, a jug of wine.", "", "2", "00:00:04,000 --> 00:00:06,000", "I drink alone."],
  "notes/palette.txt": ["Night: #0b1026 to #1d2a55", "Moon: #f4ecd0", "Lantern: #e9a23b"],
};

/** The film folder's files, and when each one last changed, in minutes before now. */
const FILM_FILES: { path: string; ago: number; picture?: string; notes?: number[]; clip?: string }[] = [
  { path: "shots/j06c.png", ago: 3, picture: sky("#f4ecd0", 1300, 150, "j06c") },
  { path: "cuts/j06.mp4", ago: 5, clip: "#f4ecd0" },
  { path: "sound/rain.wav", ago: 7, notes: [392, 349.23, 329.63, 293.66] },
  { path: "shots/j06b.png", ago: 9, picture: sky("#f4ecd0", 960, 120, "j06b") },
  { path: "shots/j06a.png", ago: 14, picture: sky("#0b1026", 960, 1, "j06a") },
  { path: "notes/shots.md", ago: 18 },
  { path: "shots/j06b_4.5.png", ago: 21, picture: sky("#e98a3b", 1100, 140, "j06b 4.5") },
  { path: "shots/j05b.png", ago: 40, picture: sky("#fff6e0", 700, 170, "j05b") },
  { path: "script/scene-06.fountain", ago: 55 },
  { path: "script/shooting.md", ago: 60 },
  { path: "cuts/j05.mp4", ago: 70, clip: "#e98a3b" },
  { path: "sound/theme.mp3", ago: 95, notes: [523.25, 659.25, 783.99, 1046.5] },
  { path: "shots/j04a.png", ago: 2 * 24 * 60 + 30, picture: sky("#c0392b", 900, 160, "j04a") },
  { path: "shots/j04b.png", ago: 2 * 24 * 60 + 35, picture: sky("#c0392b", 1200, 90, "j04b") },
  { path: "subs/scene-05.srt", ago: 3 * 24 * 60 },
  { path: "sound/wind.wav", ago: 4 * 24 * 60, notes: [220, 246.94, 220] },
  { path: "shots/j03a.png", ago: 5 * 24 * 60, picture: sky("#9b59b6", 600, 130, "j03a") },
  { path: "shots/j01.png", ago: 20 * 24 * 60, picture: sky("#f4ecd0", 400, 60, "j01") },
  { path: "shots/j02.png", ago: 20 * 24 * 60 + 5, picture: sky("#f4ecd0", 500, 80, "j02") },
  { path: "notes/palette.txt", ago: 21 * 24 * 60 },
  { path: "cuts/j01.mp4", ago: 22 * 24 * 60, clip: "#9b59b6" },
];
const filmFile = (path: string) => FILM_FILES.find((f) => f.path === path);

/** Short clips of a moon rising, drawn on a canvas and recorded once, by moon colour. */
const clips = new Map<string, string>();
async function recordClip(moon: string): Promise<void> {
  if (clips.has(moon) || typeof MediaRecorder === "undefined") return;
  const canvas = document.createElement("canvas");
  canvas.width = 320;
  canvas.height = 180;
  const draw = canvas.getContext("2d");
  if (!draw || !canvas.captureStream) return;
  const recorder = new MediaRecorder(canvas.captureStream(24), { mimeType: "video/webm" });
  const parts: Blob[] = [];
  recorder.ondataavailable = (event) => parts.push(event.data);
  const done = new Promise((finish) => (recorder.onstop = finish));
  recorder.start();
  const start = performance.now();
  await new Promise<void>((finish) => {
    const frame = () => {
      const t = Math.min(1, (performance.now() - start) / 1500);
      draw.fillStyle = "#0b1026";
      draw.fillRect(0, 0, 320, 180);
      draw.fillStyle = moon;
      draw.beginPath();
      draw.arc(160, 150 - t * 90, 26, 0, Math.PI * 2);
      draw.fill();
      if (t < 1) requestAnimationFrame(frame);
      else finish();
    };
    frame();
  });
  recorder.stop();
  await done;
  clips.set(moon, URL.createObjectURL(new Blob(parts, { type: "video/webm" })));
}

async function filmReview(): Promise<Review> {
  await Promise.all(FILM_FILES.filter((f) => f.clip).map((f) => recordClip(f.clip ?? "").catch(() => {})));
  const files = FILM_FILES.map((f) => {
    const lines = FILM_LINES[f.path];
    // As git.rs sends writing from a folder without git: its first 40 lines, and how many it has.
    const added = lines ? hunks([{ old: 0, new: 1, lines: allAdded(lines.slice(0, 40)) }]) : [];
    return reviewFile(f.path, "added", added, {
      binary: !lines,
      linesNow: lines?.length ?? null,
      modified: now - FILM_SHIFT - f.ago * MIN,
    });
  });
  return { isRepo: false, files };
}

/** Duck Dash: only pictures changed, two of them by the team's art worker. */
function duckReview(): Review {
  const files = ["assets/app-icon.png", "assets/review-panel.png", "assets/old-logo.png"].filter((path) => !demoGit.committed.has(path));
  return {
    isRepo: true,
    branch: "main",
    files: files.map((path) => reviewFile(path, path.includes("old") ? "deleted" : path.includes("panel") ? "added" : "modified", [], { binary: true })),
    state: { upstream: "origin/main", ahead: 0, remote: "origin", main: "main", last: null },
    owners: { "assets/app-icon.png": ["t-duck-art"], "assets/review-panel.png": ["t-duck-art"] },
  };
}

const review: Review = {
  isRepo: true,
  branch: "main",
  packages: [
    {
      path: ".venv/",
      files: demoPackages.reduce((sum, p) => sum + p.files, 0),
      capped: false,
      added: demoPackages.reduce((sum, p) => sum + p.added, 0),
      packages: demoPackages,
    },
  ],
  files: [
    reviewFile(
      "README.md",
      "modified",
      hunks([
        { old: 1, new: 1, lines: [" # ruddy", " ", "-A desktop app for coding agents.", "+A small desktop app for coding agents, organised by project.", " ", " ## Getting started"] },
        {
          old: 8,
          new: 8,
          lines: [
            " 2. Open Ruddy and add a project folder.",
            "-3. Start a thread.",
            "+3. Start a thread and say what you want done.",
            " ",
            "-## Status",
            "-",
            "-Early days; expect rough edges.",
            "+## Review",
            "+",
            "+Every change an agent makes shows up in **Review**, file by file.",
            "+Comment on a line and send the comments back as your next message.",
            " ",
            " ## Licence",
          ],
        },
      ]),
    ),
    reviewFile(
      "router/rules.rs",
      "modified",
      hunks([
        { old: 13, new: 13, lines: [" pub struct Rules {", "-    pub window: Duration,", "+    /// Minutes a thread stays open to follow-ups.", "+    pub resume_window_min: u64,", "     pub min_shared_words: usize,", " }"] },
        { old: 18, new: 19, lines: [" impl Default for Rules {", "     fn default() -> Self {", "-        Rules { window: Duration::from_secs(300), min_shared_words: 3 }", "+        Rules { resume_window_min: 5, min_shared_words: 3 }", "     }"] },
        {
          old: 25,
          new: 26,
          lines: [
            "     pub fn decide(&self, cards: &[Card], prompt: &str) -> Option<(Route, Why)> {",
            "         let last = cards.iter().max_by_key(|c| c.last_active)?;",
            "-        if last.idle() < self.window {",
            "+        let window = Duration::from_secs(self.resume_window_min * 60);",
            '+        log::debug!("resume window {}m", self.resume_window_min);',
            "+        if last.idle() < window {",
            "             return Some((Route::resume(last), Why::Recent));",
          ],
        },
      ]),
    ),
    reviewFile(
      "router/config.rs",
      "modified",
      hunks([
        { old: 7, new: 7, lines: [" pub struct Config {", "+    /// Minutes a thread stays open to follow-ups.", "+    pub resume_window_min: u64,", "     pub model: Option<String>,", " }"] },
        { old: 13, new: 15, lines: ["         Config {", "+            resume_window_min: 5,", "             model: None,", "         }"] },
      ]),
    ),
    reviewFile("docs/routing.md", "added", hunks([{ old: 0, new: 1, lines: allAdded(ROUTING_MD) }])),
    reviewFile("assets/route-chip.svg", "added", hunks([{ old: 0, new: 1, lines: allAdded(CHIP_SVG) }])),
    reviewFile("assets/review-panel.png", "added", [], { binary: true }),
    reviewFile("assets/app-icon.png", "modified", [], { binary: true }),
    reviewFile("assets/old-logo.png", "deleted", [], { binary: true }),
    reviewFile("assets/sounds/hello.mp3", "added", [], { binary: true }),
    reviewFile("assets/sounds/ding.wav", "modified", [], { binary: true }),
    reviewFile(
      "src/lib/route.ts",
      "renamed",
      hunks([{ old: 3, new: 3, lines: ["-/** Where a prompt went. */", "+/** Says where a prompt went, for the chip under it. */", " export function describe(route: Route): string {"] }]),
      { oldPath: "src/lib/routing.ts" },
    ),
    reviewFile(
      "src/lib/oldRouter.ts",
      "deleted",
      hunks([{ old: 1, new: 0, lines: ["-export function route(prompt: string): string {", "-  // Every prompt started a new thread.", '-  return "new";', "-}"] }]),
      { linesNow: null },
    ),
  ],
};

function summarize(t: Thread): ThreadSummary {
  const last = [...t.items].reverse().find((i) => i.kind === "text" || (i.kind === "user" && i.by !== "change") || i.kind === "notice");
  let lastPromptAt: number | undefined;
  for (const item of t.items.slice(t.carried ?? 0)) {
    if (item.kind === "user" && (item.by === undefined || item.by === "phone")) {
      lastPromptAt = Math.max(lastPromptAt ?? 0, item.at);
    }
  }
  return {
    id: t.id,
    projectId: t.projectId,
    title: t.title,
    agent: t.agent,
    parentId: t.parentId,
    parentTitle: threads.find((p) => p.id === t.parentId)?.title ?? null,
    forkedAt: t.forkedAt ?? null,
    createdAt: t.createdAt,
    lastActiveAt: t.lastActiveAt,
    lastPromptAt,
    status: t.status,
    preview: last && "text" in last ? last.text : "",
    pinned: t.pinned,
    archived: t.archived,
    archivedAt: t.archivedAt ?? null,
    logsCleaned: t.logsCleaned,
    unread: t.unread,
    // The sample threads have no session of an agent's; they act as if they had one.
    session: true,
    terminal: ["claude", "codex", "pi"].includes(t.agent),
    // Who leads it or asked for it, and where its turn stands (demoTeam.ts).
    ...teamFields(t, threads),
    background: t.items.filter((item) => item.kind === "background" && item.state === "running").length,
    phone: [...t.items].reverse().find((item): item is Extract<Item, { kind: "user" }> => item.kind === "user" && item.by !== "change")?.by === "phone",
  };
}

const listeners = new Set<(event: ThreadEvent) => void>();
function changed(t: Thread) {
  const event = { summary: summarize(t), thread: structuredClone(t) };
  listeners.forEach((listener) => listener(event));
}

/**
 * As in the app (`threads.rs`): something went on in a thread, so it leaves the archive, with the
 * Workers it leads and the Manager that asked for it. A Worker put away by hand stays so while
 * its Manager was not archived itself.
 */
function unarchive(threadId: string) {
  const target = find(threadId);
  const back = new Set(target.archived ? expandWithAsked(threads, [threadId]) : []);
  const seen = new Set([threadId]);
  for (let by = target.asked?.by; by && !seen.has(by); by = threads.find((t) => t.id === by)?.asked?.by) {
    seen.add(by);
    back.add(by);
  }
  for (const t of threads) {
    if (!back.has(t.id) || !t.archived) continue;
    t.archived = false;
    t.archivedAt = null;
    changed(t);
  }
}

/** Where Antigravity compacts on a model, picked on the Context card (the app keeps this per model). */
const agySaved = new Map<string, number>();

/** Where Antigravity compacts on a model on Auto: null for one Ruddy does not know. */
function agyDefaultAt(model: string): number | null {
  // On Claude, 400k as Claude Code's auto, not the 840k Antigravity would pick by itself.
  return model.startsWith("gemini-") ? 512_000 : model.startsWith("claude-") ? 400_000 : null;
}

/** The agents whose point in the model's window Ruddy sets. */
type Pointed = "codex" | "grok" | "pi";
const isPointed = (agent: string): agent is Pointed => agent === "codex" || agent === "grok" || agent === "pi";

/** Where they compact on a model, picked on the Context card (the app keeps Codex's and Grok Build's per model, and writes Pi's into its settings). */
const pointSaved: Record<Pointed, Map<string, number>> = { codex: new Map(), grok: new Map(), pi: new Map() };

/** Where Codex (90% of the model's window, of the 95% it says), Grok Build (85% of it) or Pi (16,384 below it) compacts by itself. */
function ownAt(agent: Pointed, window: number): number {
  if (agent === "codex") return Math.round((window / 0.95) * 0.9);
  return agent === "grok" ? Math.round(window * 0.85) : window - 16_384;
}

/** The points the card offers, as the app works them out (`context::compact_sizes`): below where the agent compacts by itself. */
function compactSizes(window: number, own: number): number[] {
  const smallest = window >= 200_000 ? 100_000 : 64_000;
  const sizes = [800_000, 600_000, 400_000, 300_000, 200_000, 150_000, 100_000, 64_000].filter((size) => size < own && size >= smallest);
  while (sizes.length > 4) {
    const between = sizes.map((size, at) => ([300_000, 150_000, 64_000].includes(size) ? at : -1)).filter((at) => at >= 0);
    sizes.splice(between.length ? between[between.length - 1] : sizes.length - 1, 1);
  }
  return sizes;
}

/** As the app's set_codex_auto_compact, set_grok_auto_compact and set_pi_auto_compact. */
function setPoint(threadId: string, agent: Pointed, value: number | null) {
  const target = find(threadId);
  const name = AGENT_NAMES[agent];
  if (target.agent !== agent) throw `Only a ${name} thread takes this point.`;
  if (target.status === "working" || target.status === "waiting") throw `${name} is at work in this thread. Pick a point once its turn is over.`;
  const window = target.tokens?.window;
  if (!target.model || !window) throw `${name} has not said how big this model's window is yet.`;
  const own = ownAt(agent, window);
  const used = target.tokens?.context ?? 0;
  const smallest = window >= 200_000 ? 100_000 : 64_000;
  const room = window < 150_000 ? 32_000 : 50_000;
  if (value !== null && (value < smallest || value > own)) throw "Pick a point the model's window allows.";
  if (value !== null && used > 0 && used >= value - room) throw "That much is in use already: pick a larger point, or compact first.";
  const saved = pointSaved[agent];
  if (value === null) saved.delete(target.model);
  else saved.set(target.model, value);
  for (const other of threads) {
    if (other.agent !== agent || other.model !== target.model || !other.tokens) continue;
    if (other.id !== threadId && (other.status === "working" || other.status === "waiting")) continue;
    other.tokens = { ...other.tokens, compactsAt: value ?? ownAt(agent, other.tokens.window ?? window) };
    changed(other);
  }
  return { used, window, compactsAt: value ?? own, parts: [], source: value === null ? "model-default" : "settings", sizes: compactSizes(window, own) };
}

/** As the app's undo, on Codex and Grok Build: the turn is found as `Thread::last_turn` in model.rs finds it. */
function undoLast(target: Thread) {
  if (target.agent !== "codex" && target.agent !== "grok") throw "Only a Codex or Grok Build thread can undo its last turn.";
  if (target.status === "working" || target.status === "waiting") throw "The agent is at work in this thread. Stop it first, then undo.";
  const read = target.items.flatMap((item) => (item.kind === "user" && !item.followUp ? [item] : []));
  let first = read.length - 1;
  if (first < 0) throw "There is no turn to undo.";
  // Messages that joined a turn, or started it together, are one turn.
  for (; first > 0; first -= 1) {
    const [prior, item] = [read[first - 1], read[first]];
    const together = prior.turnId || item.turnId ? prior.turnId === item.turnId : !!item.after && prior.after === item.after;
    if (!item.steered && !together) break;
  }
  const gone = target.items.splice(target.items.indexOf(read[first]));
  target.items.push(...gone.filter((item) => item.kind === "user" && item.followUp));
  if (gone.some((item) => item.kind === "user" && !item.followUp && /^\/goal\s/.test(item.text))) target.goal = null;
  target.status = "idle";
}

function find(threadId: string): Thread {
  const found = threads.find((t) => t.id === threadId);
  if (!found) throw "That thread is no longer there.";
  return found;
}

/** What Stop and an approval's answer do besides to a thread Ruddy asked for (demoTeam.ts). */
const askedSample = teamSample({ id, threads, changed });

const PREVIEW_NOTE = "This is the browser preview with sample data. Open the desktop app to run agents.";

/** What a message keeps of its attachments, as in the app; the whole of them is kept apart under its id. */
function keep(messageId: string, attachments: Attachment[]) {
  if (attachments.length > 0) kept.set(messageId, structuredClone(attachments));
  return attachments.map(({ kind, name, detail, thumb, data }) => ({
    kind,
    name,
    detail,
    thumb,
    ...(kind === "text" ? { preview: previewOf(data) } : {}),
  }));
}

/** As in the app: what was written names a new thread, or else a paste's first words, or the file names. */
function titleOf(text: string, attachments: Attachment[]): string {
  const paste = attachments.find((a) => isPaste(a));
  const words = paste?.data
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => !line.startsWith("```") && !line.startsWith("~~~"))
    .map((line) => line.replace(/^[#>\-*+\s]+/, ""))
    .find(Boolean);
  return (text || words || attachments.map((a) => a.name).join(" ")).slice(0, 48);
}

function post(target: Thread, text: string, attachments: Attachment[] = []) {
  const stamp = Date.now();
  const first = !target.items.some((item) => item.kind === "user");
  const messageId = id();
  const items: Item[] = [
    { kind: "user", id: messageId, at: stamp, text, attachments: keep(messageId, attachments), after: first ? undefined : `${target.id}-${stamp}` },
    { kind: "notice", id: id(), at: stamp, text: PREVIEW_NOTE },
  ];
  target.items.push(...items);
  target.lastActiveAt = stamp;
  changed(target);
}

/** The agent reads the follow-ups it was waiting on: they move to where it read them. */
function readFollowUps(target: Thread) {
  // What was sent now is read. What is queued waits for the turn to end.
  const unread = target.items.filter((item) => item.kind === "user" && item.followUp === "queued");
  if (unread.length === 0) return;
  target.items = [
    ...target.items.filter((item) => !unread.includes(item)),
    ...unread.map((item): Item => ({ ...item, followUp: undefined }) as Item),
  ];
  changed(target);
}

/** What the agent says in the sample about rate limits, a few words at a time, as an agent that streams sends it. */
function sayInPieces(target: Thread, text: string, done: () => void) {
  const item: Extract<Item, { kind: "text" }> = { kind: "text", id: id(), at: Date.now(), text: "" };
  let at = 0;
  const more = () => {
    if (target.status !== "working") return;
    at = Math.min(text.length, at + 12 + Math.floor(Math.random() * 30));
    item.text = text.slice(0, at);
    if (!target.items.includes(item)) target.items.push(item);
    target.lastActiveAt = Date.now();
    changed(target);
    if (at < text.length) setTimeout(more, 80 + Math.random() * 120);
    else done();
  };
  setTimeout(more, 200);
}

/** In the sample about rate limits, a reply sets the agent working: notes, steps and a reply, the words streamed. */
function workAgain(target: Thread, text: string) {
  const stamp = Date.now();
  target.items.push({ kind: "user", id: id(), at: stamp, text, after: `${target.id}-${stamp}` });
  target.status = "working";
  target.lastActiveAt = stamp;
  changed(target);
  const working = () => target.status === "working";
  const steps = (list: [string, string][], then: () => void) => {
    let n = 0;
    const next = () => {
      if (!working()) return;
      if (n === list.length) return then();
      const [name, summary] = list[n++];
      const step: Extract<Item, { kind: "tool" }> = { kind: "tool", id: id(), at: Date.now(), name, summary, state: "running" };
      target.items.push(step);
      changed(target);
      setTimeout(() => {
        step.state = working() ? "ok" : "error";
        changed(target);
        setTimeout(next, 250);
      }, 900);
    };
    next();
  };
  sayInPieces(target, "Looking at how the limiter answers today, then I'll add the three standard headers.", () =>
    steps(
      [
        ["Read", "Read src/middleware/limit.ts"],
        ["Grep", "Searched for RateLimit"],
        ["Edit", "Edited src/middleware/limit.ts"],
      ],
      () =>
        sayInPieces(target, "It answers with a bare 429. I'll add `RateLimit-Limit`, `RateLimit-Remaining` and `Retry-After`, read from one place.", () =>
          steps(
            [
              ["Write", "Wrote test/limit.test.ts"],
              ["Bash", "Ran npm test -- limit"],
              ["Bash", "Ran npm test"],
            ],
            () =>
              sayInPieces(
                target,
                "Done. A 429 now carries the standard headers:\n\n" +
                  "- `RateLimit-Limit`, the requests one window allows\n- `RateLimit-Remaining`, which is 0 on a 429\n- `Retry-After`, the seconds until the window opens again\n\n" +
                  "The limiter reads all three from **one place**, so the numbers always agree with the window it counts. Two new tests send 101 requests in a minute and check the headers on the last one.\n\n" +
                  "All 14 tests pass, two of them new.",
                () => {
                  target.status = "idle";
                  target.lastActiveAt = Date.now();
                  readFollowUps(target);
                  changed(target);
                },
              ),
          ),
        ),
    ),
  );
}

/** The plan a thread on Codex, Antigravity or Grok Build waits on. Its turn is over by then, so no run is behind the card. */
function waitingCodexPlan(target: Thread) {
  if (!["codex", "agy", "grok"].includes(target.agent) || target.status !== "waiting") return null;
  const item = target.items.find((i) => i.kind === "approval" && i.plan && i.state === "pending");
  return item?.kind === "approval" ? item : null;
}

/** Approved, Codex carries its plan out: two steps and a reply, under the card. */
function carryOut(target: Thread) {
  target.status = "working";
  target.lastActiveAt = Date.now();
  changed(target);
  const working = () => target.status === "working";
  const steps: [string, string][] = [
    ["Edit", "Edited scripts/release.ts"],
    ["Bash", "Ran npm run release -- --dry-run"],
  ];
  steps.forEach(([name, summary], n) => {
    const step: Extract<Item, { kind: "tool" }> = { kind: "tool", id: id(), at: 0, name, summary, state: "running" };
    setTimeout(() => {
      if (!working()) return;
      step.at = Date.now();
      target.items.push(step);
      changed(target);
    }, 600 + n * 1800);
    setTimeout(() => {
      if (!target.items.includes(step)) return;
      step.state = working() ? "ok" : "error";
      changed(target);
    }, 600 + n * 1800 + 1400);
  });
  setTimeout(() => {
    if (!working()) return;
    const text = "`release.ts` now asks the registry first, and stops with “already published” before it builds.";
    target.items.push({ kind: "text", id: id(), at: Date.now(), text });
    target.status = "idle";
    target.lastActiveAt = Date.now();
    readFollowUps(target);
    changed(target);
  }, 600 + steps.length * 1800 + 400);
}

/**
 * In the sample thread about the send arrow, a reply sets the agent looking again.
 * It takes four screenshots, so pictures can be seen coming in one by one.
 */
function lookAgain(target: Thread, text: string, attachments: Attachment[]) {
  const stamp = Date.now();
  const messageId = id();
  target.items.push({ kind: "user", id: messageId, at: stamp, text, attachments: keep(messageId, attachments) });
  target.status = "working";
  target.lastActiveAt = stamp;
  changed(target);

  const shots = [
    sample("window-light.jpg", 66),
    sample("buttons-light.jpg", 24, 640, 400),
    sample("window-dark.jpg", 64),
    sample("buttons-dark.jpg", 22, 640, 400),
  ];
  const working = () => target.status === "working";
  shots.forEach((picture, n) => {
    const step: Extract<Item, { kind: "tool" }> = {
      kind: "tool",
      id: id(),
      at: stamp,
      name: "mcp__ruddy-browser__browser_take_screenshot",
      summary: "Took a screenshot localhost:1420",
      state: "running",
    };
    setTimeout(() => {
      if (!working()) return;
      step.at = Date.now();
      target.items.push(step);
      changed(target);
    }, 700 + n * 2200);
    setTimeout(() => {
      if (!target.items.includes(step)) return;
      // The picture comes back with the step's result. A run that was stopped leaves the step unfinished.
      if (working()) {
        step.state = "ok";
        step.pictures = [picture];
      } else {
        step.state = "error";
      }
      changed(target);
    }, 700 + n * 2200 + 1500);
  });
  setTimeout(() => {
    if (!working()) return;
    target.items.push({ kind: "text", id: id(), at: Date.now(), text: "Both buttons still show in both themes." });
    target.status = "idle";
    target.lastActiveAt = Date.now();
    readFollowUps(target);
    changed(target);
  }, 700 + shots.length * 2200 + 400);
}

const LEVELS = ["low", "medium", "high", "xhigh", "max"];

const OLD_LEVELS = ["low", "medium", "high", "max"];

/** Copied from what Claude Code listed on 2026-11-24, so the preview shows a list as long as the real one. */
function demoModel(value: string | null, name: string, description: string, efforts = LEVELS, fast = false) {
  const resolved = value === null ? null : value.startsWith("claude-") ? value : `claude-${name.toLowerCase().replace(/[ .]/g, "-")}`;
  return { value, name, description, resolved, efforts, autoMode: efforts.length > 0, fast };
}

const offered: AgentOptions = {
  models: [
    demoModel(null, "Default", "your Claude Code setting", LEVELS, true),
    demoModel("opus", "Opus 5.5", "Best for everyday, complex tasks", LEVELS, true),
    demoModel("sonnet", "Sonnet 5.5", "Efficient for routine tasks"),
    demoModel("fable", "Fable 5.1", "Most capable for your hardest and longest-running tasks"),
    demoModel("haiku", "Haiku 4.5", "Fastest for quick answers", []),
    demoModel("claude-sonnet-5", "Sonnet 5", "Efficient for routine tasks"),
    demoModel("claude-opus-5", "Opus 5", "Best for everyday, complex tasks", LEVELS, true),
    demoModel("claude-fable-5", "Fable 5", "Most capable for your hardest and longest-running tasks"),
    demoModel("claude-opus-4-8", "Opus 4.8", "Best for everyday, complex tasks", LEVELS, true),
    demoModel("claude-opus-4-7", "Opus 4.7", "Best for everyday, complex tasks"),
    demoModel("claude-opus-4-6", "Opus 4.6", "Best for everyday, complex tasks", OLD_LEVELS),
    demoModel("claude-sonnet-4-6", "Sonnet 4.6", "Efficient for routine tasks", OLD_LEVELS),
    demoModel("claude-mythos-5-1", "Mythos 5.1", ""),
  ],
  modes: [
    { value: "default", name: "Ask first", description: "asks before changing files or running commands", risky: false },
    { value: "acceptEdits", name: "Accept edits", description: "changes files without asking, still asks before commands", risky: false },
    { value: "plan", name: "Plan", description: "reads and proposes a plan, changes nothing until you approve it", risky: false },
    { value: "auto", name: "Auto", description: "works without asking, a safety check stops risky actions", risky: false },
    { value: "bypassPermissions", name: "Full access", description: "changes files and runs commands without asking", risky: true },
  ],
  defaultMode: "default",
  defaultModel: "opus",
  defaultEffort: "high",
  defaultSource: "~/.claude/settings.json",
  // As Claude Code lists them: its own commands and the user's skills. Ruddy leaves some out.
  commands: [
    { name: "code-review", typed: "/code-review", description: "Review the current diff for correctness bugs", hint: "[low|medium|high] [--fix]" },
    { name: "dataviz", typed: "/dataviz", description: "Charts that read as one system, in light and dark", hint: "" },
    { name: "deep-research", typed: "/deep-research", description: "Search, check and write a cited report", hint: "" },
    { name: "design:ux-copy", typed: "/design:ux-copy", description: "Write or review microcopy, error messages and empty states", hint: "" },
    { name: "simplify", typed: "/simplify", description: "Clean up the code that changed", hint: "[<target>]" },
    { name: "loop", typed: "/loop", description: "Run a prompt on a recurring interval", hint: "[interval] [prompt]" },
    { name: "clear", typed: "/clear", description: "Start a new session with empty context", hint: "[name]" },
    { name: "color", typed: "/color", description: "Set the prompt bar color for this session", hint: "" },
    { name: "compact", typed: "/compact", description: "Free up context by summarizing the conversation so far", hint: "" },
    { name: "autocompact", typed: "/autocompact", description: "Set how full the context gets before auto-summarizing", hint: "[auto|<tokens>]" },
    { name: "context", typed: "/context", description: "Show current context usage", hint: "" },
    { name: "init", typed: "/init", description: "Initialize a new CLAUDE.md file with codebase documentation", hint: "" },
    { name: "model", typed: "/model", description: "Set the AI model for Claude Code", hint: "<model>" },
    { name: "security-review", typed: "/security-review", description: "Complete a security review of the pending changes", hint: "" },
    { name: "usage", typed: "/usage", description: "Show session cost and plan usage", hint: "" },
    { name: "goal", typed: "/goal", description: "Set a goal: keep working until the condition is met", hint: "" },
  ],
};

const CODEX_LEVELS = [...LEVELS, "ultra"];
const ASTRA_LEVELS = [...CODEX_LEVELS, "persistent"];

function codexModel(value: string, name: string, description: string, efforts = CODEX_LEVELS) {
  return { value, name, description, resolved: value, efforts, autoMode: true, fast: true };
}

/** Copied from what Codex 0.171.0 listed on 2026-11-27, with GPT-6.3-Astra put before them. */
const codexOffered: AgentOptions = {
  models: [
    { value: null, name: "Default", description: "your Codex setting", resolved: null, efforts: ASTRA_LEVELS, autoMode: true, fast: true },
    codexModel("gpt-6.3-astra", "GPT-6.3-Astra", "Our most capable model for complex coding and professional work.", ASTRA_LEVELS),
    codexModel("gpt-6.2-sol", "GPT-6.2-Sol", "Fast, go-to model for coding and everyday work."),
    codexModel("gpt-6.2-astra", "GPT-6.2-Astra", "Previous generation model for complex coding and professional work."),
    codexModel("gpt-6.1-terra", "GPT-6.1 Terra", "Efficient model that excels at visual understanding and computer use."),
    codexModel("gpt-6.1-sol", "GPT-6.1-Sol", "Previous generation model for coding and everyday work."),
    codexModel("gpt-6-astra", "GPT-6-Astra", "Previous generation model for complex coding and professional work."),
    codexModel("gpt-6-sol", "GPT-6-Sol", "Legacy model for coding and everyday work."),
    codexModel("gpt-6-luna", "GPT-6-Luna", "Fast and affordable model for easier tasks.", LEVELS),
    codexModel("gpt-5.6-sol", "GPT-5.6-Sol", "Legacy model for coding and everyday work."),
    codexModel("gpt-5.6-terra", "GPT-5.6-Terra", "Legacy balanced model for agentic coding."),
    codexModel("gpt-5.6-luna", "GPT-5.6-Luna", "Legacy fast model for simpler tasks.", LEVELS),
  ],
  modes: [
    { value: "read-only", name: "Read only", description: "reads and answers, asks before it changes a file or runs any other command", risky: false },
    { value: "plan", name: "Plan", description: "reads and proposes a plan, changes nothing until you approve it", risky: false },
    { value: "auto", name: "Auto", description: "works inside this project, asks before going outside it or online", risky: false },
    { value: "full-access", name: "Full access", description: "unrestricted file and network access. Risky commands and computer use may still ask", risky: true },
  ],
  defaultMode: "auto",
  defaultModel: "gpt-6.3-astra",
  defaultEffort: "xhigh",
  defaultSource: "~/.codex/config.toml",
  // Codex lists its skills, and a message asks for one with a dollar sign.
  commands: [
    { name: "goal", typed: "/goal", description: "Keep working until something is true", hint: "<what must be true>" },
    { name: "compact", typed: "/compact", description: "Sum up the conversation so far to make room", hint: "" },
    { name: "review", typed: "/review", description: "Review my current changes and find issues", hint: "[what to review]" },
    { name: "init", typed: "/init", description: "Create an AGENTS.md file with instructions for Codex", hint: "" },
    { name: "imagegen", typed: "$imagegen", description: "Generate or edit raster images", hint: "" },
    { name: "openai-docs", typed: "$openai-docs", description: "Answers from the official OpenAI docs", hint: "" },
    { name: "review-agent", typed: "$review-agent", description: "A read-only, defect-first review of a change", hint: "" },
  ],
};

/** Copied from what DeepSeek Harness 0.2.2-rc.5 listed for a DeepSeek account on 2026-11-27. */
const DSH_LEVELS = ["off", "low", "high", "max"];
const dshOffered: AgentOptions = {
  models: [
    { value: "deepseek-account/deepseek-flash", name: "DeepSeek-V4.1-Flash", description: "", resolved: "deepseek-account/deepseek-flash", efforts: DSH_LEVELS, autoMode: true, fast: false },
    {
      value: "deepseek-account/deepseek-v4-pro",
      name: "DeepSeek-V4-Pro",
      description: "Stronger agentic coding, knowledge, and difficult reasoning; suited to complex or quality-critical tasks at higher cost.",
      resolved: "deepseek-account/deepseek-v4-pro",
      efforts: DSH_LEVELS,
      autoMode: true,
      fast: false,
    },
  ],
  modes: [
    { value: "read-only", name: "Read only", description: "reads and answers, asks before each change", risky: false },
    { value: "workspace-write", name: "This project", description: "works inside this project, asks before each step outside it", risky: false },
    { value: "plan", name: "Plan", description: "reads and proposes a plan, asks before each change until you approve it", risky: false },
    { value: "danger-full-access", name: "Full access", description: "changes files and runs commands anywhere without asking", risky: true },
  ],
  defaultMode: "workspace-write",
  // The harness names no level of its own for a new session: it picks (Auto).
  defaultModel: "deepseek-account/deepseek-flash",
  defaultEffort: null,
  defaultSource: "first model in account",
  // The two of its own commands a thread in Ruddy can use. The harness lists none itself.
  commands: [
    { name: "goal", typed: "/goal", description: "Keep working until something is true", hint: "<what must be true>" },
    { name: "compact", typed: "/compact", description: "Sum up the conversation so far to make room", hint: "" },
  ],
};

// A loop that is counting down and a goal Codex is at work on, for the strip over the composer.
{
  const looping = threads.find((t) => t.id === "t-docs");
  if (looping) looping.repeat = { text: "Check the link checker’s report and fix what it found.", every: 600, nextAt: now + 252_000, runs: 3, since: now - 25 * MIN };
  const aiming = threads.find((t) => t.id === "t-dry-run");
  if (aiming) aiming.goal = { text: "the release script has a dry run and every test passes", state: "active", since: now - 6 * MIN, tokens: 48_200, secs: 372 };
  // And one DeepSeek Harness was stopped on.
  const held = threads.find((t) => t.id === "t-flaky-tests");
  if (held) held.goal = { text: "every test passes three runs in a row", state: "paused", since: now - 14 * MIN, tokens: 21_400, secs: 290, note: "You pressed Stop." };
}

// How full some threads' context is, for the ring in the box: quiet, amber, close to compacting.
{
  const count = (id: string, tokens: Thread["tokens"]) => {
    const found = threads.find((t) => t.id === id);
    if (found) found.tokens = tokens;
  };
  count("t-tour", { input: 0, output: 0, context: 212_400, window: 1_000_000, compactsAt: 967_000 });
  count("t-arrow", { input: 0, output: 0, context: 812_000, window: 1_000_000, compactsAt: 967_000 });
  count("t-dry-run", { input: 5_200_000, cached: 4_900_000, output: 81_000, context: 242_900, window: 258_400, compactsAt: 244_800 });
  count("t-flaky-tests", { input: 0, output: 0, context: 61_200, window: 1_000_000 });
}

const offeredBy: Record<string, AgentOptions> = { claude: offered, codex: codexOffered, agy: agyOffered, grok: grokOffered, dsh: dshOffered };
// Pi's models are those of the providers connected just now, so they are asked for each time.
Object.defineProperty(offeredBy, "pi", { get: piOffered, enumerable: true });

const pageListeners = new Set<(event: PageEvent) => void>();

// The preview's agents can be signed out and in again, so Settings has something to do.
// A sign-in ends well by itself after a few seconds, as if the browser step had been
// done; typing the code "wrong" makes it fail instead.
const SIGNED_IN: Record<string, Partial<AgentStatus>> = {
  claude: { signedIn: true, email: "you@example.com", plan: "Claude Max", hint: null },
  codex: { signedIn: true, email: null, plan: "ChatGPT", hint: null },
  dsh: { signedIn: true, email: null, plan: "DeepSeek account", hint: null },
  agy: { signedIn: true, email: "you@gmail.com", plan: "Google AI Ultra", hint: null },
  grok: { signedIn: true, email: "you@example.com", plan: "SuperGrok", hint: null },
};
const SIGNED_OUT: Partial<AgentStatus> = { signedIn: false, email: null, plan: null, hint: "sign in" };
const demoAgents: AgentStatus[] = [
  { id: "claude", name: "Claude Code", installed: true, supported: true, version: "2.1.292", path: "~/.local/bin/claude", source: "folder", signedIn: true, hint: null, ...SIGNED_IN.claude },
  {
    id: "codex",
    name: "Codex",
    installed: true,
    supported: true,
    version: "0.171.0",
    path: "~/.nvm/versions/node/v22.22.0/bin/codex",
    source: "shell",
    signedIn: true,
    hint: null,
    ...SIGNED_IN.codex,
  },
  demoAgyAgent,
  demoGrokAgent,
  {
    id: "dsh",
    name: "DeepSeek Harness",
    installed: true,
    supported: true,
    version: "0.2.2-rc.5",
    path: "/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh",
    source: "app",
    app: "DeepSeek Harness",
    signedIn: true,
    hint: null,
    ...SIGNED_IN.dsh,
  },
  demoPiAgent,
];
// The preview can show DeepSeek Harness signed out, not found, or with a chosen command that is gone:
// `?dsh=out`, `?dsh=missing`, `?dsh=gone`.
const dshAt = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("dsh");
const demoDsh = demoAgents.find((a) => a.id === "dsh");
const NOT_FOUND: Partial<AgentStatus> = { installed: false, signedIn: null, version: null, path: null, source: null, plan: null, hint: "not installed" };
if (demoDsh && dshAt === "out") Object.assign(demoDsh, SIGNED_OUT);
if (demoDsh && dshAt === "missing") Object.assign(demoDsh, NOT_FOUND);
if (demoDsh && dshAt === "gone") {
  Object.assign(demoDsh, NOT_FOUND, { chosen: "~/tools/dsh/bin/dsh", problem: "Nothing is at this path now. Ruddy won’t run another copy in its place." });
}
/**
 * The preview's agents answer at once. With `?models=slow` they take their time, Claude Code as long
 * as on a Mac whose smartcard it waits for; with `?models=fail` one lists its models only when asked
 * afresh, as Retry does (and Codex's phone server as it connects).
 */
const modelsAt = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("models");
/** How long an agent takes to say how it is. It lists its models a moment later. */
const demoTakes = (agent: string) => (modelsAt === "slow" && agent === "claude" ? 9000 : 400 + 150 * demoAgents.findIndex((a) => a.id === agent));
const statusHearers = new Set<(status: AgentStatus, check?: number) => void>();
/** What the preview found for each agent before a command was chosen, to go back to. */
const demoFound = new Map(demoAgents.map((a) => [a.id, structuredClone(a)]));

/** The preview's stand-in for choosing a command: any path ending in the agent's command works. */
function demoChoose(agent: string, path: string | null) {
  const status = demoAgents.find((a) => a.id === agent);
  if (!status) throw "Ruddy has no command to set for that agent.";
  const typed = path?.trim();
  if (!typed) {
    const found = demoFound.get(agent);
    Object.assign(status, found?.chosen ? NOT_FOUND : found, { chosen: null, problem: null });
    return;
  }
  if (!typed.startsWith("/") && !typed.startsWith("~")) throw "Type the whole path, starting with / or ~.";
  if (typed.endsWith("/")) throw "That is a folder. Choose the command inside it.";
  if (!typed.endsWith(`/${agent}`)) throw "Nothing is at that path.";
  const found = demoFound.get(agent);
  Object.assign(status, {
    installed: true,
    version: found?.version ?? "1.0.0",
    path: typed,
    source: "chosen",
    chosen: typed,
    problem: null,
    signedIn: found?.signedIn ?? false,
    plan: found?.plan ?? null,
    hint: found?.hint ?? "sign in",
  });
}
// How much of each plan is used. `?usage=near` has two close to their ends, `?usage=error` has
// Antigravity not answer the first time and `?usage=slow` has each take its time, `?usage=first`
// has nothing kept from before, and `?usage=mixed` has Claude Code on an API key and Antigravity
// signed out.
const usageAt = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("usage");
if (usageAt === "mixed") {
  Object.assign(demoAgents.find((a) => a.id === "claude") ?? {}, { plan: "API key", email: null, keySource: "ANTHROPIC_API_KEY" });
  Object.assign(demoAgents.find((a) => a.id === "agy") ?? {}, SIGNED_OUT);
}
const usageHearers = new Set<(view: UsageView) => void>();
const usageAsked = new Map<string, number>();
let usageFails = usageAt === "error" ? 1 : 0;

/** What an agent's plan would say now. `left` is in minutes: null is a limit that has not begun. */
function demoUsage(id: string, fetchedAt: number): AgentUsage {
  const near = usageAt === "near";
  const limit = (long: boolean, usedPercent: number, left: number | null, group: string | null = null): UsageWindow => {
    const length = long ? "7d" : "5h";
    const name = long ? "This week" : "5-hour window";
    const family = id === "agy" && group;
    return {
      label: family ? `${group?.replace(" and ", "/")} ${length}` : group ? `${length} ${group}` : length,
      name: family ? `${group} · ${name}` : group ? `${name} · ${group}` : name,
      group,
      usedPercent,
      windowMins: long ? 10_080 : 300,
      resetsAt: left === null ? null : Date.now() + left * MIN,
    };
  };
  const said = (planLabel: string | null, windows: UsageWindow[], credits: Partial<AgentUsage["credits"]> = null): AgentUsage => ({
    agentId: id,
    status: "ok",
    planLabel,
    windows,
    credits: credits && { used: null, limit: null, currency: null, balance: null, unlimited: false, ...credits },
    fetchedAt,
    error: null,
  });
  if (id === "claude")
    return said(
      "Max",
      near
        ? [limit(false, 92, 48), limit(true, 78, 4334), limit(true, 86, 4334, "Opus"), limit(true, 31, 4334, "Sonnet")]
        : [limit(false, 38, 134), limit(true, 42, 4334), limit(true, 51, 4334, "Opus"), limit(true, 12, 4334, "Sonnet")],
      { used: near ? 41.6 : 4.2, limit: 50, currency: "USD" },
    );
  if (id === "codex") return said("Pro", near ? [limit(false, 64, 95), limit(true, 88, 3024)] : [limit(false, 21, 190), limit(true, 48, 5520)], { balance: near ? 120 : 1240 });
  if (id === "grok") return said("SuperGrok", [limit(true, near ? 71 : 33, 5040)]);
  return said(null, [
    limit(false, near ? 8 : 12, 170, "Gemini"),
    limit(true, near ? 19 : 26, 3830, "Gemini"),
    limit(false, near ? 76 : 0, near ? 214 : null, "Claude and GPT"),
    limit(true, near ? 89 : 45, near ? 2890 : 3830, "Claude and GPT"),
  ]);
}

let usageNow: UsageView = {
  seq: 1,
  agents: usageAt === "first" ? [] : ["claude", "codex", "agy", "grok"].map((id) => demoUsage(id, Date.now() - 12 * MIN)),
  asking: [],
};

/** Changes what is known, and gives the view the window is told. */
function usageBecomes(next: Partial<UsageView>): UsageView {
  usageNow = { ...usageNow, ...next, seq: usageNow.seq + 1 };
  return usageNow;
}

const demoUsageApi: Pick<Api, "usageCached" | "usageRefresh" | "onUsage"> = {
  usageCached: async () => usageNow,
  async usageRefresh(agents, force, forget = []) {
    forget.forEach((id) => usageAsked.delete(id));
    if (forget.length) usageBecomes({ agents: usageNow.agents.filter((one) => !forget.includes(one.agentId)) });
    for (const id of agents) {
      if (usageNow.asking.includes(id) || (!force && Date.now() - (usageAsked.get(id) ?? 0) < 90_000)) continue;
      usageAsked.set(id, Date.now());
      usageBecomes({ asking: [...usageNow.asking, id] });
      const takes = { claude: 800, codex: 1700, agy: 2900, grok: 1300 }[id] ?? 1000;
      window.setTimeout(() => {
        const before = usageNow.agents.find((one) => one.agentId === id);
        const failed = id === "agy" && usageFails-- > 0;
        const next: AgentUsage = failed
          ? { ...(before ?? { ...demoUsage(id, 0), windows: [], credits: null, fetchedAt: null }), status: "error", error: "Antigravity did not say what is left." }
          : demoUsage(id, Date.now());
        const view = usageBecomes({ agents: [...usageNow.agents.filter((one) => one !== before), next], asking: usageNow.asking.filter((one) => one !== id) });
        usageHearers.forEach((hear) => hear(view));
      }, usageAt === "slow" ? takes * 4 : takes);
    }
    return usageNow;
  },
  onUsage(handler) {
    usageHearers.add(handler);
    return () => usageHearers.delete(handler);
  },
};
const signInHearers = new Set<(event: SignInEvent) => void>();
const demoSignIns = new Map<string, { session: number; timers: number[] }>();
let demoSession = 0;

type SignInNews = SignInEvent extends infer E ? (E extends SignInEvent ? Omit<E, "agent" | "session"> : never) : never;

function tellSignIn(agent: string, session: number, news: SignInNews) {
  for (const hear of signInHearers) hear({ agent, session, ...news } as SignInEvent);
}

function endDemoSignIn(agent: string, how: "ok" | "wrong" | "cancelled") {
  const run = demoSignIns.get(agent);
  if (!run) return;
  demoSignIns.delete(agent);
  run.timers.forEach((timer) => window.clearTimeout(timer));
  const status = demoAgents.find((a) => a.id === agent);
  tellSignIn(agent, run.session, { type: "prompt", text: "" });
  if (how === "ok") {
    if (status) Object.assign(status, SIGNED_IN[agent] ?? { signedIn: true, hint: null });
    tellSignIn(agent, run.session, { type: "line", text: "Login successful." });
  } else if (how === "wrong") {
    tellSignIn(agent, run.session, { type: "line", text: "Login failed: that code was not right" });
  }
  tellSignIn(agent, run.session, {
    type: "ended",
    ok: how === "ok",
    cancelled: how === "cancelled",
    message: how === "wrong" ? "Login failed: that code was not right" : null,
  });
}

// The preview's agent commands: three have a newer version out. Claude Code and Codex can be
// updated from Settings, DeepSeek Harness is left to its app, and Antigravity and Grok Build are up to date.
// `?cliupdate=fail` makes Codex's update fail, `?cliupdate=none` has every agent up to date.
const cliAt = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("cliupdate");
const DEMO_CLI: Record<string, Omit<CliUpdate, "agent" | "current" | "newer" | "checkedAt">> = {
  claude: { latest: "2.1.354", kind: "native", canUpdate: true, command: "claude update", via: "its own installer", app: null },
  codex: { latest: "0.179.0", kind: "npm", canUpdate: true, command: "npm install -g @openai/codex@latest", via: "npm", app: null },
  agy: { latest: "1.5.31", kind: "native", canUpdate: true, command: "agy update", via: "its own installer", app: null },
  grok: { latest: "2.0.31", kind: "native", canUpdate: true, command: "grok update", via: "its own installer", app: null },
  dsh: { latest: "0.3.0-rc.4", kind: "app", canUpdate: false, command: null, via: "the DeepSeek Harness app", app: "DeepSeek Harness" },
  pi: { latest: "1.5.2", kind: "native", canUpdate: true, command: "pi update --self", via: "its own installer", app: null },
};

/** The preview's versions: a newer one is any that is not the one there. */
function demoCliUpdates(): CliUpdate[] {
  return demoAgents
    .filter((agent) => agent.installed && DEMO_CLI[agent.id])
    .map((agent) => {
      const known = DEMO_CLI[agent.id];
      const latest = cliAt === "none" ? (agent.version ?? null) : known.latest;
      const chosen = agent.source === "chosen";
      return {
        agent: agent.id,
        current: agent.version ?? null,
        ...known,
        latest,
        newer: Boolean(latest && agent.version && latest !== agent.version),
        ...(chosen ? { kind: "custom" as const, canUpdate: false, via: "the command chosen in Settings" } : {}),
        checkedAt: Date.now() - 4 * 60_000,
      };
    });
}

const cliHearers = new Set<(event: CliUpdateEvent) => void>();
const demoCliRuns = new Map<string, { session: number; timers: number[] }>();

type CliNews = CliUpdateEvent extends infer E ? (E extends CliUpdateEvent ? Omit<E, "agent" | "session"> : never) : never;

function tellCli(agent: string, session: number, news: CliNews) {
  for (const hear of cliHearers) hear({ agent, session, ...news } as CliUpdateEvent);
}

function endDemoCli(agent: string, how: "ok" | "fail" | "cancelled") {
  const run = demoCliRuns.get(agent);
  if (!run) return;
  demoCliRuns.delete(agent);
  run.timers.forEach((timer) => window.clearTimeout(timer));
  const status = demoAgents.find((a) => a.id === agent);
  if (how === "ok" && status) status.version = DEMO_CLI[agent]?.latest ?? status.version;
  const message = how === "fail" ? "npm error code EACCES: permission denied, rename '/usr/local/lib/node_modules/@openai/codex'" : null;
  if (message) tellCli(agent, run.session, { type: "line", text: message });
  tellCli(agent, run.session, { type: "ended", ok: how === "ok", cancelled: how === "cancelled", message, version: status?.version ?? null });
}

/** As in the app: a message sent under a command of Ruddy's keeps it, and one that starts a loop starts it. */
function sentAs(target: Thread, text: string, how?: import("./types").How) {
  if (!how) return;
  const mine = target.items.filter((item) => item.kind === "user").pop();
  if (mine?.kind === "user" && how.lead) mine.lead = how.lead;
  // As in the app: what was different about the team for its turn stays with the message.
  if (mine?.kind === "user" && how.teamNote?.length) {
    mine.teamNote = how.teamNote;
    if (how.teamShown?.length) mine.teamShown = how.teamShown;
  }
  if (how.every) target.repeat = { text, every: how.every, nextAt: Date.now() + how.every * 1000, runs: 1, since: Date.now() };
  changed(target);
}

/** The usual team of the sample data, as Settings would have it. */
let demoTeam: import("./types").Team = {
  members: {
    claude: { on: true, tags: ["writes code", "reviews code"] },
    codex: { on: true, tags: ["writes code", "makes pictures"] },
    agy: { on: true, tags: ["writes code", "writes articles", "writes docs", "searches the web", "reads long files", "makes pictures"] },
    grok: { on: true, tags: ["writes code", "explores codebases", "searches the web"] },
    dsh: { on: true, tags: ["writes code", "writes tests"] },
    pi: { on: false, tags: [] },
  },
};
/** Word for word what `team.rs` `words` gives the window. */
const demoTeamWords: import("./types").TeamWords = {
  instructions:
    "Do the work yourself unless the swarm list gives a part to another agent, or the user names one.\nHand a part off with the command below and a brief that names its files.\nWhen two agents fit for a part, ask the user about that part only.\nYou can also help workers finish the work when needed.",
  answering:
    "When one of them asks to be allowed a step, or asks a question, it reaches you from `wait`, or as a message after the step you are on. While they work, keep your own steps short: a long sleep or a loop that polls holds their requests back, and `wait` returns as soon as one asks. Allow what the brief you gave it calls for, deny what it does not, and leave alone what you are unsure of: the user sees every request too, and can answer it. Answer its questions yourself with `answer`, at once, wherever the brief, the project or what the user asked for settles them: look it up if you have to, and pick. Leave a question alone only where it turns on the user's own taste or wishes, and nothing they said tells you which. Once a worker has finished, the user no longer sees what it asked: if only they can decide, ask them here.",
  assembleSystem:
    "You are Ruddy, a manager. You do not do the work yourself: you hand parts of it to coding agents, your workers. Pick the workers for the task: which ones to ask, what each is asked for, and the model, reasoning level and speed each runs on.\n\nRules:\n- Ask only the workers the task needs, and switch the others off. Fewer is better: one worker is fine for a small task.\n- Give each worker you ask 1 to 4 tags: short lower-case phrases saying what you will ask it for. Use these exact phrases where one fits: {LISTED}. Otherwise two or three words of your own.\n- Play to each agent's strengths. Two workers should not get the same job unless one checks the other.\n- model: a value from that worker's list, or null to leave it on its own default. effort: one of that model's levels, or null. Bigger models and higher levels for hard, long or creative work; smaller and lower for quick or routine work.\n- fast: true only where that model says fast, and only when speed matters more than cost.\n- why: at most 8 words, for the user.\n- When a kind of work is named, pick the swarm that kind of work needs here, and fit the task to it if there is one.\n- With no task and no kind of work, pick a swarm for the kind of work this project shows.\n- If the kind of work makes no sense, change nothing: answer every worker as it is now, with why \"unclear\".\n- Keep what is there now where it still fits.\nAnswer with the JSON only.",
  forkNote:
    "[This thread is a fork. The conversation before this message was copied from the thread it was forked from, which goes on by itself.]\n{agents}Work asked for there and not finished is being done there: leave it. Do what the user's message below asks, and ask agents only for that.",
  message:
    "[From Ruddy, the app this thread runs in. The user's message follows.]\n{instructions}\n\nThe swarm for this turn:\n{swarm}\n\nThe command, one call each time, with the brief or message in single quotes and nothing else on the line:\n{call} agents\n{call} spawn --agent <id> --name <short-name> '<brief>'\n{call} list\n{call} wait [--timeout <seconds>] [<name> …]\n{call} read <name>\n{call} send <name> '<message>'\n{call} stop <name>\n{call} answer <name> '<reply>' ['<reply 2>' …]\n{call} allow <name>\n{call} deny <name> '<why>'\n`spawn` returns at once: the agent works in a thread of its own, in this folder, and its report reaches you as a message when its turn ends. Workers with different names can run in parallel on the same agent. {answering}\n\n",
  messageQuiet:
    "[From Ruddy, the app this thread runs in. The user's message follows.]\n{instructions}\n\nThe swarm for this turn:\n{swarm}\n\nThe command, one call each time, with the brief or message in single quotes and nothing else on the line:\n{call} agents\n{call} spawn --agent <id> --name <short-name> '<brief>'\n{call} list\n{call} wait [--timeout <seconds>] [<name> …]\n{call} read <name>\n{call} send <name> '<message>'\n{call} stop <name>\n`spawn` returns at once: the agent works in a thread of its own, in this folder, and its report reaches you as a message when its turn ends. Workers with different names can run in parallel on the same agent.\n\n",
  handoff:
    "[Asked by Ruddy, for the thread “{title}”. Other agents may be at work in this folder.]\nWork on your own within the brief and settle what it leaves open yourself. Ask only where you cannot go on without an answer.\n{start}\n\n{brief}",
  briefs: {
    claude:
      "Keep to the files named in the brief.\nEnd with what you changed and what you did not check.",
    codex:
      "Keep to the files named in the brief.\nEnd with the list of files you made or changed.",
    agy:
      "Keep to the files named in the brief.\nEnd with what you changed and what you did not check.",
    grok:
      "Keep to the files named in the brief.\nEnd with what you changed and what you did not check.",
    dsh:
      "Keep to the files named in the brief.\nEnd with what you changed and what you did not check.",
    pi:
      "Keep to the files named in the brief.\nEnd with what you changed and what you did not check.",
  },
};

/**
 * What an agent would draft: each prompt it was shown, with a line added for the goal and for each
 * style picked. A goal with "fail" in it fails, and one with "nothing" changes nothing.
 */
async function demoDraftPrompts(ask: DraftAsk): Promise<Drafted> {
  await pause(1600);
  const goal = /^Goal: (.*)$/m.exec(ask.text)?.[1] ?? "";
  if (/\bfail\b/i.test(goal)) throw "DeepSeek Harness did not answer.";
  const add = goal && goal !== "none given" ? [goal] : [];
  const styles = [...ask.text.matchAll(/^- (Strict review|Parallel coding|Concise diffs|Chinese output): (.*)$/gm)];
  for (const [, , line] of styles) add.push(line);
  if (!add.length) add.push("Say what you checked.");
  const drafts = /\bnothing\b/i.test(goal)
    ? []
    : ask.keys.flatMap((key) => {
        const now = new RegExp(`^### ${key}\\n[^\\n]*\\n<<<\\n([\\s\\S]*?)\\n>>>`, "m").exec(ask.text)?.[1];
        // A role is a line: the demo leaves those, as an agent may, unless one alone was asked for.
        if (now === undefined || (ask.keys.length > 1 && (key === "forkNote" || key.endsWith("-reads")))) return [];
        const text = key.endsWith("-reads") ? `${now} · ${add.join(" · ")}` : `${now}\n${add.join("\n")}`;
        return [{ key, text, why: styles[0]?.[1] ?? "From your goal" }];
      });
  return { drafts, ms: 1600 };
}

const DEMO_DRAFTS = "ruddy:demo-drafts";

function demoDrafts(): Record<string, KeptDraft> {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(DEMO_DRAFTS) ?? "{}");
    return kept && typeof kept === "object" ? (kept as Record<string, KeptDraft>) : {};
  } catch {
    return {};
  }
}

function keepDemoDrafts(all: Record<string, KeptDraft>) {
  try {
    localStorage.setItem(DEMO_DRAFTS, JSON.stringify(all));
  } catch {
    // A picture too big for the browser's store is kept for this run only.
  }
}

/** The sample projects' own usual teams, as Settings or the Team panel saved them. */
const demoProjectTeams: Record<string, import("./types").Team> = {};
const startEmpty = typeof location !== "undefined" && new URLSearchParams(location.search).has("start");
/** Projects added on the start screen (?start). */
const added: Project[] = [];

/** Whether a usual team for every project was saved: until then a new thread starts from the newest one's. */
/** A file that would go by its path, as if the app had kept a copy of it. */
async function demoKeep(file: File): Promise<Attachment> {
  const what = file.type.startsWith("audio/") ? "Audio" : file.type.startsWith("video/") ? "Video" : "File";
  const size = file.size < 1024 * 1024 ? `${Math.max(1, Math.round(file.size / 1024))} KB` : `${(file.size / 1024 / 1024).toFixed(1)} MB`;
  const name = file.name || "Pasted file";
  return { kind: "file", name, mediaType: file.type || "application/octet-stream", data: `/Users/you/.ruddy/attachments/files/demo/${name}`, detail: `${what} · ${size}`, thumb: null };
}

export const demoApi: Api = {
  ...demoPiApi,
  ...demoAgyApi,
  ...demoUsageApi,
  // ?start opens on the start screen: no projects yet.
  load: async () => (startEmpty ? { projects: [...added], threads: [], team: demoTeam, projectTeams: {}, teamWords: demoTeamWords } : { projects, threads: threads.map(summarize), team: demoTeam, projectTeams: { ...demoProjectTeams }, teamWords: demoTeamWords }),
  async setTeam(team, project) {
    if (!project) {
      if (team) demoTeam = team;
    } else if (team) demoProjectTeams[project] = team;
    else delete demoProjectTeams[project];
  },
  async teamApply(threadId, team, scope, note, shown, workers) {
    const lead = find(threadId);
    if (lead.status !== "working" && lead.status !== "waiting") return false;
    askedSample.applied(lead, team, scope, note, shown, workers);
    return true;
  },
  // As in the app: the newest thread Ruddy leads in the project, also where a usual team was saved.
  async teamCarried(project) {
    const newest = threads.filter((t) => t.projectId === project && t.team).sort((a, b) => b.createdAt - a.createdAt)[0];
    return newest?.team?.own ? structuredClone(newest.team.own) : null;
  },
  async agentOptions(agent = "claude", fresh = false) {
    if (modelsAt) await pause(demoTakes(agent) + 1000);
    // As in the app: an agent that is signed out lists nothing.
    if (demoAgents.find((a) => a.id === agent)?.signedIn === false) throw "That agent is not signed in.";
    if (modelsAt === "fail" && !fresh) throw "That agent did not list its models.";
    return offeredBy[agent] ?? offered;
  },
  browserStatus: async () => demoBrowserStatus(),
  onBrowser(handler) {
    demoBrowserHandlers.add(handler);
    return () => demoBrowserHandlers.delete(handler);
  },
  browserSwitches: async () => ({ ...demoSwitches }),
  async browserSwitch(which, on) {
    demoSwitches = { ...demoSwitches, [which]: on };
    if (which === "hidden") demoBrowserHandlers.forEach((handler) => handler(demoBrowserStatus()));
    return { ...demoSwitches };
  },
  ...demoBrowsersApi,
  alwaysApps: async () => structuredClone(demoAlwaysApps),
  codexComputerUseStatus: async () => ({ ready: true, label: "Ready", detail: "via ChatGPT.app" }),
  phoneStatus: async () => structuredClone(demoPhone),
  async phoneSet(agent, on) {
    if (agent === "codex") demoPhone = { ...demoPhone, codex: on, codexState: on ? "connected" : "off" };
    if (agent === "claude") demoPhone = { ...demoPhone, claude: on, claudeThreads: on ? 2 : 0 };
    if (agent === "agy") {
      demoPhone = { ...demoPhone, agy: on, agyState: on ? "starting" : "off", agyError: null };
      // The daemon takes a moment to come up.
      if (on)
        window.setTimeout(() => {
          if (demoPhone.agyState !== "starting") return;
          demoPhone = { ...demoPhone, agyState: "connected" };
          phoneChanged();
        }, 1200);
    }
    if (agent === "grok") {
      if (on) grokPhoneStarts();
      else demoPhone = { ...demoPhone, grok: false, grokState: "off", grokError: null, grokApprovals: [], grokTakeOverAs: null };
    }
    phoneChanged();
    return structuredClone(demoPhone);
  },
  async phoneKeepGoing(keep) {
    demoPhone = { ...demoPhone, keepGoing: keep };
    phoneChanged();
    return structuredClone(demoPhone);
  },
  async phoneAgyKeepGoing(keep) {
    demoPhone = { ...demoPhone, agyKeepGoing: keep };
    phoneChanged();
    return structuredClone(demoPhone);
  },
  async phoneAgyPair() {
    await pause(600);
    return { url: demoPhone.agyUrl, code: null, pairingRequired: false };
  },
  async phoneAgySync() {
    await pause(900);
    return 0;
  },
  async phoneGrokAnswer(challengeId, _code, approve) {
    const asked = demoPhone.grokApprovals.find((one) => one.challengeId === challengeId);
    demoPhone = {
      ...demoPhone,
      grokApprovals: demoPhone.grokApprovals.filter((one) => one !== asked),
      grokDevices:
        asked && approve
          ? [...demoPhone.grokDevices, { thumbprint: `grok-${challengeId}`, label: asked.label, lastSeen: Date.now() }]
          : demoPhone.grokDevices,
    };
    phoneChanged();
    return structuredClone(demoPhone);
  },
  async phoneGrokUnpair(thumbprint) {
    demoPhone = { ...demoPhone, grokDevices: demoPhone.grokDevices.filter((one) => one.thumbprint !== thumbprint) };
    phoneChanged();
    return structuredClone(demoPhone);
  },
  async phoneGrokTakeOver() {
    grokPhoneStarts();
    phoneChanged();
    return structuredClone(demoPhone);
  },
  async phoneGrokSync() {
    await pause(900);
    return 0;
  },
  phonePair: async () => ({ code: "VWWC-36QZ", expiresAt: Date.now() + 10 * 60_000 }),
  phonePaired: async () => false,
  async phoneRevoke(device) {
    demoPhone = { ...demoPhone, devices: demoPhone.devices.filter((one) => one.id !== device) };
    phoneChanged();
    return structuredClone(demoPhone);
  },
  async phoneUpdateServer() {
    demoPhone = { ...demoPhone, serverVersion: demoPhone.cliVersion };
    phoneChanged();
    return structuredClone(demoPhone);
  },
  onPhone(handler) {
    phoneListeners.add(handler);
    return () => phoneListeners.delete(handler);
  },
  async storageStats() {
    await pause(250);
    const archived = threads.filter((t) => t.archived).length + 1347;
    const active = threads.filter((t) => !t.archived).length + 190;
    return {
      threadsBytes: demoSizes.threads,
      outputsBytes: demoSizes.outputs + demoCleanable.bytes,
      picturesBytes: demoSizes.pictures,
      attachmentsBytes: demoSizes.attachments,
      activeThreads: active,
      archivedThreads: archived,
      cleanableArchivedThreads: demoCleanable.threads,
      cleanableBytes: demoCleanable.bytes,
      policy: { ...demoPolicy },
      eligibleArchive: demoPolicy.autoArchiveDays === null ? 0 : demoPolicy.autoArchiveDays <= 14 ? 77 : 41,
      eligibleCleanLogs: demoPolicy.cleanLogsDays === null ? 0 : Math.min(demoCleanable.threads, demoPolicy.cleanLogsDays <= 14 ? 1198 : 980),
      eligibleDelete:
        demoPolicy.autoDeleteDays === null ? 0 : demoPolicy.autoDeleteDays <= 30 ? 980 : demoPolicy.autoDeleteDays <= 90 ? 412 : 133,
      cleanableArchived: demoCleanableOf([demoTake.archived]),
      cleanableAll: demoCleanableOf([demoTake.archived, demoTake.open]),
    };
  },
  async storageSetPolicy(policy) {
    demoPolicy = { ...policy };
  },
  async storageCleanLogs() {
    await pause(1100);
    const done = { threadsCleaned: demoCleanable.threads, bytesFreed: demoCleanable.bytes };
    demoCleanable = { threads: 0, bytes: 0 };
    for (const t of threads) {
      if (!t.archived || t.logsCleaned) continue;
      t.logsCleaned = true;
      changed(t);
    }
    return done;
  },
  async storageClean(options) {
    await pause(1100);
    const parts = options.scope === "all" ? [demoTake.archived, demoTake.open] : [demoTake.archived];
    const before = demoCleanableOf(parts);
    let freed = 0;
    if (options.outputs) {
      freed += before.outputsBytes;
      demoCleanable = { threads: 0, bytes: 0 };
      if (options.scope === "all") {
        demoSizes.outputs -= demoTake.open.outputs;
        demoTake.open.outputs = 0;
      }
      for (const t of threads) {
        if (t.logsCleaned || t.status === "working" || t.status === "waiting") continue;
        if (options.scope === "archived" && !t.archived) continue;
        t.logsCleaned = true;
        changed(t);
      }
    }
    for (const part of parts) {
      if (options.pictures) {
        freed += part.pictures;
        demoSizes.pictures -= part.pictures;
        part.pictures = 0;
      }
      if (options.attachments) {
        freed += part.attachments;
        demoSizes.attachments -= part.attachments;
        part.attachments = 0;
      }
    }
    return { threadsCleaned: freed > 0 ? before.threads : 0, bytesFreed: freed };
  },
  async threadSessionExpired(threadId) {
    return expiredSessions.has(threadId);
  },
  async threadResetSession(threadId, withSummary) {
    const target = find(threadId);
    expiredSessions.delete(threadId);
    if (withSummary) await pause(1300);
    target.items.push({
      kind: "notice",
      id: id(),
      at: Date.now(),
      text: withSummary ? "New Claude Code session · from a summary of the earlier chat" : "New Claude Code session",
    });
    changed(target);
  },
  async forgetApp(threadId, appId) {
    if (threadId) {
      const target = find(threadId);
      target.apps = (target.apps ?? []).filter((one) => one.id !== appId);
      changed(target);
    } else {
      demoAlwaysApps = demoAlwaysApps.filter((one) => one.id !== appId);
      alwaysChanged();
    }
  },
  onAlwaysApps(handler) {
    alwaysListeners.add(handler);
    return () => alwaysListeners.delete(handler);
  },
  agentsStatus: (_fresh, check) =>
    // As in the app: each agent is heard of once it has answered, and all of them once the last has.
    Promise.all(
      demoAgents.map(async (agent) => {
        if (modelsAt) await pause(demoTakes(agent.id));
        const status = structuredClone(agent);
        statusHearers.forEach((hear) => hear(status, check));
        return status;
      }),
    ),
  onAgentStatus(handler) {
    statusHearers.add(handler);
    return () => statusHearers.delete(handler);
  },
  setAgentCommand: async (agent, path) => demoChoose(agent, path),
  async testAgentCommand(agent) {
    const status = demoAgents.find((a) => a.id === agent);
    await new Promise((done) => window.setTimeout(done, 400));
    if (status?.problem) throw "Nothing is at this path now.";
    if (!status?.installed) throw "Ruddy found no command to test.";
    return status.version ?? "1.0.0";
  },
  pickCommand: async () => null,
  async signIn(agent) {
    if (!demoAgents.some((a) => a.id === agent)) throw "Ruddy does not know that agent.";
    // As in the app: an agent signed in from an app of its own has that app opened, and nothing is followed.
    // Here the sign-in is simply taken as done there.
    const own = demoAgents.find((a) => a.id === agent);
    if (own?.app) {
      Object.assign(own, SIGNED_IN[agent] ?? { signedIn: true, hint: null });
      return 0;
    }
    if (demoSignIns.has(agent)) throw "That sign-in is already running. Finish it in your browser, or cancel it.";
    const session = ++demoSession;
    const at = (ms: number, news: SignInNews) => window.setTimeout(() => tellSignIn(agent, session, news), ms);
    // As in the app: Claude Code's page is caught as it opens it, and it prints a second address
    // whose page shows a code; Codex's app-server gives its page and says nothing else.
    // `?signin=slow` waits for a minute instead of seven seconds, to look at it.
    const takes = typeof location !== "undefined" && new URLSearchParams(location.search).get("signin") === "slow" ? 60000 : 7000;
    const news: Array<[number, SignInNews]> =
      agent === "codex"
        ? [
            [0, { type: "started", command: "codex app-server" }],
            [300, { type: "page", url: "https://auth.example.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback" }],
          ]
        : [
            [0, { type: "started", command: agent === "claude" ? "claude auth login" : `${agent} login` }],
            [300, { type: "page", url: "https://claude.example.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A64979%2Fcallback" }],
            [350, { type: "line", text: "Opening browser to sign in…" }],
            [500, { type: "link", url: "https://claude.example.com/oauth/authorize?code=true" }],
            [500, { type: "line", text: "If the browser didn't open, visit: https://claude.example.com/oauth/authorize?code=true" }],
            [650, { type: "prompt", text: "Paste code here if prompted >" }],
          ];
    demoSignIns.set(agent, {
      session,
      timers: [...news.map(([ms, said]) => at(ms, said)), window.setTimeout(() => endDemoSignIn(agent, "ok"), takes)],
    });
    return session;
  },
  async signInReply(agent, text) {
    if (!demoSignIns.has(agent)) throw "That sign-in has already ended.";
    endDemoSignIn(agent, text.trim() === "wrong" ? "wrong" : "ok");
  },
  async cancelSignIn(agent) {
    endDemoSignIn(agent, "cancelled");
  },
  async signOut(agent) {
    const status = demoAgents.find((a) => a.id === agent);
    if (status) Object.assign(status, SIGNED_OUT);
  },
  onSignIn(handler) {
    signInHearers.add(handler);
    return () => signInHearers.delete(handler);
  },
  async cliUpdates() {
    await new Promise((done) => window.setTimeout(done, 500));
    return demoCliUpdates();
  },
  async cliUpdate(agent) {
    const known = demoCliUpdates().find((update) => update.agent === agent);
    if (!known) throw "That agent is not installed.";
    if (!known.canUpdate) throw known.app ? `${known.app} updates it.` : "Ruddy does not update a command chosen in Settings.";
    if (demoCliRuns.has(agent)) throw "That update is already running.";
    const session = ++demoSession;
    const at = (ms: number, news: CliNews) => window.setTimeout(() => tellCli(agent, session, news), ms);
    const fails = agent === "codex" && cliAt === "fail";
    const said: Array<[number, CliNews]> = [
      [0, { type: "started", command: known.command ?? agent }],
      [400, { type: "line", text: `Current version: ${known.current}` }],
      [900, { type: "line", text: `Checking for updates to latest version...` }],
      [1700, { type: "line", text: `Downloading ${known.latest}…` }],
      [2600, { type: "line", text: fails ? "Unpacking…" : `Successfully updated from ${known.current} to version ${known.latest}` }],
    ];
    demoCliRuns.set(agent, {
      session,
      timers: [...said.map(([ms, news]) => at(ms, news)), window.setTimeout(() => endDemoCli(agent, fails ? "fail" : "ok"), 3200)],
    });
    return session;
  },
  async cancelCliUpdate(agent) {
    endDemoCli(agent, "cancelled");
  },
  async openCliApp() {},
  onCliUpdate(handler) {
    cliHearers.add(handler);
    return () => cliHearers.delete(handler);
  },
  pickProject: async () => null,
  chooseFolder: async () => "/Users/you/code/new-idea",
  async addProject(path) {
    const known = [...projects, ...added].find((p) => p.path === path);
    if (known) return structuredClone(known);
    const made: Project = { id: id(), name: path.split("/").filter(Boolean).pop() ?? path, path, addedAt: Date.now() };
    (startEmpty ? added : projects).push(made);
    return structuredClone(made);
  },
  recentFolders: async () => [
    { path: "/Users/you/code/ruddy-app", name: "ruddy-app", at: now - 3_600_000 },
    { path: "/Users/you/code/blog", name: "blog", at: now - 2 * 86_400_000 },
    { path: "/Users/you/work/api-server", name: "api-server", at: now - 7 * 86_400_000 },
    { path: "/Users/you/dotfiles", name: "dotfiles", at: now - 21 * 86_400_000 },
    { path: "/Users/you/Documents/thesis", name: "thesis", at: now - 30 * 86_400_000 },
    { path: "/Users/you/code/garden-planner", name: "garden-planner", at: now - 34 * 86_400_000 },
    { path: "/Users/you/Library/Application Support/notes-app", name: "notes-app", at: now - 40 * 86_400_000 },
    { path: "/Users/you/Documents/recipes", name: "recipes", at: now - 52 * 86_400_000 },
  ],
  removeProject: async () => false,
  getThread: async (threadId) => structuredClone(find(threadId)),
  async threadDo(threadId, action) {
    const target = find(threadId);
    // As in the app: Stop on a card for something the agent left running in the background.
    if (action.startsWith("background-stop:")) {
      const task = action.slice("background-stop:".length);
      await new Promise((done) => setTimeout(done, 600));
      for (const item of target.items) {
        if (item.kind === "background" && item.task === task && item.state === "running") Object.assign(item, { state: "stopped", endedAt: Date.now() });
      }
      changed(target);
      return;
    }
    // As in the app: what the rows over the composer do to a message that waits there.
    if (action.startsWith("waiting-")) {
      const [what, messageId] = action.split(":");
      const at = target.items.findIndex((item) => item.kind === "user" && item.id === messageId && (item.followUp === "held" || item.followUp === "notSent"));
      const item = target.items[at];
      if (item?.kind !== "user") throw "That message has already gone to the agent.";
      const busy = target.status === "working" || target.status === "waiting";
      if (what === "waiting-drop") target.items.splice(at, 1);
      else target.items[at] = { ...item, followUp: what === "waiting-free" && busy ? "held" : "notSent" };
      changed(target);
      return;
    }
    // As in the app: the last turn goes out of the conversation, and what was never sent stays.
    if (action === "undo") {
      undoLast(target);
      changed(target);
      return;
    }
    // As in the app: the strip ends, holds or carries on the thread's loop and goal.
    if (action === "loop-stop") target.repeat = null;
    else if (action === "loop-resume" && target.repeat) target.repeat = { ...target.repeat, held: null, nextAt: Date.now() + target.repeat.every * 1000 };
    else if (action === "loop-now" && target.repeat) {
      const loop = target.repeat;
      target.repeat = { ...loop, held: null, runs: loop.runs + 1, nextAt: Date.now() + loop.every * 1000 };
      post(target, loop.text);
      const mine = target.items.filter((item) => item.kind === "user").pop();
      if (mine?.kind === "user") mine.by = "loop";
    } else if (action === "goal-clear" || action === "goal-dismiss") target.goal = null;
    else if (action === "goal-resume" && target.goal) target.goal = { ...target.goal, state: "active", note: null };
    else throw "Ruddy does not know that.";
    changed(target);
    if (action === "goal-resume" || action === "loop-resume" || action === "loop-now") unarchive(threadId);
  },
  async report(kind, _projectId, agent, threadId) {
    const target = threadId ? find(threadId) : null;
    const who = target?.agent ?? agent;
    await new Promise((done) => setTimeout(done, 700));
    // As in the app: Claude Code names what fills its context; another agent's last count is shown.
    if (kind === "context") {
      const count = target?.tokens;
      if (!count?.window) return { sections: [] };
      const used = count.context ?? 0;
      const named = [
        { name: "System tools", tokens: 16_055, kind: "used" as const },
        { name: "Skills", tokens: 6_620, kind: "used" as const },
        { name: "System prompt", tokens: 2_970, kind: "used" as const },
        { name: "Memory files", tokens: 113, kind: "used" as const },
      ];
      const parts =
        who === "claude" && used > 25_758
          ? [{ name: "Messages", tokens: used - 25_758, kind: "used" as const }, ...named, { name: "Autocompact buffer", tokens: 33_000, kind: "buffer" as const }]
          : [];
      // Claude Code says who chose the window: on auto here, or a size picked with /autocompact.
      // Antigravity's is the user's pick on the card for the model, or where it compacts by itself.
      const source =
        who === "claude"
          ? count.window < 1_000_000
            ? "settings"
            : "model-default"
          : who === "agy" && target?.model && agyDefaultAt(target.model)
            ? agySaved.has(target.model)
              ? "settings"
              : "model-default"
            : isPointed(who) && target?.model
              ? pointSaved[who].has(target.model)
                ? "settings"
                : "model-default"
              : undefined;
      // Codex, Grok Build and Pi offer points that fit the model's window.
      const sizes = isPointed(who) ? compactSizes(count.window, ownAt(who, count.window)) : undefined;
      return { sections: [], context: { used, window: count.window, compactsAt: count.compactsAt ?? null, parts, source, sizes } };
    }
    // As in the app: DeepSeek Harness says what it is and how full the thread is, and has no limits to report.
    if (who === "dsh" && kind === "status") {
      const own = [
        { label: "Version", value: "0.2.2-rc.5" },
        { label: "Signed in with", value: "a DeepSeek account" },
        ...(target ? [{ label: "Session ID", value: "9874f2e8-dc31-413b-a5f6-bfb877658899" }] : []),
        ...(target?.goal ? [{ label: "Goal", value: `${target.goal.state === "paused" ? "Paused" : "Working towards it"}: ${target.goal.text}` }] : []),
      ];
      const context = target ? [{ title: "Context", rows: [{ label: "In use", value: "61.2k of 1m tokens", percent: 6 }] }] : [];
      return { sections: [{ title: "DeepSeek Harness", rows: own }, ...context] };
    }
    // As in the app: only some agents have something to say for themselves.
    if (who !== "claude" && who !== "codex") return { sections: [] };
    const week = Date.now() + (4 * 24 + 6) * 3600_000;
    const soon = Date.now() + 200 * 60_000;
    if (kind === "usage") {
      const limits =
        who === "claude"
          ? [
              { label: "5-hour window", value: "92% used", percent: 92, resetsAt: soon },
              { label: "This week", value: "27% used", percent: 27, resetsAt: week },
              { label: "This week · Opus", value: "43% used", percent: 43, resetsAt: week },
            ]
          : [
              { label: "This week", value: "9% used", percent: 9, resetsAt: week },
              { label: "Credits", value: "62,500" },
            ];
      const spent =
        who === "claude"
          ? [
              { label: "Tokens", value: "1.2m read · 34.1k written" },
              { label: "Cost at API prices", value: "$4.18" },
              { label: "Lines changed", value: "+212 −40" },
            ]
          : [{ label: "Tokens", value: "39.9k read (32.8k from the cache) · 10 written" }];
      return { sections: [...(target ? [{ title: "This thread", rows: spent }] : []), { title: "Plan limits", rows: limits }] };
    }
    if (who === "codex") {
      const own = [
        { label: "Version", value: "0.171.0" },
        { label: "Account", value: "you@example.com" },
        { label: "Plan", value: "Pro" },
        ...(target ? [{ label: "Session ID", value: "01a22b07-35a6-7fc0-97bd-f89ef0f8509b" }] : []),
      ];
      const context = target ? [{ title: "Context", rows: [{ label: "In use", value: "20k of 258.4k tokens", percent: 8 }] }] : [];
      return { sections: [{ title: "Codex", rows: own }, ...context] };
    }
    return {
      sections: [
        {
          title: "Claude Code",
          rows: [
            { label: "Version", value: "2.1.326" },
            { label: "Session ID", value: target ? "c529bd9a-94bc-4f0b-b6f0-6db2dccb065b" : "ea5a74ba-a859-4251-95c1-d767947129d0" },
            { label: "Login method", value: "Claude Max account" },
            { label: "Email", value: "you@example.com" },
            { label: "Model", value: "claude-opus-5-5" },
            { label: "MCP servers", value: "6 need auth, 2 failed" },
          ],
        },
        {
          title: "Context",
          rows: [
            { label: "In use", value: target ? "212.4k of 1m tokens" : "26.4k of 1m tokens", percent: target ? 21 : 3 },
            ...(target ? [{ label: "Messages", value: "186k" }] : []),
            { label: "System tools", value: "16.1k" },
            { label: "Skills", value: "6.6k" },
            { label: "System prompt", value: "3.8k" },
          ],
        },
      ],
    };
  },
  async setAgyAutoCompact(threadId, value) {
    const target = find(threadId);
    if (target.agent !== "agy") throw "Only an Antigravity thread takes this window.";
    if (target.status === "working" || target.status === "waiting") throw "Antigravity is at work in this thread. Pick a window once its turn is over.";
    const model = target.model;
    const fallback = model ? agyDefaultAt(model) : null;
    if (!model || !fallback) throw `Ruddy does not know where Antigravity compacts on ${model ?? "this model"}.`;
    const raw = model.startsWith("gemini-") ? 1_048_576 : 1_000_000;
    const used = target.tokens?.context ?? 0;
    if (value !== null && (value < 100_000 || value > raw)) throw "Pick between 100k and 1m tokens.";
    if (value !== null && used > 0 && used >= value - 50_000) throw "That much is in use already: pick a larger window, or compact first.";
    if (value === null) agySaved.delete(model);
    else agySaved.set(model, value);
    const window = value ?? fallback;
    for (const other of threads) {
      if (other.agent !== "agy" || other.model !== model || !other.tokens) continue;
      if (other.id !== threadId && (other.status === "working" || other.status === "waiting")) continue;
      other.tokens = { ...other.tokens, window, compactsAt: window };
      changed(other);
    }
    return { used, window, compactsAt: window, parts: [], source: value === null ? "model-default" : "settings" };
  },
  async setCodexAutoCompact(threadId, value) {
    return setPoint(threadId, "codex", value);
  },
  async setGrokAutoCompact(threadId, value) {
    return setPoint(threadId, "grok", value);
  },
  async setPiAutoCompact(threadId, value) {
    return setPoint(threadId, "pi", value);
  },
  async renameThread(threadId, title) {
    const target = find(threadId);
    const named = title.trim().split(/\s+/).join(" ").slice(0, 80);
    if (!named) throw "Write the new title after /rename.";
    target.title = named;
    changed(target);
  },
  async pinThreads(threadIds, pinned) {
    for (const id of threadIds) {
      const target = threads.find((t) => t.id === id);
      if (!target) continue;
      target.pinned = pinned;
      changed(target);
    }
  },
  async markUnread(threadIds, unread) {
    for (const id of threadIds) {
      const target = threads.find((t) => t.id === id);
      if (!target) continue;
      target.unread = unread;
      changed(target);
    }
  },
  async archiveThreads(threadIds, archived, exact) {
    const done: string[] = [];
    for (const id of exact ? threadIds : expandWithAsked(threads, threadIds)) {
      const target = threads.find((t) => t.id === id);
      // Only those whose mark changes, as in the app: Undo brings back no more than this did.
      if (!target || !!target.archived === archived) continue;
      if (archived && (target.status === "working" || target.status === "waiting")) target.status = "idle";
      target.archived = archived;
      changed(target);
      done.push(id);
    }
    return done;
  },
  async deleteThreads(threadIds) {
    const done: string[] = [];
    for (const id of expandWithAsked(threads, threadIds)) {
      const at = threads.findIndex((t) => t.id === id);
      if (at < 0) continue;
      threads.splice(at, 1);
      done.push(id);
    }
    return done;
  },
  async copySessionId(threadId) {
    find(threadId);
  },
  async openInTerminal() {
    throw PREVIEW_NOTE;
  },
  threadMenu: async () => {},
  async exportThread(threadId) {
    // As in the app, once a place has been picked: where the file was saved, and what opens it.
    const name = `${find(threadId).title.replace(/[^\p{L}\p{N} _-]+/gu, " ").replace(/\s+/g, " ").trim().slice(0, 60) || "Thread"}.md`;
    return { path: `/Users/you/Downloads/${name}`, shown: `~/Downloads/${name}`, app: "TextEdit" };
  },
  async openExport() {
    throw PREVIEW_NOTE;
  },
  teamAssemble: demoAssemble,
  draftPrompts: demoDraftPrompts,
  async sideAsk(threadId, question) {
    const target = find(threadId);
    // As in the app: only some agents can be asked on the side.
    if (!canAnswerAside(target.agent)) throw "This agent cannot answer on the side yet.";
    unarchive(threadId);
    target.lastActiveAt = Date.now();
    changed(target);
    const asked: SideExchange = { id: id(), question, askedAt: Date.now() };
    const chat = [...(sideChats.get(threadId) ?? []), asked];
    sideChats.set(threadId, chat);
    sideChanged(threadId);
    // As in the app, the answer comes later, wherever the window is by then.
    setTimeout(() => {
      const now = sideChats.get(threadId);
      const at = now?.findIndex((exchange) => exchange.id === asked.id) ?? -1;
      if (!now || at < 0) return;
      const said = question.toLowerCase().includes("which file")
        ? "`src-tauri/src/settings.rs`. `import_settings` starts at line 212, and the window calls it from `Settings.tsx`."
        : now.length > 1
          ? `Following on from “${now[now.length - 2].question}”: in the preview the agents are stand-ins, so this is where a real one would answer, knowing the earlier side questions too.`
          : "In the preview the agents are stand-ins: a real one would answer here, from what this thread knows.";
      sideChats.set(threadId, now.map((exchange, n) => (n === at ? { ...exchange, answer: said, answeredAt: Date.now() } : exchange)));
      sideChanged(threadId);
    }, 2500);
    return { threadId, exchanges: structuredClone(chat) };
  },
  async sideChats() {
    return [...sideChats].map(([threadId, exchanges]) => ({ threadId, exchanges: structuredClone(exchanges) }));
  },
  async sideClear(threadId) {
    sideChats.delete(threadId);
    sideChanged(threadId);
  },
  onSide(handler) {
    sideListeners.add(handler);
    return () => sideListeners.delete(handler);
  },
  async send(projectId, text, options, attachments = [], how) {
    // As in the app: a message from a project's home starts a new thread, on the agent picked.
    const agent = options.agent ?? "claude";
    const title = titleOf(text, attachments);
    const target = thread({ id: id(), projectId, title, agent, model: null });
    // As in the app: picked for Ruddy to lead, the thread is its own, with a team of its own if one was sent to stay.
    if (options.ruddy) target.team = { own: how?.team && how.teamScope === "thread" ? how.team : null };
    threads.push(target);
    const models = (offeredBy[target.agent] ?? offered).models;
    const model = models.find((m) => m.value === options.model);
    target.model = model?.resolved ?? models[1]?.resolved ?? null;
    post(target, text, attachments);
    sentAs(target, text, how);
    return { threadId: target.id };
  },
  async forkDraft(threadId, at) {
    const parent = find(threadId);
    const cut = cutOf(parent, at);
    const made: Thread = { ...structuredClone(parent), items: cut.items, carried: cut.items.length, status: "idle" };
    // As in the app: the message goes back in the box with what it carried.
    const attachments = at ? structuredClone(kept.get(at) ?? []) : [];
    return { thread: made, text: cut.text, attachments, at: cut.at };
  },
  async fork(threadId, at, text, options, attachments = []) {
    const parent = find(threadId);
    // As in the app: a model of another agent starts a plain new thread there.
    if (options.agent && options.agent !== parent.agent) return demoApi.send(parent.projectId, text, options, attachments);
    const cut = cutOf(parent, at);
    const title = titleOf(text, attachments);
    const target = thread({
      id: id(),
      projectId: parent.projectId,
      title,
      agent: parent.agent,
      model: parent.model,
      parentId: parent.id,
      forkedAt: cut.at,
      carried: cut.items.length,
      createdAt: Date.now(),
      items: cut.items,
    });
    threads.push(target);
    post(target, text, attachments);
    return { threadId: target.id };
  },
  async reply(threadId, text, options, attachments = [], how) {
    const target = find(threadId);
    // As in the app: a message sent while the session is gone goes on in a new one, from a summary.
    if (how?.freshSession) expiredSessions.delete(threadId);
    // As in the app: a model of another agent starts a thread of its own.
    if (options.agent && options.agent !== target.agent) {
      return demoApi.send(target.projectId, text, options, attachments, how);
    }
    // As in the app: a message sent while a plan of Codex's, Antigravity's or Grok Build's waits is the plan's answer, not yet.
    const plan = waitingCodexPlan(target);
    if (plan) {
      plan.state = "denied";
      target.status = "idle";
    }
    // As in the app: a message that takes a waiting one's place needs that one to be waiting still.
    const replaces = how?.replaces;
    const old = replaces
      ? target.items.findIndex((item) => item.kind === "user" && item.id === replaces && (item.followUp === "held" || item.followUp === "notSent"))
      : -1;
    if (replaces && old < 0) throw "That message has already gone to the agent.";
    if (old >= 0) target.items.splice(old, 1);
    unarchive(threadId);
    // A new run can turn on Ruddy in this thread. It also takes any changes to the team.
    if (target.status !== "working" && target.status !== "waiting") {
      if (options.ruddy && !target.team && !target.asked) target.team = { own: null };
      if (target.team && how?.team && how.teamScope === "thread") target.team = { own: how.team };
      if (target.team && how?.teamScope === "usual") target.team = { own: null };
    }
    // As in the app: /compact has the agent sum the thread up, and how full it is drops.
    if (text.trim() === "/compact" && target.tokens?.window && target.status === "idle") {
      const before = target.tokens.context ?? 0;
      target.items.push({ kind: "user", id: id(), at: Date.now(), text: "/compact", attachments: [] });
      target.status = "working";
      changed(target);
      setTimeout(() => {
        const size = target.tokens?.window ?? 0;
        const now = Math.round(size * 0.042);
        const short = (n: number) => (n >= 999_500 ? `${(n / 1e6).toFixed(1).replace(/\.0$/, "")}m` : `${(n / 1000).toFixed(1).replace(/\.0$/, "")}k`);
        target.tokens = { ...(target.tokens ?? { input: 0, output: 0 }), context: now };
        target.items.push({ kind: "notice", id: id(), at: Date.now(), text: `Conversation compacted: ${short(now)} tokens now, down from ${short(before)}.` });
        target.status = "idle";
        changed(target);
      }, 1600);
      return { threadId };
    }
    if (target.status === "working" || target.status === "waiting") {
      // As in the app: sent now, the running agent reads it after the step it is on. Queued, or
      // on DeepSeek Harness, which takes nothing mid-turn, it is held until the turn ends.
      const at = Date.now();
      const messageId = id();
      const refs = keep(messageId, attachments);
      const followUp = target.agent === "dsh" || how?.queue ? "held" : "queued";
      // As in the app: a team sent with it is in force at once. Sent now, Ruddy reads it with the words.
      if (target.team && how?.team) askedSample.applied(target, how.team, how.teamScope ?? "turn", how.teamNote ?? [], how.teamShown ?? [], [], followUp === "held");
      const item: Item = { kind: "user", id: messageId, at, text, attachments: refs, followUp, ...(how?.lead ? { lead: how.lead } : {}) };
      // Changed, a queued message stands where it stood.
      if (old >= 0 && followUp === "held") target.items.splice(old, 0, item);
      else target.items.push(item);
      target.lastActiveAt = at;
      changed(target);
      if (target.status === "working" && followUp === "queued") setTimeout(() => readFollowUps(target), 5000);
      return { threadId };
    }
    if (threadId === "t-arrow") {
      lookAgain(target, text, attachments);
      return { threadId };
    }
    if (threadId === "t-limit") {
      workAgain(target, text);
      return { threadId };
    }
    post(target, text, attachments);
    sentAs(target, text, how);
    return { threadId };
  },
  async answerApproval(threadId, approvalId, answer) {
    const target = find(threadId);
    const item = target.items.find((i) => i.id === approvalId);
    if (item?.kind !== "approval") return;
    unarchive(threadId);
    // As in the app: a plan of Codex's is carried out once approved, and otherwise just stays.
    if (waitingCodexPlan(target) === item) {
      item.state = answer === "deny" ? "denied" : "allowed";
      if (answer === "deny") {
        target.status = "idle";
        changed(target);
      } else if (target.agent === "agy") agyCarryOut(target, id, changed);
      else if (target.agent === "grok") grokCarryOut(target, id, changed);
      else carryOut(target);
      return;
    }
    item.state = answer === "once" ? "allowed" : answer === "always" ? "alwaysAllowed" : "denied";
    // As in the app: an app allowed is kept, for the thread or for every thread, and its next steps go ahead.
    if (item.app && answer !== "deny") {
      const app = { id: item.app, name: item.app };
      if (answer === "always") {
        if (!demoAlwaysApps.some((one) => sameApp(one, app))) demoAlwaysApps = [...demoAlwaysApps, app];
        alwaysChanged();
      } else if (!(target.apps ?? []).some((one) => sameApp(one, app))) target.apps = [...(target.apps ?? []), app];
      const at = Date.now();
      target.items.push(appStep(at, item.app, `Pressed a key in ${item.app}`), appStep(at + 1, item.app, `Looked at ${item.app}`));
    }
    // A thread Ruddy asked for carries on, ends its turn and reports to the thread that asked.
    if (askedSample.answered(target, answer, item)) return;
    readFollowUps(target);
    target.status = "idle";
    target.items.push({ kind: "notice", id: id(), at: Date.now(), text: PREVIEW_NOTE });
    changed(target);
  },
  async answerQuestions(threadId, approvalId, answers) {
    const target = find(threadId);
    const item = target.items.find((i) => i.id === approvalId);
    if (item?.kind !== "approval" || !item.ask) return;
    unarchive(threadId);
    item.ask = { ...item.ask, answers };
    item.state = "allowed";
    for (const step of target.items) if (step.kind === "tool" && step.name === "AskUserQuestion") step.state = "ok";
    target.status = "idle";
    target.items.push({ kind: "notice", id: id(), at: Date.now(), text: PREVIEW_NOTE });
    changed(target);
  },
  async stop(threadId) {
    const target = find(threadId);
    target.status = "idle";
    // As in the app: what was waiting for an answer can no longer be answered.
    for (const item of target.items) if (item.kind === "approval" && item.state === "pending") item.state = "expired";
    target.items.push({ kind: "notice", id: id(), at: Date.now(), text: "Stopped." });
    // Follow-ups the agent never read stay, marked as not sent.
    const unread = target.items.filter((item) => item.kind === "user" && (item.followUp === "queued" || item.followUp === "held"));
    target.items = [
      ...target.items.filter((item) => !unread.includes(item)),
      ...unread.map((item): Item => ({ ...item, followUp: "notSent" }) as Item),
    ];
    changed(target);
    askedSample.stopped(target);
  },
  review: async (projectId) =>
    projectId === "p-ruddy"
      ? demoReview()
      : projectId === "p-duck"
        ? duckReview()
        : projectId === "p-film"
          ? filmReview()
          : { isRepo: true, branch: "main", files: [] },
  // The commit card's git, played out on the sample: nothing is written anywhere.
  async gitCommit(_projectId, paths, message, branch) {
    await pause(700);
    if (branch) {
      demoGit.branch = branch;
      demoGit.upstream = null;
      demoGit.ahead = 0;
    }
    const hash = Math.random().toString(16).slice(2, 9);
    paths.forEach((path) => demoGit.committed.add(path));
    if (demoGit.branch !== "main" || !demoGit.pr) demoGit.ahead += 1;
    demoGit.last = { hash, subject: message.split("\n")[0], message, paths };
    return hash;
  },
  async gitPush() {
    await pause(900);
    demoGit.ahead = 0;
    demoGit.last = null;
    demoGit.upstream = `origin/${demoGit.branch}`;
  },
  async gitCreatePr() {
    await pause(1100);
    if (demoGit.branch === "main") throw new Error("A pull request needs a branch other than main.");
    demoGit.pr = { number: 128, url: "https://github.com/you/ruddy-app/pull/128", state: "OPEN" };
    return demoGit.pr.url;
  },
  gitPr: async () => demoGit.pr,
  async gitUndoCommit(_projectId, hash) {
    const last = demoGit.last;
    if (!last || last.hash !== hash) throw new Error("Another commit came after it, so it was left as it is.");
    last.paths.forEach((path) => demoGit.committed.delete(path));
    demoGit.ahead = Math.max(0, demoGit.ahead - 1);
    demoGit.last = null;
    return last.message;
  },
  reviewPackage: async (_projectId, _folder, name) => ({ files: packageFiles(name), more: 0 }),
  reviewLines: async (_projectId, path, start, end) => (DEMO_NOW[path] ?? FILM_LINES[path] ?? []).slice(Math.max(start, 1) - 1, end),
  async reviewImage(projectId, path, before) {
    if (projectId === "p-film") {
      const sample = filmFile(path)?.picture;
      if (!sample || before) throw new Error("This picture is not in the sample.");
      return sample;
    }
    const picture = DEMO_PICTURES[path]?.[before ? "before" : "after"];
    if (!picture) throw new Error("This picture is not in the sample.");
    return picture;
  },
  reviewMediaUrl(projectId, path, before) {
    if (projectId === "p-film") {
      const sample = filmFile(path);
      if (sample?.clip) return clips.get(sample.clip) ?? "";
      return sample?.notes && !before ? tune(sample.notes) : "";
    }
    const notes = DEMO_SOUNDS[path]?.[before ? "before" : "after"];
    return notes ? tune(notes) : "";
  },
  revealFile: async () => {},
  pictureUrl: (_threadId, picture) => sampleUrl(picture),
  stepOutput: async (_threadId, stepId) => printed.get(stepId) ?? null,
  stepDetail: async (_threadId, stepId) => detailed.get(stepId) ?? null,
  // The preview has no files: a name counts as a picture of the project if there is a drawing for it.
  async mediaFind(_projectId, names) {
    return names
      .filter((name) => hasSample(name.split("/").pop() ?? ""))
      .map((name) => ({
        name,
        path: name.replace(/^\.\//, ""),
        kind: "image" as const,
        mediaType: name.endsWith(".png") ? "image/png" : "image/jpeg",
        bytes: 249 * 1024,
        modified: 0,
      }));
  },
  mediaUrl: (_projectId, file) => sampleUrl(sample(file.path.split("/").pop() ?? "", 0)),
  // The preview has no model to ask: a reply about mocks gets the answers the real one gave, any other question two.
  async replyAnswers(threadId, itemId) {
    await new Promise((done) => window.setTimeout(done, 600));
    const item = threads.find((thread) => thread.id === threadId)?.items.find((each) => each.id === itemId);
    if (item?.kind !== "text" || !asksUser(item.text)) return [];
    return /\bmock\b/i.test(item.text) ? ["Mock A", "Mock B", "Mock both"] : ["Yes", "Not now"];
  },
  // The preview has no files: a link to one is there unless its name says gone, a folder if it has no ending.
  async linksAbout(projectId, hrefs, inProjectOnly) {
    const root = projectId === "p-ruddy" ? "/Users/you/code/ruddy-app/" : "/Users/you/Desktop/project/rapamycin/";
    const files = hrefs.map((href) => {
      const path = decodeURIComponent(href.replace(/^file:\/\//i, "")).replace(/(:\d+){1,2}$|#L\d+.*$/, "");
      const whole = new URL(path.startsWith("/") ? path : path.startsWith("~/") ? `/Users/you/${path.slice(2)}` : `${root}${path.replace(/^\.\//, "")}`, "file:///").pathname;
      const inProject = whole.startsWith(root);
      const kind = /gone|missing/.test(whole) ? ("gone" as const) : /\.[a-z0-9]+$/i.test(whole) ? ("file" as const) : ("folder" as const);
      return { href, path: whole, shown: inProject ? whole.slice(root.length) : whole.replace(/^\/Users\/you/, "~"), kind, inProject };
    });
    return inProjectOnly ? files.filter((file) => file.inProject) : files;
  },
  async linkApp(path) {
    const ending = path.split(".").pop()?.toLowerCase() ?? "";
    const app = ({ mp4: "QuickTime Player", mov: "QuickTime Player", png: "Preview", jpg: "Preview", gif: "Preview", pdf: "Preview", md: "WeRead", py: "Visual Studio Code", json: "Firefox", html: "Firefox" } as Record<string, string>)[ending];
    return ending === "command" || !app ? { app: null, opens: false } : { app, opens: true };
  },
  async linkOpen(path) {
    const app = await demoApi.linkApp(path);
    return app.opens ? { how: "app" as const, app: app.app } : { how: "finder" as const, app: null };
  },
  linkReveal: async () => {},
  async previewFile(source) {
    const path = source.kind === "path" ? source.path : (kept.get(source.messageId)?.[source.index].data ?? "");
    const name = path.split("/").pop() ?? path;
    const file: PreviewFile = { path, name, kind: "none", mediaType: null, bytes: 0, modified: 1, text: null, refused: null };
    if (/gone|missing/.test(name)) throw `${name} is no longer there.`;
    if (/huge/.test(name)) return { ...file, bytes: 5.2 * 1024 * 1024, refused: "tooBig" };
    if (hasSample(name)) return { ...file, kind: "image", mediaType: name.endsWith(".png") ? "image/png" : "image/jpeg", bytes: 249 * 1024 };
    if (/\.(mp3|wav)$/.test(name)) return { ...file, kind: "audio", mediaType: "audio/mpeg", bytes: 41 * 1024 };
    if (name.endsWith(".pdf")) return { ...file, kind: "pdf", mediaType: "application/pdf", bytes: demoPdf(name).length };
    const text = Object.entries(DEMO_FILES).find(([end]) => path.endsWith(end))?.[1] ?? `The preview has no files.\n${path}\n`;
    return { ...file, kind: "text", bytes: text.length, text };
  },
  previewPath: async (source) => (source.kind === "path" ? source.path : (kept.get(source.messageId)?.[source.index].name ?? "")),
  previewUrl(file) {
    if (file.kind === "audio") return tune([523.25, 659.25, 783.99, 1046.5]);
    return file.kind === "pdf" ? `data:application/pdf;base64,${btoa(demoPdf(file.name))}` : sampleUrl(sample(file.name, 0));
  },
  watchProject: async () => {},
  onFiles: () => () => {},
  onThread(handler) {
    listeners.add(handler);
    return () => listeners.delete(handler);
  },
  // The sample never tidies by itself, so no thread is deleted behind the window's back.
  onThreadsDeleted: () => () => {},
  // There is no page under the tab in a browser; the pane draws a stand-in and these keep it in step.
  async pageOpen(target) {
    const kind = target.kind === "artifact" ? "artifact" : "local";
    window.setTimeout(() => pageListeners.forEach((handler) => handler({ event: "loaded", kind, address: "" })), 500);
    return { kind, address: target.kind === "address" ? target.url : "", loaded: false };
  },
  pageBounds: async () => {},
  pageShow: async () => {},
  pageReload: async () => {},
  pageClose: async () => {},
  onPage(handler) {
    pageListeners.add(handler);
    return () => pageListeners.delete(handler);
  },
  onLink: () => () => {},
  onMenu: () => () => {},
  // The browser has no menu bar of the app's: ⌘⇧V pastes as text by itself there.
  onPasteText: () => () => {},
  // The sample's drafts stay in this browser, as the app keeps them on disk.
  async draftsLoad() {
    return Object.values(demoDrafts());
  },
  async draftSave(key, text, attachments) {
    const all = demoDrafts();
    const cards = attachments ?? all[key]?.attachments ?? [];
    if (!text.trim() && cards.length === 0) delete all[key];
    else all[key] = { key, text, attachments: cards, at: Date.now() };
    keepDemoDrafts(all);
  },
  async draftClear(key) {
    const all = demoDrafts();
    delete all[key];
    keepDemoDrafts(all);
  },
  async messageAttachments(messageId) {
    const found = kept.get(messageId);
    if (!found) throw "What this message carried is no longer kept.";
    return structuredClone(found);
  },
  async chooseFiles() {
    const files = await pickInBrowser();
    return Promise.all(
      files.map((file) =>
        fromFile(file, demoKeep).then(
          (attachment): Loaded => ({ ok: true, attachment }),
          (error): Loaded => ({ ok: false, name: file.name, error: String(error) }),
        ),
      ),
    );
  },
  readFiles: async () => [],
  keepFile: demoKeep,
  screenshot: async () => sampleScreenshot(),
  chooseProjectFiles: async (projectPath) => [`${projectPath}/src/styles.css`],
  startDictation: async (locale) => talk(locale),
  voiceView: async () => structuredClone(demoVoice),
  voiceActive: async () => ({ id: demoVoice.active, name: demoVoiceName() }),
  async voiceUse(id) {
    demoVoice.active = id;
  },
  async voiceModel(id, model) {
    for (const provider of demoVoice.providers) if (provider.id === id) provider.model = model;
  },
  // The preview asks nobody: a key with "bad" in it is refused, one that ends in "tale" is refused later, by Test.
  async voiceSaveKey(id, key) {
    await new Promise((done) => window.setTimeout(done, 900));
    const provider = demoVoice.providers.find((each) => each.id === id);
    if (!provider || key.includes("bad")) throw { field: "key", message: `${provider?.name} refused this key. Not saved.` } satisfies VoiceRefusal;
    provider.key = { from: "saved", tail: key.trim().slice(-4) };
    demoVoice.active = id;
  },
  async voiceSaveCustom(url, model, key) {
    await new Promise((done) => window.setTimeout(done, 900));
    if (!/^https?:\/\/./.test(url)) throw { field: "url", message: "The base URL starts with http:// or https://." } satisfies VoiceRefusal;
    if (url.includes("bad")) throw { field: "url", message: `Nothing answers at ${new URL(url).host}. Not saved.` } satisfies VoiceRefusal;
    demoVoice.custom = { url, model, hasKey: Boolean(key) || Boolean(demoVoice.custom?.hasKey), tail: key.slice(-4) || demoVoice.custom?.tail || null };
    demoVoice.active = "custom";
  },
  async voiceRemove(id) {
    if (demoVoice.active === id) demoVoice.active = "system";
    if (id === "custom") demoVoice.custom = null;
    for (const provider of demoVoice.providers) if (provider.id === id) provider.key = null;
  },
  voiceTyping: async () => {},
  async stopDictation() {
    const said = speech;
    hush();
    if (!said) return;
    const { session } = said;
    const provider = demoVoice.providers.find((each) => each.id === demoVoice.active);
    if (provider?.key?.from === "saved" && provider.key.tail === "tale") {
      const title = `${provider.name} refused the key`;
      setTimeout(() => tell({ session, type: "error", code: "key", message: `${title}. 401: Invalid API key.`, title, detail: "401: Invalid API key." }), 900);
      return;
    }
    const inCloud = demoVoice.active !== "system";
    setTimeout(() => tell({ session, type: "done", text: said.words.slice(0, said.heard).join(said.space), reason: "stop" }), inCloud ? 900 : 300);
  },
  async cancelDictation() {
    const said = speech;
    hush();
    if (said) tell({ session: said.session, type: "cancelled" });
  },
  onDictation(handler) {
    hearers.add(handler);
    return () => hearers.delete(handler);
  },
  onFileDrag: () => () => {},
  openPrivacySettings: async () => {},
};

/** The browser's own file picker, standing in for the app's. */
function pickInBrowser(): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.addEventListener("change", () => resolve(Array.from(input.files ?? [])), { once: true });
    input.addEventListener("cancel", () => resolve([]), { once: true });
    input.click();
  });
}

/** A drawn stand-in for a screenshot: a dark composer whose send button lost its arrow. */
function sampleScreenshot(): Attachment {
  const canvas = document.createElement("canvas");
  canvas.width = 1200;
  canvas.height = 750;
  const ctx = canvas.getContext("2d");
  if (ctx) {
    ctx.fillStyle = "#2d261b";
    ctx.fillRect(0, 0, 1200, 750);
    ctx.fillStyle = "#6c5834";
    ctx.beginPath();
    ctx.roundRect(80, 90, 520, 40, 20);
    ctx.roundRect(80, 160, 340, 40, 20);
    ctx.fill();
    ctx.strokeStyle = "#8b7b59";
    ctx.lineWidth = 10;
    ctx.beginPath();
    ctx.roundRect(60, 470, 1080, 200, 60);
    ctx.stroke();
    ctx.fillStyle = "#e9b949";
    ctx.beginPath();
    ctx.arc(1040, 570, 52, 0, Math.PI * 2);
    ctx.fill();
  }
  const data = canvas.toDataURL("image/png").split(",")[1] ?? "";
  return { kind: "image", name: "screenshot.png", mediaType: "image/png", data, detail: "", thumb: null };
}

const demoVoice: VoiceView = {
  active: "system",
  providers: [
    { id: "openai", name: "OpenAI", env: "OPENAI_API_KEY", keysUrl: "https://platform.openai.com/api-keys", models: [{ id: "gpt-transcribe", hint: "" }], model: "gpt-transcribe", key: { from: "saved", tail: "3fK9" } },
    {
      id: "groq", name: "Groq", env: "GROQ_API_KEY", keysUrl: "https://console.groq.com/keys",
      models: [{ id: "whisper-large-v3-turbo", hint: "Faster, costs less" }, { id: "whisper-large-v3", hint: "More accurate" }],
      model: "whisper-large-v3-turbo", key: { from: "env" },
    },
    {
      id: "gemini", name: "Gemini", env: "GEMINI_API_KEY", keysUrl: "https://aistudio.google.com/apikey",
      models: [{ id: "gemini-3.6-flash", hint: "More accurate" }, { id: "gemini-3.5-flash-lite", hint: "Faster, costs less" }],
      model: "gemini-3.6-flash", key: null,
    },
    { id: "siliconflow", name: "SiliconFlow", env: "SILICONFLOW_API_KEY", keysUrl: "https://cloud.siliconflow.cn/account/ak", models: [{ id: "FunAudioLLM/SenseVoiceSmall", hint: "" }], model: "FunAudioLLM/SenseVoiceSmall", key: null },
  ],
  custom: null,
};

function demoVoiceName(): string {
  if (demoVoice.active === "custom") return demoVoice.custom ? new URL(demoVoice.custom.url).host : "";
  return demoVoice.providers.find((each) => each.id === demoVoice.active)?.name ?? "";
}

const SAMPLE_SPEECH = "Check the paperclip and the plus button as well, they use the same grey.";
const hearers = new Set<(event: DictationEvent) => void>();
let sessions = 0;
let speech: { session: number; words: string[]; space: string; heard: number; timers: number[] } | null = null;

function tell(event: DictationEvent) {
  hearers.forEach((hearer) => hearer(event));
}

function hush() {
  speech?.timers.forEach((timer) => clearInterval(timer));
  speech = null;
}

/** Pretends to hear the sample sentence, a word at a time, the way the helper reports it. */
function talk(locale: DictationLocale): number {
  hush();
  const session = ++sessions;
  const chinese = (locale ?? navigator.language).startsWith("zh");
  const words = locale === "zh-CN+en-US"
    ? ["请", "帮我", "检查", " the", " login", " page ", "有没有", "问题", "？"]
    : chinese ? ["请", "检查", "一下", "回形针", "和", "加号", "按钮", "的", "颜色", "。"] : SAMPLE_SPEECH.split(" ");
  const said = { session, words, space: chinese ? "" : " ", heard: 0, timers: [] as number[] };
  speech = said;
  const start = setTimeout(() => {
    tell({ session, type: "listening", locale: locale ?? navigator.language });
    said.timers.push(
      window.setInterval(() => {
        const talking = said.heard < said.words.length;
        tell({ session, type: "level", value: talking ? 0.3 + Math.random() * 0.6 : Math.random() * 0.08 });
      }, 70),
      window.setInterval(() => {
        if (said.heard >= said.words.length) return;
        said.heard += 1;
        // A cloud provider has no words until the end.
        if (demoVoice.active !== "system") return;
        // Words settle a few at a time; the newest stay open to change.
        const settled = said.heard === said.words.length ? said.heard : Math.floor(said.heard / 5) * 5;
        tell({
          session,
          type: "text",
          final: said.words.slice(0, settled).join(said.space),
          volatile: said.words.slice(settled, said.heard).join(said.space),
        });
      }, 320),
    );
  }, 450);
  said.timers.push(start);
  return session;
}

/** As threads.rs has it: the threads named, then every Worker one of them leads, each once. Forks are not followed. */
function expandWithAsked(all: { id: string; asked?: { by: string } | null }[], ids: string[]): string[] {
  const named = new Set(ids);
  const out = [...new Set(ids)];
  for (const t of all) if (t.asked && named.has(t.asked.by) && !out.includes(t.id)) out.push(t.id);
  return out;
}
