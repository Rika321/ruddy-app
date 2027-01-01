// Sample data for a thread Ruddy leads, for the browser preview: the duck-dash project, a thread
// that asked three agents for parts of the work, and what Stop and an approval's answer do to
// them. demo.ts joins these to its own projects, threads and api.

import { sample } from "./demoPictures";
import { CLOSED_NOTICE, haltOf, isAsking, openAsks } from "./turns";
import type { AskingItem } from "./turns";
import type { Answer, Item, Project, Team, TeamShown, Thread, ThreadSummary, Wants } from "./types";

const MIN = 60_000;

type Tool = Extract<Item, { kind: "tool" }>;
type Approval = Extract<Item, { kind: "approval" }>;

/** A thread as demo.ts's own `thread()` takes it. */
type Sketch = Partial<Thread> & Pick<Thread, "id" | "projectId" | "title">;

export function duckProject(now: number): Project {
  return { id: "p-duck", name: "duck-dash", path: "/Users/you/code/duck-dash", addedAt: now };
}

const LOOP_BRIEF =
  "Build the game loop in src/loop.ts: a fixed 60 Hz step, keyboard and touch input, and collisions with reeds. Sprite names are in PLAN.md.";
const ART_BRIEF =
  "Draw six sprites for a pixel-art endless runner, 64×64 PNG with a clear background: duck-run-1, duck-run-2, duck-jump, reed, coin, cloud. Save them in assets/.";
const TESTS_BRIEF = "Write tests for the scoring rules in src/score.ts and run them.";

const SPRITES = ["duck-run-1.png", "duck-run-2.png", "duck-jump.png", "reed.png", "coin.png", "cloud.png"].map((file) => sample(file, 2, 64, 64));

/** As the app names a thread: after the first words it was sent. */
const titled = (brief: string) => brief.slice(0, 48);

/**
 * The sample threads: "Duck Dash: first playable", led by Ruddy, with `loop` on Claude Code at
 * work on a step, `art` on Codex done with six pictures, and `tests` on DeepSeek Harness
 * waiting on an approval; and an older thread whose asked agent's thread has been deleted since.
 */
