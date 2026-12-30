import type { LoadingIconName } from "./loadingIcons";
import type { Item, Team } from "./types";

/**
 * The phrase on the live line under a running turn: "Hammering upon the anvil for 15s" in place of
 * "Working for 15s". Old crafts after Shakespeare, Dickens and William Morris, each phrase paired
 * with its tool's picture, and drawn from the kind of work the thread is at.
 */
export type MusingKind = "craft" | "code" | "game" | "movie" | "writing" | "research" | "review";

export interface Musing {
  text: string;
  icon: LoadingIconName;
}

/** Six phrases to a tool. */
const by = (icon: LoadingIconName, ...texts: string[]): Musing[] => texts.map((text) => ({ text, icon }));

export const MUSINGS_BY_KIND: Record<MusingKind, readonly Musing[]> = {
  craft: [
    ...by("anvil", "Hammering upon the anvil", "Shaping the glowing iron", "Beating iron to form", "Drawing out the hot bar", "Ringing the smith's hammer", "Quenching the bright steel"),
    ...by("ember", "Tempering in the forge", "Kindling the workshop hearth", "Fanning the forge coals", "Banking the evening fire", "Working the leather bellows", "Stirring the red embers"),
    ...by("loom", "Weaving at the loom", "Throwing the wooden shuttle", "Spinning the golden warp", "Carding the raw fleece", "Dyeing the woollen skein", "Beating up the weft"),
    ...by("pottery", "Turning the potter's wheel", "Shaping the earthen vessel", "Glazing the fired clay", "Wedging the wet clay", "Firing the brick kiln", "Throwing a slender jug"),
  ],
  code: [
    ...by("gear", "Winding the brass clockwork", "Fitting cog to cog", "Truing the toothed wheel", "Oiling the escapement", "Setting the mainspring", "Cutting the brass pinion"),
    ...by("key", "Forging the master key", "Filing the iron wards", "Tuning the hidden tumblers", "Picking the stubborn lock", "Cutting the key's bit", "Fitting key to keyhole"),
    ...by("blueprint", "Drafting the fair elevation", "Plotting the clean joinery", "Drawing the workshop plan", "Ruling the drafting lines", "Scaling the measured drawing", "Inking the working plans"),
    ...by("keystone", "Laying true the keystone", "Dressing the corner stone", "Fitting tenon to mortise", "Raising the arch's centring", "Bedding the stone in mortar", "Setting the corbel true"),
  ],
  game: [
    ...by("die", "Casting the ivory die", "Carving the numbered pips", "Balancing the turn of chance", "Rolling the bone dice", "Shaking the dice cup", "Weighing the odds by lamplight"),
    ...by("pawn", "Carving the wooden pawn", "Setting the chequered board", "Laying the opening gambit", "Advancing the humble pawn", "Castling the wooden king", "Pondering the knight's leap"),
    ...by("crown", "Gilding the player's crown", "Carving a small kingdom", "Painting the wooden pieces", "Crowning the victor", "Seating the paper king", "Polishing the jewelled crown"),
    ...by("chest", "Locking the gilded riddle", "Charting the hidden labyrinth", "Stocking the secret hoard", "Burying the pirate's gold", "Drawing the treasure map", "Hiding the brass key"),
  ],
  movie: [
    ...by("clapper", "Snapping the painted slate", "Marking the opening scene", "Calling the players to mark", "Rehearsing the opening line", "Chalking the actors' marks", "Calling for quiet on set"),
    ...by("reel", "Threading the silver reel", "Splicing the moving frames", "Winding the film spool", "Cranking the hand camera", "Cutting the rushes", "Rewinding the long reel"),
    ...by("lantern", "Kindling the magic lantern", "Focusing the painted glass", "Casting the moving shadows", "Painting the lantern slides", "Trimming the limelight", "Dimming the house lamps"),
    ...by("mask", "Painting the gilded mask", "Dressing the wooden stage", "Cueing the curtain's rise", "Fitting the players' masks", "Painting the backdrop", "Rehearsing the final act"),
  ],
  writing: [
    ...by("quill", "Mending the goose-quill nib", "Inking the fair copy", "Turning a finer phrase", "Cutting a fresh quill", "Scratching out a line", "Penning the margin note"),
    ...by("inkwell", "Dipping in fresh ink", "Grinding the lampblack ink", "Blotting the wet page", "Filling the pewter inkwell", "Sanding the drying page", "Stirring the oak-gall ink"),
    ...by("book", "Binding the stitched folio", "Gilding the chapter leaf", "Drafting the opening leaf", "Sewing the folded quires", "Ruling the blank leaves", "Turning the fresh page"),
    ...by("seal", "Setting the leaden type", "Pressing the crimson seal", "Pulling the fresh proof", "Melting the sealing wax", "Locking up the forme", "Inking the press bed"),
  ],
  research: [
    ...by("spyglass", "Grinding the clear lens", "Peering through the glass", "Tracing the faint watermark", "Scanning the far horizon", "Polishing the brass spyglass", "Spying out the far shore"),
    ...by("compass", "Charting the unmapped coast", "Sighting by the astrolabe", "Taking the true bearing", "Plotting the ship's course", "Reckoning by the stars", "Pricking the chart with dividers"),
    ...by("lamp", "Reading by the study lamp", "Trimming the study wick", "Sounding the deep archives", "Burning the midnight oil", "Poring over the folios", "Following a footnote's trail"),
    ...by("ledger", "Sifting the dusty ledgers", "Unrolling the old chronicle", "Noting the fine marginalia", "Totting up the columns", "Copying out the records", "Indexing the parish rolls"),
  ],
  review: [
    ...by("scales", "Proving on the brass scales", "Weighing grain against grain", "Testing the fine balance", "Balancing the weights", "Assaying the silver coin", "Checking the true weight"),
    ...by("loupe", "Inspecting through the loupe", "Checking the silver hallmark", "Examining every fine seam", "Counting every stitch", "Searching for hairline cracks", "Grading the cut gem"),
    ...by("plumb", "Dropping the brass plumb", "Squaring the true edge", "Measuring twice by hand", "Sighting along the level", "Checking the wall for true", "Marking with the chalk line"),
    ...by("bell", "Sounding for a true ring", "Testing the clear chime", "Proving the bronze cast", "Striking the tuning fork", "Listening for a false note", "Ringing the bell for flaws"),
  ],
};

