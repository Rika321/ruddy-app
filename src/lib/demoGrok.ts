// Grok Build in the browser preview: its row in Settings, its models, and two threads: one whose
// plan waits, and one that is done. `?grok=out` shows it signed out, `?grok=missing` not
// installed, `?grok=key` on an API key.

import type { AgentOptions, AgentStatus, Item, ModelOption, Thread, Todo } from "./types";

const at = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("grok");

export const demoGrokAgent: AgentStatus = {
  id: "grok",
  name: "Grok Build",
  installed: true,
  supported: true,
  version: "2.0.31",
  path: "~/.local/bin/grok",
  source: "folder",
  signedIn: true,
  email: "you@example.com",
  plan: "SuperGrok",
  hint: null,
};
if (at === "out") Object.assign(demoGrokAgent, { signedIn: false, email: null, plan: null, hint: "sign in" });
if (at === "missing") Object.assign(demoGrokAgent, { installed: false, signedIn: null, email: null, plan: null, version: null, path: null, source: null, hint: "not installed" });
if (at === "key") Object.assign(demoGrokAgent, { email: null, plan: "API key", keySource: "XAI_API_KEY" });

function model(value: string, name: string): ModelOption {
  return { value, name, description: "", resolved: value, efforts: ["low", "medium", "high", "xhigh"], autoMode: true, fast: false };
}

export const grokOffered: AgentOptions = {
  models: [model("grok-4.7", "Grok 4.7"), model("grok-4.6", "Grok 4.6")],
  modes: [
    { value: "default", name: "Ask first", description: "asks before edits and commands", risky: false },
    { value: "acceptEdits", name: "Accept edits", description: "edits files without asking, asks before commands", risky: false },
    { value: "auto", name: "Auto", description: "runs what looks safe, asks before the rest", risky: false },
    { value: "plan", name: "Plan", description: "plans first, changes nothing", risky: false },
    { value: "bypassPermissions", name: "Full access", description: "edits files and runs commands without asking", risky: true },
  ],
  defaultMode: "default",
  defaultModel: "grok-4.7",
  defaultEffort: "high",
  defaultSource: "Grok Build’s own default",
  // Some it lists for its terminal alone: the "/" list leaves those out (`LEFT_OUT`).
  commands: [
    { name: "goal", typed: "/goal", description: "Work on its own until the goal is met.", hint: "<what must be true>" },
    { name: "compact", typed: "/compact", description: "Compress conversation history to reclaim context-window space.", hint: "" },
    { name: "context", typed: "/context", description: "Show the context window split.", hint: "" },
    { name: "session-info", typed: "/session-info", description: "Show session details.", hint: "" },
    { name: "always-approve", typed: "/always-approve", description: "Skip all permission prompts.", hint: "" },
    { name: "deep-research", typed: "/deep-research", description: "Research a question across many sources.", hint: "<query>" },
    { name: "imagine", typed: "/imagine", description: "Generate an image from a description.", hint: "<description>" },
    { name: "remember", typed: "/remember", description: "Save a note to memory.", hint: "<note>" },
  ],
};

// ---- Its plans and checklists ----

type Sketch = Partial<Thread> & Pick<Thread, "id" | "projectId" | "title">;

const WIND_PLAN = `# Wind that pushes the duck

## Context
Every jump feels the same. A gust now and then changes how far the duck flies.

## Approach
1. \`src/wind.ts\` (new): picks a gust every 6 to 10 seconds, and eases it in and out.
2. \`src/duck.ts\`: adds the gust to the duck's speed while it is in the air.
3. \`src/draw.ts\`: bends the reeds the way the wind blows.

## Verification
\`npm test -- wind\`, then \`npm run dev\`: reeds lean before the duck is pushed.
`;

const WIND_STEPS = ["Pick and ease the gusts", "Push the duck in the air", "Bend the reeds", "Run the tests"];

function steps(titles: string[], done: number, on: boolean): Todo[] {
  return titles.map((title, index) => ({ title, status: index < done ? "done" : index === done && on ? "in_progress" : "pending" }));
}

