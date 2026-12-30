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
  "svg & icons": {
    claude: { on: true, tags: ["makes SVGs", "writes code"], model: "opus", effort: "high", why: "Draws the sound and music icons" },
    agy: { on: true, tags: ["makes SVGs", "creative"], model: "neon", effort: "high", why: "Sketches other icon ideas" },
    codex: { on: true, tags: ["reviews visuals", "takes screenshots"], model: "astra", effort: "medium", why: "Checks icons at small sizes" },
    dsh: { on: false, tags: [], why: "Not needed for icons" },
  },
  "ui & frontend": {
    claude: { on: true, tags: ["builds frontends", "designs UI"], model: "opus", effort: "high", why: "Builds the sound settings screen" },
    agy: { on: true, tags: ["designs UI", "creative"], model: "neon", effort: "medium", why: "Tries layouts for the controls" },
    codex: { on: true, tags: ["tests the app", "uses a browser"], model: "astra", effort: "high", why: "Tries the controls in a browser" },
    dsh: { on: true, tags: ["writes tests"], model: "flash", effort: "low", why: "Tests the sound settings, cheaply" },
  },
  animation: {
    claude: { on: true, tags: ["makes animations", "makes video", "makes sound"], model: "opus", effort: "max", why: "Animates and scores the trailer" },
    agy: { on: true, tags: ["makes pictures", "plans the work"], model: "neon", effort: "high", why: "Storyboards and draws the frames" },
    codex: { on: true, tags: ["reviews video", "takes screenshots"], model: "astra", effort: "high", why: "Checks timing frame by frame" },
    dsh: { on: false, tags: [], why: "Not needed for animation" },
  },
  "slides & deck": {
    claude: { on: true, tags: ["makes slides", "makes charts"], model: "opus", effort: "high", why: "Builds the deck about the trailer" },
    agy: { on: true, tags: ["writes copy", "plans the work"], model: "neon", effort: "high", why: "Outlines and words each slide" },
    codex: { on: true, tags: ["makes pictures", "reviews visuals"], model: "astra", effort: "medium", why: "Draws pictures, checks the slides" },
    dsh: { on: false, tags: [], why: "Not needed for slides" },
  },
  "data & viz": {
    claude: { on: true, tags: ["makes charts", "writes docs"], model: "opus", effort: "high", why: "Charts and explains the numbers" },
    agy: { on: true, tags: ["reads long files", "fact-checks"], model: "neon", effort: "high", why: "Reads the logs, checks figures" },
    codex: { on: false, tags: [], why: "Not needed for the charts" },
    dsh: { on: true, tags: ["analyses data", "writes code"], model: "pro", effort: "max", why: "Works through the play data" },
  },
  "bug hunt & qa": {
    claude: { on: true, tags: ["explores codebases", "fixes bugs"], model: "opus", effort: "xhigh", why: "Traces audio bugs to their cause" },
    agy: { on: false, tags: [], why: "Not needed for the bug hunt" },
    codex: { on: true, tags: ["tests the app", "uses a browser", "takes screenshots"], model: "astra", effort: "xhigh", why: "Plays it and catches sound bugs" },
    dsh: { on: true, tags: ["writes tests", "fast"], model: "pro", effort: "high", why: "Tests for each bug found" },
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
