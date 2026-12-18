/**
 * The phrase on the live line under a running turn: "Walking in starlight for 15s" in place of "Working for 15s".
 * After Tolkien, Homer, Dickens and Austen, kept abstract (no names or places), a few words each, so it reads well before "for 15s" and never hints at a result.
 */
export const MUSINGS = [
  // After Tolkien.
  "Wandering under elder stars",
  "Walking in starlight",
  "Watching the stars wheel",
  "Following the long road",
  "Following where the road goes",
  "Taking the hidden paths",
  "Seeking the hidden door",
  "Finding the lost way",
  "Faring further on",
  "Crossing grey waters",
  "Journeying beyond the hills",
  "Dreaming of distant shores",
  "Following the river's song",
  "Walking under the leaves",
  "Listening to the trees",
  "Delving into the deep places",
  "Climbing to the high places",
  "Pondering in the deep halls",
  "Singing the old songs",
  "Speaking with old voices",
  "Remembering the elder days",
  "Recalling forgotten lore",
  "Counting the long years",
  "Pondering ancient riddles",
  "Weaving old enchantments",
  "Taking long counsel",
  "Mending what was broken",
  "Kindling hope",
  "Keeping a quiet hope",
  "Holding the light",
  "Tending a small fire",
  "Treading softly",
  // After Homer.
  "Invoking the muse",
  "Sailing the wine-dark sea",
  "Rising with rosy-fingered dawn",
  "Catching a fair wind",
  "Rowing the hollow ships",
  "Steering by the stars",
  "Hearing the sea's long roar",
  "Following the long road home",
  "Telling of many wanderings",
  "Speaking winged words",
  "Reading the omens",
  "Pouring a libation",
  "Weighing the golden scales",
  "Spinning the thread of fate",
  "Honouring the guest",
  "Keeping the night watch",
  // After Dickens.
  "Walking through the fog",
  "Winding through narrow streets",
  "Hurrying through the lanes",
  "Listening to the bells",
  "Turning up the gaslight",
  "Trimming the candle",
  "Writing by lamplight",
  "Warming by the grate",
  "Sorting old letters",
  "Keeping the ledger",
  "Minding the hours",
  "Weathering the winter",
  "Keeping a stout heart",
  "Courting good fortune",
  "Mending one's fortunes",
  "Hoping for better days",
  // After Austen.
  "Taking a turn about the room",
  "Walking out in fine weather",
  "Calling upon the neighbours",
  "Composing a letter",
  "Conversing with civility",
  "Reflecting with composure",
  "Weighing first impressions",
  "Weighing sense against feeling",
  "Forming a good opinion",
  "Considering one's prospects",
  "Reconsidering in earnest",
  "Exercising good sense",
  "Observing the proprieties",
  "Attending to the particulars",
  "Persuading gently",
  "Settling the matter amiably",
] as const;

const picked = new Map<number, string>();

/**
 * A phrase drawn at random for a turn, then kept for it by when it began,
 * so it holds still while the turn runs and when the thread is opened again.
 * The next turn draws afresh, never the same phrase twice in a row.
 */
export function musingFor(since: number): string {
  const kept = picked.get(since);
  if (kept) return kept;
  const last = [...picked.values()].pop();
  let phrase: string;
  do phrase = MUSINGS[Math.floor(Math.random() * MUSINGS.length)];
  while (phrase === last);
  picked.set(since, phrase);
  // Only the turns running now need theirs: keep the map small.
  if (picked.size > 64) picked.delete(picked.keys().next().value!);
  return phrase;
}
