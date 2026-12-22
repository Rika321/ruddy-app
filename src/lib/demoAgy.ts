// Antigravity in the browser preview: its row in Settings, its models, and what is left of its
// plan. `?agy=out` shows it signed out, `?agy=missing` not installed.

import type { Api } from "./api";
import type { AgentOptions, AgentStatus, Item, ModelOption, Page, Thread, Todo } from "./types";

const at = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("agy");

export const demoAgyAgent: AgentStatus = {
  id: "agy",
  name: "Antigravity",
  installed: true,
  supported: true,
  version: "1.5.31",
  path: "~/.local/bin/agy",
  source: "folder",
  signedIn: true,
  email: "you@gmail.com",
  plan: "Google AI Ultra",
  hint: null,
};
if (at === "out") Object.assign(demoAgyAgent, { signedIn: false, email: null, plan: null, hint: "sign in" });
if (at === "missing") Object.assign(demoAgyAgent, { installed: false, signedIn: null, email: null, plan: null, version: null, path: null, source: null, hint: "not installed" });

const FOUR = ["low", "medium", "high", "xhigh"];
const THREE = ["low", "medium", "high"];

function model(value: string, name: string, efforts: string[], group: string): ModelOption {
  return { value, name, description: "", resolved: value, efforts, autoMode: true, fast: false, group };
}

export const agyOffered: AgentOptions = {
  models: [
    model("gemini-4-neon", "Gemini 4 Neon", FOUR, "Gemini"),
    model("gemini-4-carbon", "Gemini 4 Carbon", THREE, "Gemini"),
    model("gemini-4-hydrogen", "Gemini 4 Hydrogen", FOUR, "Gemini"),
    model("claude-opus-5-5", "Claude Opus 5.5", THREE, "Claude"),
    model("claude-sonnet-5-5", "Claude Sonnet 5.5", THREE, "Claude"),
    model("gemini-pro-orchestrator-neon", "Orchestrator (Neon)", [], "Orchestrator"),
    model("gemini-pro-orchestrator", "Orchestrator (Carbon)", [], "Orchestrator"),
    model("gemini-pro-orchestrator-argon", "Orchestrator (Argon)", [], "Orchestrator"),
  ],
  modes: [
    { value: "default", name: "Ask first", description: "asks before edits and commands", risky: false },
    { value: "accept-edits", name: "Accept edits", description: "edits files without asking, asks before commands", risky: false },
    { value: "auto", name: "Auto", description: "edits and runs safe commands, asks before what can’t be undone", risky: false },
    { value: "plan", name: "Plan", description: "plans first, asks before edits and commands", risky: false },
    { value: "full-access", name: "Full access", description: "edits files and runs commands without asking, as Antigravity’s Turbo", risky: true },
  ],
  defaultMode: "default",
  defaultModel: "gemini-4-neon",
  defaultEffort: "high",
  defaultSource: "Antigravity’s own default",
  // As agy.rs offers them: its own commands and a skill, without Plan, Usage and Schedule.
  commands: [
    { name: "goal", typed: "/goal", description: "Run until the specified goal is completely finished.", hint: "<what must be true>" },
    { name: "compact", typed: "/compact", description: "Compact the conversation now (summarize history to free up the context window).", hint: "" },
    { name: "browser", typed: "/browser", description: "Invoke a browser agent for web tasks.", hint: "" },
    { name: "grill-me", typed: "/grill-me", description: "Interview me to align on a plan.", hint: "" },
    { name: "teamwork", typed: "/teamwork", description: "Invoke a team of agents to autonomously tackle large projects.", hint: "" },
    { name: "learn", typed: "/learn", description: "Reflect on recent successes or corrections to capture reusable skills or rules.", hint: "" },
    { name: "boost", typed: "/boost", description: "Invoke the Boost multi-agent orchestrator for complex tasks.", hint: "" },
    { name: "swarm", typed: "/swarm", description: "Run a swarm: several agents working in parallel on one task, each in its own conversation.", hint: "" },
    { name: "antigravity-guide", typed: "/antigravity-guide", description: "Guide and live docs workflow for Google Antigravity.", hint: "" },
  ],
};

const DAY = 86_400_000;

export const demoAgyApi: Pick<Api, "agyUsage"> = {
  async agyUsage() {
    await new Promise((done) => setTimeout(done, 600));
    const now = Date.now();
    return [
      { name: "Gemini", week: 99, hours: 99, weekResetsAt: now + 6 * DAY, hoursResetsAt: now + 4 * 3_600_000 },
      { name: "Claude and GPT", week: 100, hours: 100, weekResetsAt: null, hoursResetsAt: null },
    ];
  },
};