export function duckThreads(now: number, id: () => string): Sketch[] {
  /** When Ruddy asked the three. */
  const asked = now - 6 * MIN - 30_000;
  const artDone = asked + 4 * MIN + 5_000;
  const began = asked - 2 * MIN;
  const older = now - 2 * 60 * MIN;
  return [
    {
      id: "t-duck",
      projectId: "p-duck",
      title: "Duck Dash: first playable",
      model: "claude-opus-5-5",
      team: {},
      createdAt: began,
      lastActiveAt: artDone + 12_000,
      items: [
        { kind: "user", id: id(), at: began, text: "Make a small endless runner: a duck dodging reeds. Pixel art, plays in the browser." },
        { kind: "tool", id: id(), at: began + 9_000, name: "Bash", summary: "Ran npm create vite@latest . -- --template vanilla-ts", state: "ok" },
        { kind: "tool", id: id(), at: began + 48_000, name: "Write", summary: "Wrote PLAN.md", state: "ok" },
        {
          kind: "text",
          id: id(),
          at: asked - 4_000,
          text: "The plan is in `PLAN.md`. I’ll keep the setup and the scoring myself and hand off three parts.",
        },
        { kind: "asked", id: id(), at: asked, thread: "t-duck-loop", name: "loop", agent: "claude" },
        { kind: "asked", id: id(), at: asked + 2_000, thread: "t-duck-art", name: "art", agent: "codex" },
        { kind: "asked", id: id(), at: asked + 4_000, thread: "t-duck-tests", name: "tests", agent: "dsh" },
        {
          kind: "user",
          id: id(),
          at: artDone + 3_000,
          by: "team",
          about: ["t-duck-art"],
          text: "art (Codex) finished.\n\nSix sprites are in assets/, each 64×64 with a clear background.",
        },
        { kind: "text", id: id(), at: artDone + 12_000, text: "The sprites are in. I’ll wire them into the loop when it lands." },
      ],
    },
    {
      id: "t-duck-loop",
      projectId: "p-duck",
      title: titled(LOOP_BRIEF),
      model: "claude-sonnet-5-5",
      status: "working",
      asked: { by: "t-duck", name: "loop", brief: LOOP_BRIEF, options: { agent: "claude", model: "sonnet", effort: "high", mode: null, speed: null } },
      createdAt: asked,
      lastActiveAt: now - 20_000,
      items: [
        { kind: "user", id: id(), at: asked, by: "ruddy", text: LOOP_BRIEF },
        { kind: "tool", id: id(), at: asked + 5_000, name: "Read", summary: "Read PLAN.md", state: "ok" },
        { kind: "tool", id: id(), at: asked + 2 * MIN, name: "Write", summary: "Wrote src/loop.ts", state: "ok" },
        { kind: "tool", id: id(), at: asked + 3 * MIN, name: "Bash", summary: "Ran npm run build", state: "ok" },
        { kind: "tool", id: id(), at: now - 20_000, name: "Edit", summary: "Edited src/input.ts", state: "running" },
      ],
    },
    {
      id: "t-duck-art",
      projectId: "p-duck",
      title: titled(ART_BRIEF),
      agent: "codex",
      model: "gpt-6.2-sol",
      asked: { by: "t-duck", name: "art", brief: ART_BRIEF, options: { agent: "codex", model: "gpt-6.2-sol", effort: "max", mode: null, speed: null } },
      createdAt: asked + 2_000,
      lastActiveAt: artDone + 2_000,
      items: [
        { kind: "user", id: id(), at: asked + 2_000, by: "ruddy", text: ART_BRIEF },
        { kind: "tool", id: id(), at: asked + 8_000, name: "Read", summary: "Read PLAN.md", state: "ok" },
        { kind: "tool", id: id(), at: asked + 3 * MIN, name: "image_generation", summary: "Made 6 pictures", state: "ok", pictures: SPRITES },
        { kind: "tool", id: id(), at: asked + 4 * MIN - 10_000, name: "Bash", summary: "Ran sips -Z 64 assets/*.png", state: "ok" },
        { kind: "text", id: id(), at: artDone + 2_000, text: "Six sprites are in assets/, each 64×64 with a clear background." },
      ],
    },
    {
      id: "t-duck-tests",
      projectId: "p-duck",
      title: titled(TESTS_BRIEF),
      agent: "dsh",
      model: "deepseek-account/deepseek-flash",
      status: "waiting",
      asked: { by: "t-duck", name: "tests", brief: TESTS_BRIEF },
      createdAt: asked + 4_000,
      lastActiveAt: now - MIN - 40_000,
      items: [
        { kind: "user", id: id(), at: asked + 4_000, by: "ruddy", text: TESTS_BRIEF },
        { kind: "tool", id: id(), at: asked + 12_000, name: "Read", summary: "Read src/score.ts", state: "ok" },
        { kind: "tool", id: id(), at: now - 2 * MIN, name: "Write", summary: "Wrote src/score.test.ts", state: "ok" },
        {
          kind: "approval",
          id: id(),
          at: now - MIN - 40_000,
          tool: "Bash",
          title: "DeepSeek Harness wants to run a command",
          detail: "npm test",
          canAlways: true,
          plan: false,
          state: "pending",
        },
      ],
    },
    // Ruddy answers what its agents ask here: one request is with it, one it left to you, and
    // two it has answered.
    ...awayThreads(now, id),
    // The team was changed for one turn here, and the thread of the agent that was asked has been deleted since.
    {
      // A fork of the thread Ruddy leads, with a worker of its own: it hangs under the fork.
      id: "t-duck-night",
      projectId: "p-duck",
      title: "Night level instead",
      model: "claude-opus-5-5",
      team: {},
      parentId: "t-duck",
      createdAt: artDone + 30_000,
      lastActiveAt: now - 90_000,
      items: [
        { kind: "user", id: id(), at: artDone + 30_000, text: "Try a night level instead: dark reeds, fireflies." },
        { kind: "asked", id: id(), at: artDone + 40_000, thread: "t-duck-night-art", name: "night-art", agent: "codex" },
      ],
    },
    {
      id: "t-duck-night-art",
      projectId: "p-duck",
      title: "Night sprites: dark reeds and fireflies, 64×64",
      agent: "codex",
      model: "gpt-6.2-sol",
      asked: { by: "t-duck-night", name: "night-art", brief: "Night sprites: dark reeds and fireflies, 64×64, in assets/night/." },
      createdAt: artDone + 40_000,
      lastActiveAt: now - 90_000,
      items: [
        { kind: "user", id: id(), at: artDone + 40_000, by: "ruddy", text: "Night sprites: dark reeds and fireflies, 64×64, in assets/night/." },
        { kind: "text", id: id(), at: now - 90_000, text: "Four night sprites are in assets/night/." },
      ],
    },
    {
      id: "t-duck-title",
      projectId: "p-duck",
      title: "Title screen ideas",
      model: "claude-opus-5-5",
      team: {},
      createdAt: older - 5 * MIN,
      lastActiveAt: older,
      items: [
        {
          kind: "user",
          id: id(),
          at: older - 5 * MIN,
          text: "Three takes on the title screen, flat colours.",
          teamNote: ["dsh:+ makes pictures", "dsh:V4.1 Pro · High", "codex:− makes pictures"],
        },
        { kind: "text", id: id(), at: older - 5 * MIN + 6_000, text: "Asking DeepSeek Harness for three, at the game’s size." },
        { kind: "asked", id: id(), at: older - 5 * MIN + 8_000, thread: "t-duck-titles", name: "titles", agent: "dsh" },
        {
          kind: "user",
          id: id(),
          at: older - MIN,
          by: "team",
          about: ["t-duck-titles"],
          text: "titles (DeepSeek Harness) finished.\n\nThree title screens are in ideas/: title-a.png, title-b.png and title-c.png, each 320×180.",
        },
        { kind: "text", id: id(), at: older, text: "Three takes are in `ideas/`. `title-b.png` reads best small." },
      ],
    },
  ];
}