/** A thread whose plan waits for its answer, and one that is done, with its steps and how full it is. */
export function grokThreads(now: number, id: () => string): Sketch[] {
  const MIN = 60_000;
  const t0 = now - 7 * MIN;
  const t1 = now - 55 * MIN;
  return [
    {
      id: "t-grok-plan",
      projectId: "p-duck",
      title: "Gusts of wind",
      agent: "grok",
      model: "grok-4.7",
      sessionId: "019b7a52-6c1e-7d40-8f3a-5b9e2c7d1a64",
      status: "waiting",
      lastActiveAt: t0 + 50_000,
      items: [
        { kind: "user", id: id(), at: t0, text: "Add wind: a gust now and then that pushes the duck while it is in the air." },
        { kind: "tool", id: id(), at: t0 + 4_000, name: "Read", summary: "Read src/duck.ts", state: "ok" },
        { kind: "tool", id: id(), at: t0 + 6_000, name: "Grep", summary: "Searched for velocity", state: "ok" },
        { kind: "text", id: id(), at: t0 + 44_000, text: "The plan is ready: one new file, and two small changes." },
        {
          kind: "approval",
          id: id(),
          at: t0 + 50_000,
          tool: "Plan",
          title: "Grok Build has a plan",
          detail: WIND_PLAN,
          canAlways: false,
          plan: true,
          note: "Approved, Grok Build carries it out in Ask first.",
          state: "pending",
        },
      ],
    },
    {
      id: "t-grok-reeds",
      projectId: "p-duck",
      title: "Reeds flicker at the edge",
      agent: "grok",
      model: "grok-4.7",
      sessionId: "019b7a21-0e94-7b18-a2c6-3d8f4e6b9c05",
      status: "idle",
      lastActiveAt: t1 + 2 * MIN,
      tokens: { input: 0, output: 0, context: 138_000, window: 500_000, compactsAt: 425_000 },
      items: [
        { kind: "user", id: id(), at: t1, text: "The reeds flicker when they leave the screen." },
        { kind: "checklist", id: id(), at: t1 + 5_000, steps: steps(["Find why they flicker", "Draw them until they are fully out", "Run the tests"], 3, false) },
        { kind: "tool", id: id(), at: t1 + 9_000, name: "Read", summary: "Read src/draw.ts", state: "ok" },
        { kind: "tool", id: id(), at: t1 + 40_000, name: "Edit", summary: "Edited src/draw.ts", state: "ok" },
        { kind: "tool", id: id(), at: t1 + 70_000, name: "Bash", summary: "Ran npm test", state: "ok" },
        { kind: "text", id: id(), at: t1 + 2 * MIN, text: "They were dropped as soon as their middle left the screen. Now they are drawn until they are fully out, and the tests pass." },
      ],
    },
  ];
}

/** Approved, Grok Build carries its plan out: its checklist ticks over the box, then a reply. */
export function grokCarryOut(target: Thread, id: () => string, changed: (thread: Thread) => void) {
  target.status = "working";
  target.lastActiveAt = Date.now();
  const list: Item & { kind: "checklist" } = { kind: "checklist", id: id(), at: Date.now(), steps: steps(WIND_STEPS, 0, true) };
  target.items.push(list);
  changed(target);
  const working = () => target.status === "working";
  const work: [string, string][] = [
    ["Write", "Wrote src/wind.ts"],
    ["Edit", "Edited src/duck.ts"],
    ["Edit", "Edited src/draw.ts"],
    ["Bash", "Ran npm test -- wind"],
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
      if (working()) list.steps = steps(WIND_STEPS, n + 1, n + 1 < WIND_STEPS.length);
      changed(target);
    }, 800 + n * 2600 + 2000);
  });
  setTimeout(() => {
    if (!working()) return;
    target.items.push({ kind: "text", id: id(), at: Date.now(), text: "Gusts push the duck in the air now, and the reeds lean before one comes. The tests pass." });
    target.status = "idle";
    target.lastActiveAt = Date.now();
    changed(target);
  }, 800 + work.length * 2600 + 600);
}
