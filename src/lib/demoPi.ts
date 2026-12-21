// Sample data for Pi in the browser preview (`npm run dev`): its providers, its models,
// and sign-ins that play out by themselves, so the page of providers has something to do.
// The preview can show Pi with nothing connected, not installed, or with providers that
// cannot be read: `?pi=none`, `?pi=missing`, `?pi=broken`.

import type { Api } from "./api";
import type { PiHow, PiListed, PiProvider, PiSignInEvent } from "./piTypes";
import type { AgentOptions, AgentStatus } from "./types";

type PiApi = Pick<Api, "piProviders" | "piSignIn" | "piReply" | "piCancel" | "piSignOut" | "onPiSignIn">;

const at = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("pi");

/** Copied from what Pi 1.5.2 listed on 2026-11-28: id, name, its words for an account sign-in, the key it keeps, how many models. */
const LISTED: [string, string, string | null, string | null, number][] = [
  ["amazon-bedrock", "Amazon Bedrock", null, "AWS credentials or bearer token", 202],
  ["ant-ling", "Ant Ling", null, "Ant Ling API key", 3],
  ["anthropic", "Anthropic", "Anthropic (Claude Pro/Max)", "Anthropic API key", 18],
  ["azure", "Azure", null, "Azure OpenAI API key", 45],
  ["baseten", "Baseten", null, "Baseten API key", 15],
  ["cerebras", "Cerebras", null, "Cerebras API key", 2],
  ["cloudflare-ai-gateway", "Cloudflare AI Gateway", null, "Cloudflare API key", 59],
  ["cloudflare-workers-ai", "Cloudflare Workers AI", null, "Cloudflare API key", 19],
  ["deepseek", "DeepSeek", null, "DeepSeek API key", 2],
  ["fireworks", "Fireworks", null, "Fireworks API key", 27],
  ["github-copilot", "GitHub Copilot", "GitHub Copilot", "GitHub Copilot token", 27],
  ["google", "Google", null, "Gemini API key", 23],
  ["google-vertex", "Google Vertex AI", null, "Google Cloud credentials", 13],
  ["groq", "Groq", null, "Groq API key", 7],
  ["huggingface", "Hugging Face", null, "Hugging Face token", 78],
  ["kimi-coding", "Kimi For Coding", "Sign in with Kimi Code", "Kimi API key", 6],
  ["meta", "Meta", "Sign in with Meta", "Meta Model API key", 7],
  ["minimax", "MiniMax", null, "MiniMax API key", 4],
  ["minimax-cn", "MiniMax CN", null, "MiniMax CN API key", 4],
  ["mistral", "Mistral", null, "Mistral API key", 34],
  ["moonshotai", "Moonshot AI", null, "Moonshot AI API key", 6],
  ["moonshotai-cn", "Moonshot AI CN", null, "Moonshot AI API key", 6],
  ["nvidia", "NVIDIA", null, "NVIDIA API key", 20],
  ["openai", "OpenAI", "Sign in with ChatGPT", "OpenAI API key", 44],
  ["openai-codex", "OpenAI Codex", "OpenAI (ChatGPT Plus/Pro)", null, 8],
  ["opencode", "OpenCode Zen", null, "OpenCode API key", 85],
  ["opencode-go", "OpenCode Go", null, "OpenCode API key", 32],
  ["openrouter", "OpenRouter", "Sign in with OpenRouter", "OpenRouter API key", 403],
  ["qwen-token-plan", "Qwen Token Plan", null, "Qwen Token Plan API key", 21],
  ["qwen-token-plan-cn", "Qwen Token Plan CN", null, "Qwen Token Plan CN API key", 21],
  ["qwen-token-plan-individual", "Qwen Token Plan Individual", null, "Qwen Token Plan Individual API key", 10],
  ["qwen-token-plan-individual-cn", "Qwen Token Plan Individual CN", null, "Qwen Token Plan Individual CN API key", 10],
  ["radius", "Radius", "Radius", "Radius API key", 35],
  ["together", "Together", null, "Together API key", 16],
  ["typesafe", "TypeSafe", null, "TypeSafe API key", 0],
  ["vercel-ai-gateway", "Vercel AI Gateway", null, "Vercel AI Gateway API key", 307],
  ["xai", "xAI", "Sign in with SuperGrok or X Premium", "xAI API key", 4],
  ["xiaomi", "Xiaomi", null, "Xiaomi API key", 3],
  ["xiaomi-token-plan-ams", "Xiaomi Token Plan AMS", null, "Xiaomi Token Plan AMS API key", 2],
  ["xiaomi-token-plan-cn", "Xiaomi Token Plan CN", null, "Xiaomi Token Plan CN API key", 2],
  ["xiaomi-token-plan-sgp", "Xiaomi Token Plan SGP", null, "Xiaomi Token Plan SGP API key", 2],
  ["zai", "Z.AI", null, "Z.AI API key", 7],
  ["zai-coding-cn", "Z.AI Coding CN", null, "Z.AI Coding CN API key", 4],
];