const CHECKS_BRIEF = "Write tests for collisions and scoring, in src/collide.test.ts and src/score.test.ts, and run them.";
const FRAME_BRIEF = "Draw duck-hit.png, the duck as a reed hits it: 64×64 with a clear background, like the others in assets/.";
const SCORES_BRIEF = "Keep the best score between runs, in src/score.ts. Run the tests there when you are done.";
const SOUND_BRIEF = "Make a short quack for a jump and a thud for a hit, as WAV files in assets/sound/.";
const DENIED_WHY = "Not needed for one sprite. Save the PNG as it is.";

/** "Duck Dash: tests and a hit frame": the thread in which Ruddy answers for its agents. */
function awayThreads(now: number, id: () => string): Sketch[] {
  const began = now - 9 * MIN;
  const asked = began + 20_000;
  const request = (title: string, detail: string, state: Approval["state"], at: number): Approval => ({
    kind: "approval",
    id: id(),
    at,
    tool: "Bash",
    title,
    detail,
    canAlways: true,
    plan: false,
    state,
  });
  const checks = request("DeepSeek Harness wants to run a command", "npm install -D vitest", "pending", now - 25_000);
  const frame = request("Codex wants to run a command", "brew install pngquant", "denied", now - 3 * MIN);
  const scores = request("Claude Code wants to run a command", "npm test", "allowed", now - 2 * MIN);
  const sound = request("Pi wants to run a command", "brew install sox", "pending", now - 4 * MIN);
  return [
    {
      id: "t-away",
      projectId: "p-duck",
      title: "Duck Dash: tests and a hit frame",
      model: "claude-opus-5-5",
      status: "working",
      team: {
        own: {
          answers: true,
          members: {
            claude: { on: true, tags: ["writes code", "reviews code"] },
            codex: { on: true, tags: ["writes code", "makes pictures"] },
            dsh: { on: true, tags: ["writes code", "writes tests"] },
            pi: { on: true, tags: ["makes sound"] },
          },
        },
      },
      createdAt: began,
      lastActiveAt: now - 20_000,
      items: [
        {
          kind: "user",
          id: id(),
          at: began,
          text: "Add tests for collisions and scoring, a hit frame for the duck, and two sounds. I’m out for an hour.",
          teamNote: ["ruddy:@thread", "ruddy:answers"],
        },
        { kind: "text", id: id(), at: asked - 4_000, text: "Four parts, one for each agent." },
        { kind: "asked", id: id(), at: asked, thread: "t-away-checks", name: "checks", agent: "dsh" },
        { kind: "asked", id: id(), at: asked + 2_000, thread: "t-away-frame", name: "frame", agent: "codex" },
        { kind: "asked", id: id(), at: asked + 4_000, thread: "t-away-scores", name: "scores", agent: "claude" },
        { kind: "asked", id: id(), at: asked + 6_000, thread: "t-away-sound", name: "sound", agent: "pi" },
        { kind: "tool", id: id(), at: asked + 8_000, name: "Bash", summary: "Ran ruddy wait --timeout 60", state: "ok" },
        { kind: "tool", id: id(), at: now - 3 * MIN, name: "Bash", summary: "Denied frame: brew install pngquant", state: "ok" },
        { kind: "tool", id: id(), at: now - 2 * MIN, name: "Bash", summary: "Allowed scores: npm test", state: "ok" },
        { kind: "text", id: id(), at: now - 2 * MIN + 5_000, text: "The frame needs no new tool, and the tests may run. I left the sound tool to you." },
        {
          kind: "user",
          id: id(),
          at: now - 22_000,
          by: "team",
          about: ["t-away-checks"],
          text: "[Request from checks, on DeepSeek Harness: DeepSeek Harness wants to run a command]\nnpm install -D vitest\nAnswer with the command: `allow checks`, or `deny checks '<why>'`. Left alone, it waits for the user.",
        },
        { kind: "tool", id: id(), at: now - 20_000, name: "Bash", summary: "Ran ruddy read checks", state: "running" },
      ],
    },
    {
      id: "t-away-checks",
      projectId: "p-duck",
      title: titled(CHECKS_BRIEF),
      agent: "dsh",
      model: "deepseek-account/deepseek-flash",
      status: "waiting",
      asked: { by: "t-away", name: "checks", brief: CHECKS_BRIEF, told: checks.id },
      createdAt: asked,
      lastActiveAt: now - 25_000,
      items: [
        { kind: "user", id: id(), at: asked, by: "ruddy", text: CHECKS_BRIEF },
        { kind: "tool", id: id(), at: asked + 9_000, name: "Read", summary: "Read src/collide.ts", state: "ok" },
        { kind: "tool", id: id(), at: now - MIN, name: "Write", summary: "Wrote src/collide.test.ts", state: "ok" },
        checks,
      ],
    },
    {
      id: "t-away-frame",
      projectId: "p-duck",
      title: titled(FRAME_BRIEF),
      agent: "codex",
      model: "gpt-6.2-sol",
      status: "working",
      asked: {
        by: "t-away",
        name: "frame",
        brief: FRAME_BRIEF,
        ruddy: [frame.id],
        // As in the app: kept once the message that says why has been sent.
        last: { id: frame.id, what: frame.detail, allowed: false, by: "ruddy", why: DENIED_WHY, at: now - 3 * MIN + 2_000 },
      },
      createdAt: asked + 2_000,
      lastActiveAt: now - 30_000,
      items: [
        { kind: "user", id: id(), at: asked + 2_000, by: "ruddy", text: FRAME_BRIEF },
        { kind: "tool", id: id(), at: asked + 10_000, name: "Read", summary: "Read assets/duck-run-1.png", state: "ok" },
        frame,
        { kind: "user", id: id(), at: now - 3 * MIN + 1_000, by: "ruddy", text: `That was denied: ${DENIED_WHY}` },
        { kind: "tool", id: id(), at: now - 30_000, name: "image_generation", summary: "Made 1 picture", state: "running" },
      ],
    },
    {
      id: "t-away-scores",
      projectId: "p-duck",
      title: titled(SCORES_BRIEF),
      model: "claude-sonnet-5-5",
      status: "working",
      asked: {
        by: "t-away",
        name: "scores",
        brief: SCORES_BRIEF,
        ruddy: [scores.id],
        last: { id: scores.id, what: scores.detail, allowed: true, by: "ruddy", at: now - 2 * MIN },
      },
      createdAt: asked + 4_000,
      lastActiveAt: now - 15_000,
      items: [
        { kind: "user", id: id(), at: asked + 4_000, by: "ruddy", text: SCORES_BRIEF },
        { kind: "tool", id: id(), at: asked + 11_000, name: "Edit", summary: "Edited src/score.ts", state: "ok" },
        scores,
        { kind: "tool", id: id(), at: now - 15_000, name: "Bash", summary: "Ran npm test", state: "running" },
      ],
    },
    {
      id: "t-away-sound",
      projectId: "p-duck",
      title: titled(SOUND_BRIEF),
      agent: "pi",
      model: "deepseek/deepseek-v4.1-flash",
      status: "waiting",
      asked: { by: "t-away", name: "sound", brief: SOUND_BRIEF, told: sound.id, left: sound.id },
      createdAt: asked + 6_000,
      lastActiveAt: now - 4 * MIN,
      items: [{ kind: "user", id: id(), at: asked + 6_000, by: "ruddy", text: SOUND_BRIEF }, sound],
    },
  ];
}