/** Every phrase, of every kind. */
export const MUSINGS: readonly Musing[] = Object.values(MUSINGS_BY_KIND).flat();

/**
 * Ruddy's ready-made kinds (team.ts `PRESETS`), by id and by name. Written out here, not imported,
 * so this file runs in Node's tests without the app around it.
 */
const PRESET_KINDS: Record<string, MusingKind> = {
  code: "code",
  game: "game",
  "game maker": "game",
  movie: "movie",
  "movie maker": "movie",
  writing: "writing",
  research: "research",
  review: "review",
  svg: "craft",
  "svg & icons": "craft",
  ui: "code",
  "ui & frontend": "code",
  animation: "movie",
  slides: "writing",
  "slides & deck": "writing",
  data: "research",
  "data & viz": "research",
  qa: "review",
  "bug hunt & qa": "review",
};

/** A kind you wrote, by the words in its name. The first that matches wins: "Code review" is review. */
const KIND_WORDS: [RegExp, MusingKind][] = [
  [/\b(movies?|films?|videos?|cinema|animations?)\b/, "movie"],
  [/\b(games?|play|plays|playing)\b/, "game"],
  [/\b(write|writes|writing|articles?|docs?|documents?|documentation|story|stories|books?|slides?|decks?)\b/, "writing"],
  [/\b(research|study|studies|data|viz|charts?|search|searches)\b/, "research"],
  [/\b(review|reviews|audit|audits|check|checks|qa)\b/, "review"],
  [/\b(code|coding|dev|build|builds|fix|fixes|bugs?|ui|frontends?)\b/, "code"],
  [/\b(svgs?|icons?)\b/, "craft"],
];

const count = (tags: Map<string, number>, ...names: string[]) => names.reduce((n, name) => n + (tags.get(name) ?? 0), 0);

