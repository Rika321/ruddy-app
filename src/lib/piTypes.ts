// Pi's model providers, as the app reports them (src-tauri/src/pi/providers.rs, bridge.mjs).

/** One provider, as Pi's own code describes it. */
export interface PiProvider {
  id: string;
  name: string;
  /** Pi's own words for the account sign-in, e.g. "Sign in with ChatGPT". Null if it has none. */
  account: string | null;
  /** What Pi calls the key it can keep, e.g. "Anthropic API key". Null if it keeps none. */
  key: string | null;
  /** Set up outside Pi only (cloud credentials): what it needs. */
  outside: string | null;
  /** Pi can run on it now. */
  connected: boolean;
  how: "oauth" | "api_key" | null;
  /** Where the sign-in comes from: "OAuth", "stored credential", "configured API key", or the name of an environment variable. */
  source: string | null;
  /** Kept in Pi's own file, so it can be taken out again from here. */
  stored: boolean;
  /** Added in Pi's models.json: a local or custom endpoint. */
  custom: boolean;
  address: string | null;
  /** How many models it has in all. `models` lists the first of them, once connected. */
  count: number;
  models: { id: string; name: string; context: number | null }[];
}

export interface PiListed {
  providers: PiProvider[];
  /** Pi's own folder, with the home folder written as `~`. */
  home: string;
  /** The file the user's own endpoints are written in. */
  modelsFile: string;
  modelsFileThere: boolean;
}

/** Something Pi asks during a sign-in: a key, a code, an address, or a choice. */
export interface PiPrompt {
  id: number;
  kind: "text" | "secret" | "select" | "manual_code";
  message: string;
  placeholder: string | null;
  options: { id: string; label: string; description?: string }[] | null;
}

/** What the app reports about a sign-in to a provider, tagged with the provider and the attempt. */
export type PiSignInEvent = { provider: string; session: number } & (
  | ({ type: "prompt" } & PiPrompt)
  /** A question that no longer needs an answer: the browser came back first. */
  | { type: "prompt_over"; id: number }
  | { type: "auth_url"; url: string; instructions: string | null }
  | { type: "device_code"; code: string; url: string; expires: number | null }
  | { type: "info"; message: string; links: { url: string; label?: string }[] }
  | { type: "progress"; message: string }
  /** Pi has the sign-in. It may still fetch the provider's models before it ends. */
  | { type: "kept" }
  | { type: "ended"; ok: boolean; cancelled: boolean; message: string | null }
);

export type PiHow = "oauth" | "api_key";