/** Where a request or open questions stand when the thread that asked may answer them, as the app works it out (team.rs). */
function standing(t: Thread, ids: string[], all: Thread[], asyncAsk: boolean): "ruddy" | "left" | undefined {
  const lead = all.find((thread) => thread.id === t.asked?.by);
  if (!lead?.team?.own || lead.team.own.answers === false) return undefined;
  const wasLeft = asyncAsk ? ids.every((id) => Boolean(t.asked?.leftAsks?.includes(id))) : t.asked?.left === ids[0];
  if (wasLeft) return "left";
  const told = asyncAsk ? ids.every((id) => Boolean(t.asked?.toldAsks?.includes(id))) : t.asked?.told === ids[0];
  // Done, and Ruddy was not told with its report: it will not hear of it. The preview keeps no reports that are owed.
  if (asyncAsk && !told && t.status !== "working" && t.status !== "waiting") return undefined;
  if (lead.status === "working" || lead.status === "waiting" || (!told && lead.status === "idle")) return "ruddy";
  return told ? "left" : undefined;
}

/**
 * What a summary says of a thread for the team, worked out as the app does: who leads it or
 * asked for it, the model it ran on, and where its turn stands (the step it is on, the approval
 * it waits on, since when, how long its last turn took, the pictures of that turn).
 */