/** What a team's workers that are asked are asked for, as a team of no kind reads. */
function kindOfTeam(team: Team): MusingKind | null {
  const tags = new Map<string, number>();
  for (const member of Object.values(team.members ?? {})) {
    if (!member?.on) continue;
    for (const tag of member.tags ?? []) {
      const name = tag.trim().toLowerCase();
      tags.set(name, (tags.get(name) ?? 0) + 1);
    }
  }
  if (tags.size === 0) return null;
  if (count(tags, "makes video", "reviews video")) return "movie";
  if (count(tags, "playtests") || (count(tags, "makes sound") && count(tags, "makes pictures"))) return "game";
  // After games, whose workers animate too.
  if (count(tags, "makes animations")) return "movie";
  // Writers often search too, and coders often review: whichever the team does most, the first of those that tie.
  const work: [MusingKind, number][] = [
    ["writing", count(tags, "writes articles", "writes docs", "edits writing", "writes copy", "writes specs", "makes slides")],
    ["research", count(tags, "searches the web", "reads long files", "analyses data", "explores codebases", "watches video", "makes charts")],
    ["code", count(tags, "writes code", "fixes bugs", "writes tests", "refactors", "designs systems", "optimizes code", "builds frontends", "automates tasks")],
    ["review", count(tags, "reviews code", "reviews visuals", "tests the app", "fact-checks", "spots sabotage", "spots poison", "trims bloat", "audits security", "reviews copy")],
    ["craft", count(tags, "makes svgs")],
  ];
  const [kind, most] = work.reduce((top, one) => (one[1] > top[1] ? one : top));
  return most ? kind : null;
}

/**
 * The kind of phrases for a thread: by its kind of work's name, a ready-made one or one you wrote,
 * else by what its team's workers are asked for, else the old crafts.
 */
export function musingKindFor(name: string | null | undefined, team?: Team | null): MusingKind {
  const said = name?.trim().toLowerCase().replace(/\s+/g, " ");
  if (said) {
    const preset = PRESET_KINDS[said];
    if (preset) return preset;
    for (const [words, kind] of KIND_WORDS) if (words.test(said)) return kind;
  }
  return (team && kindOfTeam(team)) || "craft";
}

/** How long one phrase stays on the live line before the next takes its place. */
export const MUSING_EVERY_MS = 18_000;

/** Which phrase is up: one more every `MUSING_EVERY_MS` since `since`. */
export function musingSlot(since: number, now: number): number {
  return Math.max(0, Math.floor((now - since) / MUSING_EVERY_MS));
}

/* ---- What the agent is at: the kind its steps read as ---- */

type ToolItem = Extract<Item, { kind: "tool" }>;

/** Steps that look things up: files, the web, a browser's pages, screenshots. */
const LOOKING = new Set(["Read", "Grep", "Glob", "LS", "WebFetch", "WebSearch", "ToolSearch"]);
/** Steps that change a file. */
const CHANGING = new Set(["Edit", "MultiEdit", "Write", "NotebookEdit"]);

/** A file of words, not code: a change to it is writing. */
const PROSE = /\.(md|mdx|markdown|txt|rst|docx?)\b/i;
/** A command that proves work rather than makes it: tests, linters, type checks, diffs. */
const PROVING =
  /\b(tests?|vitest|jest|pytest|mocha|tsc|typecheck|lint|eslint|clippy|check|diff|audit|verify)\b/i;
