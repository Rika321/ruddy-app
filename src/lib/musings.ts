import type { LoadingIconName } from "./loadingIcons";
import type { Team } from "./types";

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

/** Three phrases to a tool. */
const by = (icon: LoadingIconName, ...texts: string[]): Musing[] => texts.map((text) => ({ text, icon }));

export const MUSINGS_BY_KIND: Record<MusingKind, readonly Musing[]> = {
  craft: [
    ...by("anvil", "Hammering upon the anvil", "Shaping the glowing iron", "Beating iron to form"),
    ...by("ember", "Tempering in the forge", "Kindling the workshop hearth", "Fanning the forge coals"),
    ...by("loom", "Weaving at the loom", "Throwing the wooden shuttle", "Spinning the golden warp"),
    ...by("pottery", "Turning the potter's wheel", "Shaping the earthen vessel", "Glazing the fired clay"),
  ],
  code: [
    ...by("gear", "Winding the brass clockwork", "Fitting cog to cog", "Truing the toothed wheel"),
    ...by("key", "Forging the master key", "Filing the iron wards", "Tuning the hidden tumblers"),
    ...by("blueprint", "Drafting the fair elevation", "Plotting the clean joinery", "Drawing the workshop plan"),
    ...by("keystone", "Laying true the keystone", "Dressing the corner stone", "Fitting tenon to mortise"),
  ],
  game: [
    ...by("die", "Casting the ivory die", "Carving the numbered pips", "Balancing the turn of chance"),
    ...by("pawn", "Carving the wooden pawn", "Setting the chequered board", "Laying the opening gambit"),
    ...by("crown", "Gilding the player's crown", "Carving a small kingdom", "Painting the wooden pieces"),
    ...by("chest", "Locking the gilded riddle", "Charting the hidden labyrinth", "Stocking the secret hoard"),
  ],
  movie: [
    ...by("clapper", "Snapping the painted slate", "Marking the opening scene", "Calling the players to mark"),
    ...by("reel", "Threading the silver reel", "Splicing the moving frames", "Winding the film spool"),
    ...by("lantern", "Kindling the magic lantern", "Focusing the painted glass", "Casting the moving shadows"),
    ...by("mask", "Painting the gilded mask", "Dressing the wooden stage", "Cueing the curtain's rise"),
  ],
  writing: [
    ...by("quill", "Mending the goose-quill nib", "Inking the fair copy", "Turning a finer phrase"),
    ...by("inkwell", "Dipping in fresh ink", "Grinding the lampblack ink", "Blotting the wet page"),
    ...by("book", "Binding the stitched folio", "Gilding the chapter leaf", "Drafting the opening leaf"),
    ...by("seal", "Setting the leaden type", "Pressing the crimson seal", "Pulling the fresh proof"),
  ],
  research: [
    ...by("spyglass", "Grinding the clear lens", "Peering through the glass", "Tracing the faint watermark"),
    ...by("compass", "Charting the unmapped coast", "Sighting by the astrolabe", "Taking the true bearing"),
    ...by("lamp", "Reading by the study lamp", "Trimming the study wick", "Sounding the deep archives"),
    ...by("ledger", "Sifting the dusty ledgers", "Unrolling the old chronicle", "Noting the fine marginalia"),
  ],
  review: [
    ...by("scales", "Proving on the brass scales", "Weighing grain against grain", "Testing the fine balance"),
    ...by("loupe", "Inspecting through the loupe", "Checking the silver hallmark", "Examining every fine seam"),
    ...by("plumb", "Dropping the brass plumb", "Squaring the true edge", "Measuring twice by hand"),
    ...by("bell", "Sounding for a true ring", "Testing the clear chime", "Proving the bronze cast"),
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
};

/** A kind you wrote, by the words in its name. The first that matches wins: "Code review" is review. */
const KIND_WORDS: [RegExp, MusingKind][] = [
  [/\b(movies?|films?|videos?|cinema)\b/, "movie"],
  [/\b(games?|play|plays|playing)\b/, "game"],
  [/\b(write|writes|writing|articles?|docs?|documents?|documentation|story|stories|books?)\b/, "writing"],
  [/\b(research|study|studies|data|search|searches)\b/, "research"],
  [/\b(review|reviews|audit|audits|check|checks|qa)\b/, "review"],
  [/\b(code|coding|dev|build|builds|fix|fixes|bugs?)\b/, "code"],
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
  if (count(tags, "makes video")) return "movie";
  if (count(tags, "makes sound") && count(tags, "makes pictures")) return "game";
  // Reviews code, and is asked for nothing as much.
  const reviews = count(tags, "reviews code");
  if (reviews && [...tags].every(([name, n]) => name === "reviews code" || n < reviews)) return "review";
  // Writers often search too, and researchers often write: whichever the team does more.
  const writing = count(tags, "writes articles", "writes docs");
  const research = count(tags, "searches the web", "reads long files", "analyses data");
  if (writing && writing >= research) return "writing";
  if (research) return "research";
  if (count(tags, "writes code", "fixes bugs", "writes tests")) return "code";
  return null;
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

/** The phrase kept for a turn, by when it began and its kind. Insertion order: the newest is last. */
const picked = new Map<string, Musing>();

/**
 * A phrase drawn at random for a turn, then kept for it by when it began, so it holds still while
 * the turn runs and when the thread is opened again. Should the kind change, it is drawn again from
 * the new kind. Never the same phrase twice in a row, nor the same picture where the kind has another.
 */
export function musingFor(since: number, kind: MusingKind = "craft"): Musing {
  const key = `${since}:${kind}`;
  const kept = picked.get(key);
  if (kept) return kept;
  const pool = MUSINGS_BY_KIND[kind] ?? MUSINGS_BY_KIND.craft;
  const last = [...picked.values()].pop();
  let choices = pool.filter((m) => m.text !== last?.text && m.icon !== last?.icon);
  if (choices.length === 0) choices = pool.filter((m) => m.text !== last?.text);
  if (choices.length === 0) choices = [...pool];
  const musing = choices[Math.floor(Math.random() * choices.length)];
  picked.set(key, musing);
  // Only the turns running now need theirs: keep the map small.
  while (picked.size > 64) picked.delete(picked.keys().next().value!);
  return musing;
}