export function teamFields(t: Thread, all: Thread[] = []): Partial<ThreadSummary> {
  const asks = t.items.flatMap((item, index) => (item.kind === "user" && !item.followUp ? [index] : []));
  const from = asks.length > 0 ? asks[asks.length - 1] : 0;
  const turn = t.items.slice(from);
  const began = turn[0]?.at ?? t.createdAt;
  const ended = turn[turn.length - 1]?.at ?? began;
  const busy = t.status === "working" || t.status === "waiting";
  const steps = turn.filter((item): item is Tool => item.kind === "tool");
  const pending = turn.find((item): item is Approval => item.kind === "approval" && item.state === "pending" && !item.plan);
  // What it waits on comes first, then every open question it asked in passing, as one.
  const lastNonUser = [...t.items].reverse().find((item) => item.kind !== "user");
  const cutOff = t.status === "idle" && lastNonUser?.kind === "notice" && lastNonUser.text === CLOSED_NOTICE;
  const open = t.archived || t.status === "failed" || haltOf(t) || cutOff ? new Set<string>() : openAsks(t.items);
  const passing = t.status === "waiting" ? [] : t.items.filter((item): item is AskingItem => isAsking(item) && open.has(item.id));
  const combined = passing.length > 0 ? { questions: passing.flatMap((item) => item.ask.questions) } : null;
  const asked: Wants | null =
    t.status === "waiting" && pending
      ? { id: pending.id, title: pending.title, detail: pending.detail, canAlways: pending.canAlways, ask: pending.ask }
      : combined
        ? { id: passing[passing.length - 1].id, title: "Codex asks", detail: combined.questions.map((one) => one.question).join("\n"), canAlways: false, ask: combined, asyncAsk: true }
        : null;
  const where = asked ? standing(t, asked.asyncAsk ? passing.map((item) => item.id) : [asked.id], all, Boolean(asked.asyncAsk)) : undefined;
  // What it asked in passing needs nobody once it is done, unless it is with Ruddy (team.rs `still_asks`).
  const wants = asked?.asyncAsk && !busy && !t.asked?.restarting && where !== "ruddy" ? null : asked;
  return {
    ruddy: Boolean(t.team),
    asked: t.asked
      ? { by: t.asked.by, name: t.asked.name, brief: t.asked.brief, last: t.asked.last ?? null, options: t.asked.options ?? null, restarting: t.asked.restarting || undefined }
      : null,
    model: t.model,
    now: t.status === "working" ? (steps[steps.length - 1]?.summary ?? null) : null,
    wants: wants && where ? { ...wants, with: where } : wants,
    since: busy ? began : null,
    took: !busy && turn.length > 1 ? Math.max(0, ended - began) : null,
    shots: steps.flatMap((step) => step.pictures ?? []).slice(-6),
  };
}