/** Ruddy's own command, as a manager runs it to spawn, wait on or ask its workers. */
const RUDDY = /(?:^|[\s/\\'"&;|(])ruddy(?:-cli)?(?:\.exe)?['"]?(?:\s|$)/i;

function isBrowsing(name: string): boolean {
  return /^mcp__.+__browser_/.test(name) || name.startsWith("mcp__claude-in-chrome__") || /screenshot/i.test(name);
}

/** The kind one step reads as, or null where it says nothing of its own. */
function kindOfTool(tool: ToolItem): MusingKind | null {
  const { name, summary } = tool;
  if (LOOKING.has(name) || isBrowsing(name)) return "research";
  if (CHANGING.has(name)) return PROSE.test(summary) ? "writing" : "code";
  if (name === "Artifact") return "writing";
  if (name === "Bash") {
    if (RUDDY.test(summary)) return null;
    return PROVING.test(summary) ? "review" : "code";
  }
  // Task, Agent and the rest: the thread's own kind.
  return null;
}

/**
 * The kind of phrases for what a running turn is at, read from its work: the newest step still
 * running, else the newest thing in it. Looking things up reads as research, changing code as
 * code, changing a document as writing, running tests or checks as review, any other command as
 * code. Thinking, writing its answer, handing work to a helper or Ruddy's team commands keep the
 * thread's own kind, `fallback`; so does anything else.
 */
export function musingKindForWork(work: readonly Item[], fallback: MusingKind): MusingKind {
  for (let i = work.length - 1; i >= 0; i--) {
    const item = work[i];
    if (item.kind === "tool" && item.state === "running") return kindOfTool(item) ?? fallback;
  }
  const last = work[work.length - 1];
  if (last?.kind === "tool") return kindOfTool(last) ?? fallback;
  return fallback;
}

/* ---- Drawing the phrases ---- */

/**
 * A thread's draws: what is left in its bag of each kind, and the phrases it showed last. A
 * phrase comes back only once the others of its kind have had their turn, across all of the
 * thread's turns, so one turn after another does not open on the same words.
 */
interface Drawer {
  bags: Partial<Record<MusingKind, Musing[]>>;
  recent: Musing[];
}

/** Kept out of a fresh bag: the phrases shown last, so a new round does not start on one of them. */
const RECENT = 6;

const drawers = new Map<string, Drawer>();

/** The phrase up for a run of one kind, by thread and when it began, and which phrase of it is up. */
const shown = new Map<string, { slot: number; musing: Musing }>();

/** Keeps a map to its newest entries: only the threads and turns seen lately need theirs. */
function trim<K, V>(map: Map<K, V>, max = 64) {
  while (map.size > max) map.delete(map.keys().next().value!);
}

/** Marks an entry the newest, so trimming keeps it. */
function touch<K, V>(map: Map<K, V>, key: K, value: V) {
  map.delete(key);
  map.set(key, value);
  trim(map);
}

/** The thread's next phrase: from its bag of the kind, never the phrase or picture it showed last. */
function draw(thread: string, kind: MusingKind): Musing {
  const pool = MUSINGS_BY_KIND[kind] ?? MUSINGS_BY_KIND.craft;
  const drawer = drawers.get(thread) ?? { bags: {}, recent: [] };
  touch(drawers, thread, drawer);
  const last = drawer.recent[drawer.recent.length - 1];
  const fits = (m: Musing) => m.text !== last?.text && m.icon !== last?.icon;
  let left = drawer.bags[kind] ?? [];
  let choices = left.filter(fits);
  if (choices.length === 0) {
    // The bag is spent, or all that is left shares the last picture: a fresh round of the kind.
    const recent = new Set(drawer.recent.map((m) => m.text));
    left = pool.filter((m) => !recent.has(m.text));
    choices = left.filter(fits);
    if (choices.length === 0) choices = pool.filter((m) => m.text !== last?.text);
    if (choices.length === 0) choices = [...pool];
  }
  const musing = choices[Math.floor(Math.random() * choices.length)];
  drawer.bags[kind] = left.filter((m) => m.text !== musing.text);
  drawer.recent = [...drawer.recent, musing].slice(-RECENT);
  return musing;
}

/**
 * A phrase drawn at random from the thread's kind, then kept for its slot (`musingSlot`): it holds
 * still for those seconds, also when the line is drawn again or the thread opened again, and the
 * next slot draws the next phrase with its picture. Never the same phrase or picture twice in a
 * row, and none again in the thread until the rest of its kind have shown, across its turns too.
 */
export function musingFor(since: number, kind: MusingKind = "craft", slot = 0, thread = ""): Musing {
  const key = `${thread}\n${since}\n${kind}`;
  const kept = shown.get(key);
  if (kept && kept.slot === slot) {
    touch(shown, key, kept);
    return kept.musing;
  }
  const musing = draw(thread, kind);
  touch(shown, key, { slot, musing });
  return musing;
}

/* ---- The live line: what the agent is at, held calmly ---- */

/** How long a kind stays up at least before the line follows the agent to another. */
export const MUSING_HOLD_MS = 4_000;

/** The kind a running turn's line shows, and since when, by thread and turn. */
const phases = new Map<string, { kind: MusingKind; at: number }>();

/**
 * The kind a running turn's line shows now, and since when. It follows `wanted`, what the agent is
 * at, but only once the kind up has held `MUSING_HOLD_MS`, so a burst of quick steps does not make
 * it flicker. Kept by thread and turn, so the line drawn again, or the thread opened again, goes
 * on where it was.
 */
export function musingPhase(thread: string, since: number, wanted: MusingKind, now: number): { kind: MusingKind; at: number } {
  const key = `${thread}\n${since}`;
  let phase = phases.get(key);
  if (!phase) phase = { kind: wanted, at: now };
  else if (phase.kind !== wanted && now - phase.at >= MUSING_HOLD_MS) phase = { kind: wanted, at: now };
  touch(phases, key, phase);
  return phase;
}

/**
 * The phrase on a running turn's live line: of the kind the agent is at (`musingPhase`), the next
 * every `MUSING_EVERY_MS` while it stays at it, and a fresh one when it moves to another kind.
 */
export function liveMusing(thread: string, since: number, wanted: MusingKind, now: number): Musing {
  const phase = musingPhase(thread, since, wanted, now);
  return musingFor(phase.at, phase.kind, musingSlot(phase.at, now), thread);
}
