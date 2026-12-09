// A stand-in manager for the preview: what Opus 5.5 really answered for each kind of work in a
// small game project with "Add music and sound effects, and a 15-second trailer" in the box,
// fitted to the models the preview's agents list.

import type { AssembleAsk, AssembleOffer, Assembled, AssemblePick } from "./assemble";

interface Said {
  on: boolean;
  tags: string[];
  /** Words to find the model by in the agent's list, and the level. */
  model?: string;
  effort?: string;
  why: string;
}

const SAID: Record<string, Record<string, Said>> = {
  "": {
    claude: { on: true, tags: ["writes code", "plans the work"], model: "sonnet", effort: "high", why: "Wires audio into game, plans trailer" },
    codex: { on: true, tags: ["makes sound", "makes video"], model: "astra", effort: "high", why: "Creates music, effects and trailer" },
    dsh: { on: false, tags: [], why: "No tests needed this round" },
  },
  "game maker": {
    claude: { on: true, tags: ["writes code", "plans the work"], model: "opus", effort: "medium", why: "Wires audio into game, plans work" },
    codex: { on: true, tags: ["makes sound", "makes video"], model: "astra", effort: "high", why: "Creates music, effects and trailer" },
    dsh: { on: false, tags: [], why: "Not needed for audio and trailer" },
  },
  "movie maker": {
    claude: { on: true, tags: ["makes video", "makes sound", "writes code", "plans the work"], model: "opus", effort: "high", why: "Audio integration, trailer edit, planning" },
    codex: { on: true, tags: ["takes screenshots", "uses the computer", "makes pictures"], model: "terra", effort: "medium", why: "Captures gameplay footage and trailer stills" },
    dsh: { on: false, tags: [], why: "Not needed" },
  },
  code: {
    claude: { on: true, tags: ["writes code", "reviews code"], model: "opus", effort: "high", why: "Builds trailer capture, reviews all" },
    codex: { on: true, tags: ["writes code", "fixes bugs"], model: "sol", effort: "medium", why: "Codes WebAudio music and effects" },
    dsh: { on: true, tags: ["writes tests"], model: "flash", effort: "low", why: "Tests for audio triggers, cheaply" },
  },
  research: {
    claude: { on: true, tags: ["searches the web", "reads long files"], model: "opus", effort: "high", why: "Researches music, sound effects, trailer options" },
    codex: { on: false, tags: [], why: "Not needed for research" },
    dsh: { on: false, tags: [], why: "No data to analyse" },
  },
  review: {
    claude: { on: true, tags: ["reviews code", "careful"], model: "opus", effort: "high", why: "Careful review of audio code changes" },
    codex: { on: true, tags: ["reviews code"], model: "terra", effort: "medium", why: "Checks trailer and sound hookup" },
    dsh: { on: false, tags: [], why: "Not needed for review" },
  },
  playtester: {
    claude: { on: true, tags: ["fixes bugs"], model: "sonnet", effort: "high", why: "Fixes bugs the playtester finds" },
    codex: { on: true, tags: ["uses a browser", "takes screenshots", "clicks and types"], model: "terra", effort: "medium", why: "Plays it in a browser" },
    dsh: { on: false, tags: [], why: "Not needed for playtesting" },
  },
};

function pickFor(offer: AssembleOffer, said: Said | undefined): AssemblePick {
  if (!said) return { agent: offer.id, on: false, tags: [], model: null, effort: null, fast: false, why: "Not needed" };
  const model = said.model ? offer.models.find((m) => `${m.value} ${m.name}`.toLowerCase().includes(said.model as string)) : undefined;
  const effort = model && said.effort && model.efforts.includes(said.effort) ? said.effort : null;
  return { agent: offer.id, on: said.on, tags: said.tags, model: model?.value ?? offer.model, effort: model ? effort : offer.effort, fast: false, why: said.why };
}

export async function demoAssemble(ask: AssembleAsk): Promise<Assembled> {
  await new Promise((done) => setTimeout(done, 1800));
  const kind = (ask.kind ?? "").trim().toLowerCase();
  // A kind the preview never saw gets the playtester's answer, as the mocks did.
  const said = SAID[kind] ?? (kind ? SAID.playtester : SAID[""]);
  return { workers: ask.workers.map((offer) => pickFor(offer, said[offer.id])), problems: [], ms: 1800 };
}
