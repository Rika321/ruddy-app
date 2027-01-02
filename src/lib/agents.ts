// Which agents are switched on, and how an agent's sign-in reads in words (Settings).

import type { AgentStatus } from "./types";
import { isMac } from "./platform";
import { prefs } from "./prefs";

const OFF = "ruddy:agents-off";

/** The agents the user switched off. Every other agent is on. */
export function storedOff(): string[] {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(OFF) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === "string") : [];
  } catch {
    return [];
  }
}

export function storeOff(off: string[]) {
  try {
    prefs.setItem(OFF, JSON.stringify(off));
  } catch {
    // The switch still applies for this run.
  }
}

/** Where an agent's sign-in stands. */
export type AgentState = "missing" | "out" | "unknown" | "in";

export function stateOf(agent: AgentStatus): AgentState {
  if (!agent.installed) return "missing";
  if (agent.signedIn === true) return "in";
  return agent.signedIn === false ? "out" : "unknown";
}

/** "Signed in · Claude Max", "Not signed in", "Not found". */
export function stateWords(agent: AgentStatus): string {
  switch (stateOf(agent)) {
    case "missing":
      return "Not found";
    case "out":
      return agent.providers ? "No provider yet" : "Not signed in";
    case "unknown":
      return agent.providers ? "Could not check its providers" : "Could not check the sign-in";
    case "in":
      // An agent that runs on providers is ready once it has one: there is no one sign-in to name.
      if (agent.providers) return agent.plan ? `Ready · ${agent.plan}` : "Ready";
      return agent.plan ? `Signed in · ${agent.plan}` : "Signed in";
  }
}

/** The line at the foot of the projects: "Claude Code", or "Claude Code · sign in". */
export function footLine(agent: AgentStatus): { ready: boolean; name: string; note: string | null } {
  const state = stateOf(agent);
  const ready = agent.supported && state === "in";
  const note = state === "missing" ? "not found" : state === "out" ? (agent.providers ? "add a provider" : "sign in") : state === "unknown" ? "sign-in unknown" : null;
  return { ready, name: agent.name, note: ready ? null : note };
}

/**
 * What to run to install each agent: in a terminal on a Mac, in PowerShell on Windows. DeepSeek
 * Harness comes as its app, which also holds its command and its sign-in.
 */
export const INSTALL: Record<string, string> = isMac
  ? {
      claude: "curl -fsSL https://claude.ai/install.sh | bash",
      codex: "npm install -g @openai/codex",
      agy: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
      grok: "curl -fsSL https://x.ai/cli/unified/install.sh | bash",
      dsh: "brew install --cask deepseek-harness",
      pi: "curl -fsSL https://pi.dev/install.sh | sh",
    }
  : {
      claude: "irm https://claude.ai/install.ps1 | iex",
      codex: "npm install -g @openai/codex",
      grok: "irm https://x.ai/cli/unified/install.ps1 | iex",
      dsh: "irm https://download.deepseek.com/desktop/dsh-latest-windows-x64.exe -OutFile $env:TEMP\\dsh-setup.exe; & $env:TEMP\\dsh-setup.exe",
      pi: "irm https://pi.dev/install.ps1 | iex",
    };