const CODEX_MODELS: [string, string, number][] = [
  ["gpt-6.1-sol", "GPT-6.1 Sol", 500000],
  ["gpt-6.1-terra", "GPT-6.1 Terra", 500000],
  ["gpt-6-astra", "GPT-6 Astra", 272000],
  ["gpt-6-sol", "GPT-6 Sol", 272000],
  ["gpt-6-luna", "GPT-6 Luna", 272000],
  ["gpt-5.6-sol", "GPT-5.6 Sol", 272000],
  ["gpt-5.6-terra", "GPT-5.6 Terra", 272000],
  ["gpt-5.6-luna", "GPT-5.6 Luna", 272000],
];
/** Stand-ins: the preview does not know what a real key would list. */
const ROUTER_MODELS: [string, string, number][] = [
  ["sample/large", "Sample Large", 400000],
  ["sample/medium", "Sample Medium", 200000],
  ["sample/small:free", "Sample Small (free)", 128000],
];

const providers: PiProvider[] = LISTED.map(([id, name, account, key, count]) => ({
  id,
  name,
  account,
  key,
  outside: null,
  connected: false,
  how: null,
  source: null,
  stored: false,
  custom: false,
  address: null,
  count,
  models: [],
}));

function connect(id: string, how: PiHow, source: string, stored: boolean, models: [string, string, number][]) {
  const provider = providers.find((p) => p.id === id);
  if (!provider) return;
  Object.assign(provider, { connected: true, how, source, stored, models: models.map(([mid, name, context]) => ({ id: mid, name, context })) });
  if (models.length > provider.count || id === "openai-codex") provider.count = models.length;
}

if (at !== "none" && at !== "missing") {
  connect("openai-codex", "oauth", "OAuth", true, CODEX_MODELS);
  connect("openrouter", "api_key", "OPENROUTER_API_KEY", false, ROUTER_MODELS);
  providers.push({
    id: "ollama",
    name: "Ollama",
    account: null,
    key: "API key",
    outside: null,
    connected: true,
    how: "api_key",
    source: "configured API key",
    stored: false,
    custom: true,
    address: "http://localhost:11434/v1",
    count: 1,
    models: [{ id: "qwen2.5-coder:7b", name: "qwen2.5-coder:7b", context: 128000 }],
  });
}

const LEVELS = ["minimal", "low", "medium", "high", "xhigh", "max"];

function modelsOffered(): AgentOptions["models"] {
  return providers
    .filter((p) => p.connected)
    .flatMap((p) =>
      p.models.map((m) => ({
        value: `${p.id}/${m.id}`,
        name: m.name,
        description: `${p.name} · ${m.id}`,
        resolved: `${p.id}/${m.id}`,
        efforts: p.custom ? [] : LEVELS,
        autoMode: true,
        fast: false,
        group: p.name,
      })),
    );
}

/** What Pi offers under the composer: the models of every provider that is connected, and Ruddy's three modes for it. */
export function piOffered(): AgentOptions {
  const models = modelsOffered();
  const usual = models[0] ?? null;
  return {
    models,
    // Pi starts on its first connected provider's first model, at Medium where that model takes levels.
    defaultModel: usual?.value ?? null,
    defaultEffort: usual?.efforts.includes("medium") ? "medium" : null,
    defaultSource: usual ? "~/.pi/agent/settings.json" : null,
    modes: [
      { value: "read", name: "Read only", description: "reads and answers, changes nothing and runs no commands", risky: false },
      { value: "ask", name: "Ask first", description: "asks before changing files or running commands", risky: false },
      { value: "full", name: "Full access", description: "changes files and runs commands without asking, as Pi does by itself", risky: true },
    ],
    defaultMode: "ask",
    // As the app lists them: Pi's own Compact, which Ruddy asks for with Pi's `compact`.
    commands: [{ name: "compact", typed: "/compact", description: "Sum up the conversation so far to make room", hint: "[what to keep]" }],
  };
}

export const demoPiAgent: AgentStatus = {
  id: "pi",
  name: "Pi",
  installed: true,
  supported: true,
  version: "1.5.2",
  path: "~/.local/bin/pi",
  signedIn: true,
  hint: null,
  providers: true,
};

/** Brings the agent's row in line with what is connected. */
function restate() {
  if (at === "missing") {
    Object.assign(demoPiAgent, { installed: false, signedIn: null, version: null, path: null, plan: null, hint: "not installed" });
    return;
  }
  const ready = providers.filter((p) => p.connected);
  Object.assign(demoPiAgent, {
    signedIn: ready.length > 0,
    plan: ready.length === 1 ? ready[0].name : ready.length ? `${ready.length} providers` : null,
    hint: ready.length ? null : "add a provider",
  });
}
restate();