// ---- Its plans, checklists and walkthroughs (agy.rs) ----

type Sketch = Partial<Thread> & Pick<Thread, "id" | "projectId" | "title">;
const DUCK = "/Users/you/code/duck-dash";
const BRAIN = "/Users/you/.gemini/antigravity-cli/brain";

const PAUSE_PLAN = `# Add a pause key to Duck Dash

## Goal
Press **P** or **Esc** to pause and resume, with a "Paused" overlay over the frozen game.

## Proposed Changes

### Game loop
#### [MODIFY] [game.ts](file://${DUCK}/src/game.ts)
Keep a \`paused\` flag. Skip \`update()\` while paused; keep drawing.

#### [NEW] [pause.ts](file://${DUCK}/src/pause.ts)
\`togglePause()\` and \`drawPaused(ctx)\` for the overlay.

### Input
#### [MODIFY] [input.ts](file://${DUCK}/src/input.ts)
Call \`togglePause()\` on \`KeyP\` and \`Escape\`.

## Verification Plan
### Automated Tests
\`\`\`sh
npm test -- pause
\`\`\`
### Manual Verification
Run \`npm run dev\`, press P mid-jump: the duck holds still under "Paused".
`;

const PAUSE_WALK = `# Walkthrough: a pause key for Duck Dash

## Changes Made
- [game.ts](file://${DUCK}/src/game.ts#L40-L52): \`update()\` is skipped while \`paused\`; drawing goes on.
- [pause.ts](file://${DUCK}/src/pause.ts): new, with \`togglePause()\` and the "Paused" overlay.
- [input.ts](file://${DUCK}/src/input.ts#L18-L21): **P** and **Esc** toggle the pause.

## Verification
- \`npm test -- pause\`: 3 new tests pass, 41 in all.
`;

const SQUASH_PLAN = `# Squash the duck when it lands

## Proposed Changes
#### [MODIFY] [duck.ts](file://${DUCK}/src/duck.ts)
Scale the sprite to 120% wide and 80% high for 90 ms on landing, then back.

## Verification Plan
\`npm test -- duck\`, and a landing in \`npm run dev\`.
`;

const SQUASH_WALK = `# Walkthrough: a squash on landing

## Changes Made
- [duck.ts](file://${DUCK}/src/duck.ts#L61-L74): \`land()\` starts a 90 ms squash, eased back.

## Verification
- \`npm test -- duck\`: 12 pass, 2 of them new.
`;

const PAUSE_STEPS = ["Add a paused flag to the game loop", "Draw the Paused overlay", "Bind P and Esc to pause", "Run the tests and write a walkthrough"];

function steps(titles: string[], done: number, on: boolean): Todo[] {
  return titles.map((title, index) => ({ title, status: index < done ? "done" : index === done && on ? "in_progress" : "pending" }));
}

function doc(title: string, session: string, file: string, text: string): Page {
  return { kind: "doc", title, path: `${BRAIN}/${session}/${file}`, text };
}