interface Deps {
  id(): string;
  threads: Thread[];
  /** Tells the window a thread changed. */
  changed(thread: Thread): void;
}

/** What the sample api does besides its usual to a thread Ruddy asked for. */
export function teamSample({ id, threads, changed }: Deps) {
  /** As in the app: when an asked agent's turn ends, a report goes into the thread that asked. */
  function report(target: Thread, ending: string, said: string) {
    const lead = threads.find((thread) => thread.id === target.asked?.by);
    if (!lead || !target.asked) return;
    const at = Date.now();
    const text = `${target.asked.name} ${ending}.${said ? `\n\n${said}` : ""}`;
    lead.items.push({ kind: "user", id: id(), at, by: "team", about: [target.id], text, after: `${lead.id}-${at}` });
    lead.lastActiveAt = at;
    changed(lead);
  }

  /** As team.rs `carry_out`: a worker moved to other options, in the middle of its turn or by starting its step again. */
  function move(target: Thread, model: string | null) {
    if (!target.asked) return;
    const options = { ...(target.asked.options ?? { agent: target.agent, model: null, effort: null, mode: null, speed: null }), model };
    if (target.agent === "claude") {
      target.asked.options = options;
      target.model = model;
      changed(target);
      return;
    }
    // Stopped, it says nothing of it to Ruddy, and goes on in the same session a moment later.
    target.asked = { ...target.asked, options, restarting: true };
    target.status = "idle";
    changed(target);
    setTimeout(() => {
      if (!target.asked?.restarting) return;
      target.asked.restarting = false;
      target.model = model ?? target.model;
      target.status = "working";
      target.items.push({ kind: "user", id: id(), at: Date.now(), by: "ruddy", text: "The user moved you to other options, and the step you were on was stopped for it. Go on where you left off." });
      target.items.push({ kind: "tool", id: id(), at: Date.now(), name: "Read", summary: "Read PLAN.md", state: "running" });
      target.lastActiveAt = Date.now();
      changed(target);
    }, 1800);
  }

  return {
    /**
     * As team.rs `team_apply` and a message with a team sent to Ruddy at work: the team is in force
     * at once, Ruddy is told after the step it is on (`tell`), and each worker at work is moved or
     * stopped as the user chose. Idle by then, the team is the thread's own for its next turn.
     */
    applied(lead: Thread, team: Team, scope: string, note: string[], shown: TeamShown[], workers: { thread: string; to: string }[], tell = true) {
      if (!lead.team) return;
      const own = scope === "usual" ? null : scope === "thread" || !(lead.status === "working" || lead.status === "waiting") ? team : (lead.team.own ?? null);
      lead.team = { ...lead.team, own, now: team };
      if (!(lead.status === "working" || lead.status === "waiting")) return changed(lead);
      for (const { thread, to } of workers) {
        const target = threads.find((t) => t.id === thread);
        if (!target || !(target.status === "working" || target.status === "waiting")) continue;
        if (to === "move") move(target, team.members[target.agent]?.model ?? null);
        if (to === "stop") {
          target.status = "idle";
          target.items.push({ kind: "notice", id: id(), at: Date.now(), text: "Stopped." });
          changed(target);
          report(target, "was stopped", "");
        }
      }
      if (tell) {
        const item: Item = { kind: "user", id: id(), at: Date.now(), by: "change", followUp: "queued", text: "[From Ruddy: the user changed your swarm while you work. It is in force now.]", teamNote: note, teamShown: shown };
        lead.items.push(item);
        // Read after the step it is on.
        setTimeout(() => {
          if (item.kind === "user" && item.followUp === "queued") item.followUp = undefined;
          changed(lead);
        }, 2600);
      }
      lead.lastActiveAt = Date.now();
      changed(lead);
    },
    /**
     * An approval was answered in a thread Ruddy asked for: its agent carries on, ends its turn
     * and reports. False for any other thread, which the sample api handles as it always has.
     */
    answered(target: Thread, answer: Answer, request?: { id: string; detail: string }): boolean {
      if (!target.asked) return false;
      if (request) target.asked.last = { id: request.id, what: request.detail.split("\n")[0], allowed: answer !== "deny", by: "you", at: Date.now() };
      const working = () => target.status === "working";
      target.status = "working";
      target.lastActiveAt = Date.now();
      const end = (said: string) => {
        target.items.push({ kind: "text", id: id(), at: Date.now(), text: said });
        target.status = "idle";
        target.lastActiveAt = Date.now();
        changed(target);
        report(target, "finished", said);
      };
      if (answer === "deny") {
        changed(target);
        setTimeout(() => working() && end("The tests are written in src/score.test.ts. I did not run them."), 900);
        return true;
      }
      const step: Tool = { kind: "tool", id: id(), at: Date.now(), name: "Bash", summary: "Ran npm test", state: "running" };
      target.items.push(step);
      changed(target);
      setTimeout(() => {
        // Stopped meanwhile, the step is left unfinished and nothing more is said.
        step.state = working() ? "ok" : "error";
        if (working()) end("The scoring tests pass: 12 of 12.");
        else changed(target);
      }, 2600);
      return true;
    },
    /** A thread Ruddy asked for was stopped: that is how its turn ended, and the thread that asked is told. */
    stopped(target: Thread) {
      // A restart under way is called off: the user's stop is the last word.
      if (target.asked?.restarting) target.asked.restarting = false;
      if (target.asked) report(target, "was stopped", "");
    },
  };
}