const hearers = new Set<(event: PiSignInEvent) => void>();
const running = new Map<string, { session: number; how: PiHow; timers: number[]; asked: number; steps: string[] }>();
let lastSession = 0;

type News = PiSignInEvent extends infer E ? (E extends PiSignInEvent ? Omit<E, "provider" | "session"> : never) : never;

function tell(provider: string, session: number, news: News) {
  for (const hear of hearers) hear({ provider, session, ...news } as PiSignInEvent);
}

function end(provider: string, how: "ok" | "wrong" | "cancelled") {
  const run = running.get(provider);
  if (!run) return;
  running.delete(provider);
  run.timers.forEach((timer) => window.clearTimeout(timer));
  if (how === "ok") {
    const stored = run.how === "oauth" ? "OAuth" : "stored credential";
    connect(provider, run.how, stored, true, [["sample-1", "Sample One", 200000], ["sample-2", "Sample Two", 128000]]);
    restate();
    tell(provider, run.session, { type: "kept" });
  }
  if (how !== "cancelled") {
    tell(provider, run.session, { type: "ended", ok: how === "ok", cancelled: false, message: how === "wrong" ? "401: that key was not accepted" : null });
  }
}

/** The questions a key sign-in asks, in Pi's own words. Cloudflare asks for more than a key. */
function questions(provider: PiProvider): { kind: "secret" | "text"; message: string }[] {
  if (provider.id.startsWith("cloudflare")) {
    return [
      { kind: "secret", message: "Enter Cloudflare API key" },
      { kind: "text", message: "Enter Cloudflare account ID" },
    ];
  }
  return [{ kind: "secret", message: `Enter ${provider.key ?? "API key"}` }];
}

function ask(provider: string) {
  const run = running.get(provider);
  const about = providers.find((p) => p.id === provider);
  if (!run || !about) return;
  const all = questions(about);
  const next = all[run.asked];
  if (!next) {
    end(provider, run.steps.includes("wrong") ? "wrong" : "ok");
    return;
  }
  run.asked += 1;
  tell(provider, run.session, { type: "prompt", id: run.asked, kind: next.kind, message: next.message, placeholder: null, options: null });
}

/** A code to type on the provider's page, and then the page being finished by itself. */
function code(provider: string, url: string) {
  const run = running.get(provider);
  if (!run) return;
  tell(provider, run.session, { type: "device_code", code: "8F2A-91CD", url, expires: 900 });
  run.timers.push(window.setTimeout(() => end(provider, "ok"), 7000));
}

export const demoPiApi: PiApi = {
  async piProviders(): Promise<PiListed> {
    if (at === "broken") throw "Ruddy could not find Pi’s own code from its command, so it cannot show or change its providers here. Use `pi auth login` in a terminal.";
    return structuredClone({ providers, home: "~/.pi/agent", modelsFile: "/Users/you/.pi/agent/models.json", modelsFileThere: at !== "none" });
  },
  async piSignIn(provider, how) {
    const about = providers.find((p) => p.id === provider);
    if (!about) throw "Ruddy does not know that provider.";
    end(provider, "cancelled");
    const session = ++lastSession;
    const run = { session, how, timers: [] as number[], asked: 0, steps: [] as string[] };
    running.set(provider, run);
    const later = (ms: number, what: () => void) => run.timers.push(window.setTimeout(what, ms));
    if (how === "api_key") later(350, () => ask(provider));
    else if (provider === "github-copilot") {
      later(350, () => {
        run.asked = 1;
        tell(provider, session, { type: "prompt", id: 1, kind: "text", message: "GitHub Enterprise URL/domain (blank for github.com)", placeholder: null, options: null });
      });
    } else if (["xai", "kimi-coding", "meta"].includes(provider)) later(350, () => code(provider, "https://example.com/device"));
    else {
      later(350, () => tell(provider, session, { type: "auth_url", url: "https://example.com/sign-in", instructions: null }));
      if (provider === "anthropic") {
        later(500, () => {
          run.asked = 1;
          tell(provider, session, { type: "prompt", id: 1, kind: "manual_code", message: "Paste the code Anthropic shows after you sign in:", placeholder: null, options: null });
        });
      }
      later(7000, () => end(provider, "ok"));
    }
    return session;
  },
  async piReply(provider, _id, value) {
    const run = running.get(provider);
    if (!run) throw "That sign-in is over.";
    if (value === null) return;
    run.steps.push(value.trim());
    if (run.how === "api_key") ask(provider);
    else if (provider === "github-copilot") code(provider, "https://github.com/login/device");
    else end(provider, value.trim() === "wrong" ? "wrong" : "ok");
  },
  async piCancel(provider) {
    end(provider, "cancelled");
  },
  async piSignOut(provider) {
    const about = providers.find((p) => p.id === provider);
    if (about) Object.assign(about, { connected: false, how: null, source: null, stored: false, models: [] });
    restate();
  },
  onPiSignIn(handler) {
    hearers.add(handler);
    return () => hearers.delete(handler);
  },
};
