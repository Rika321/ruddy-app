// Antigravity in the browser preview: its row in Settings, its models, and what is left of its
// plan. `?agy=out` shows it signed out, `?agy=missing` not installed.

import type { Api } from "./api";
import type { AgentOptions, AgentStatus, ModelOption } from "./types";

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
  ],
  defaultMode: "default",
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