/** A thread whose plan waits for its answer, and one that carried its plan out and wrote a walkthrough. */
export function agyPlanThreads(now: number, id: () => string): Sketch[] {
  const MIN = 60_000;
  const plan = (at: number, title: string, detail: string, state: "pending" | "allowed"): Item => ({
    kind: "approval",
    id: id(),
    at,
    tool: "Plan",
    title,
    detail,
    canAlways: false,
    plan: true,
    note: "Approved, Antigravity carries it out in Ask first.",
    state,
  });
  const t0 = now - 4 * MIN;
  const t1 = now - 40 * MIN;
  return [
    {
      id: "t-agy-plan",
      projectId: "p-duck",
      title: "Pause key",
      agent: "agy",
      model: "gemini-4-neon",
      sessionId: "a3c1f0de-5b2e-4f3a-9d7c-2e8b1c4f6a90",
      status: "waiting",
      lastActiveAt: t0 + 40_000,
      items: [
        { kind: "user", id: id(), at: t0, text: "Add a pause key to Duck Dash: P or Esc pauses and resumes." },
        { kind: "tool", id: id(), at: t0 + 3_000, name: "Read", summary: "Read src/game.ts", state: "ok" },
        { kind: "tool", id: id(), at: t0 + 5_000, name: "Read", summary: "Read src/input.ts", state: "ok" },
        { kind: "tool", id: id(), at: t0 + 7_000, name: "Grep", summary: "Searched for keydown", state: "ok" },
        { kind: "tool", id: id(), at: t0 + 30_000, name: "Write", summary: "Wrote the plan", state: "ok", page: doc("Plan", "a3c1f0de", "implementation_plan.md", PAUSE_PLAN) },
        { kind: "text", id: id(), at: t0 + 36_000, text: "I wrote a plan for the pause key. Have a look, and say if anything should change." },
        plan(t0 + 40_000, "Antigravity has a plan", PAUSE_PLAN, "pending"),
      ],
    },
    {
      id: "t-agy-squash",
      projectId: "p-duck",
      title: "Squash on landing",
      agent: "agy",
      model: "gemini-4-neon",
      sessionId: "7d20b9e4-1c6f-4e85-a3b2-90f4d1e7c512",
      status: "idle",
      lastActiveAt: t1 + 3 * MIN,
      items: [
        { kind: "user", id: id(), at: t1, text: "Squash the duck a little when it lands." },
        { kind: "tool", id: id(), at: t1 + 4_000, name: "Read", summary: "Read src/duck.ts", state: "ok" },
        { kind: "tool", id: id(), at: t1 + 20_000, name: "Write", summary: "Wrote the plan", state: "ok", page: doc("Plan", "7d20b9e4", "implementation_plan.md", SQUASH_PLAN) },
        plan(t1 + 24_000, "Antigravity has a plan", SQUASH_PLAN, "allowed"),
        { kind: "checklist", id: id(), at: t1 + MIN, steps: steps(["Squash the sprite on landing", "Ease it back", "Run the tests and write a walkthrough"], 3, false) },
        { kind: "tool", id: id(), at: t1 + MIN + 9_000, name: "Edit", summary: "Edited src/duck.ts", state: "ok" },
        { kind: "tool", id: id(), at: t1 + MIN + 30_000, name: "Bash", summary: "Ran npm test -- duck", state: "ok" },
        { kind: "tool", id: id(), at: t1 + 2 * MIN, name: "Write", summary: "Wrote the walkthrough", state: "ok", page: doc("Walkthrough", "7d20b9e4", "walkthrough.md", SQUASH_WALK) },
        { kind: "text", id: id(), at: t1 + 3 * MIN, text: "The duck squashes for 90 ms when it lands, and the tests pass." },
      ],
    },
  ];
}

/** Approved, Antigravity carries its plan out: its checklist ticks over the box, then a walkthrough and a reply. */
export function agyCarryOut(target: Thread, id: () => string, changed: (thread: Thread) => void) {
  target.status = "working";
  target.lastActiveAt = Date.now();
  const list: Item & { kind: "checklist" } = { kind: "checklist", id: id(), at: Date.now(), steps: steps(PAUSE_STEPS, 0, true) };
  target.items.push(list);
  changed(target);
  const working = () => target.status === "working";
  const work: [string, string][] = [
    ["Edit", "Edited src/game.ts"],
    ["Write", "Wrote src/pause.ts"],
    ["Edit", "Edited src/input.ts"],
    ["Bash", "Ran npm test -- pause"],
  ];
  work.forEach(([name, summary], n) => {
    const step: Item & { kind: "tool" } = { kind: "tool", id: id(), at: 0, name, summary, state: "running" };
    setTimeout(() => {
      if (!working()) return;
      step.at = Date.now();
      target.items.push(step);
      changed(target);
    }, 800 + n * 2600);
    setTimeout(() => {
      if (!target.items.includes(step)) return;
      step.state = working() ? "ok" : "error";
      list.steps = steps(PAUSE_STEPS, n + 1, n + 1 < PAUSE_STEPS.length);
      changed(target);
    }, 800 + n * 2600 + 2000);
  });
  setTimeout(() => {
    if (!working()) return;
    const at = Date.now();
    target.items.push(
      { kind: "tool", id: id(), at, name: "Write", summary: "Wrote the walkthrough", state: "ok", page: doc("Walkthrough", "a3c1f0de", "walkthrough.md", PAUSE_WALK) },
      { kind: "text", id: id(), at: at + 1, text: "Duck Dash pauses on P or Esc now, and the tests pass: 41, 3 of them new." },
    );
    list.steps = steps(PAUSE_STEPS, PAUSE_STEPS.length, false);
    target.status = "idle";
    target.lastActiveAt = at;
    changed(target);
  }, 800 + work.length * 2600 + 600);
}
