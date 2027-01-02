import type { IconName } from "../components/Icon";
import { isMac } from "./platform";

/** The pages of Settings, one at a time in the card; their list takes the sidebar's place. */
export type SettingsPage = "agents" | "team" | "prompts" | "browser" | "apps" | "phone" | "voice" | "general";

/** In the order listed; a new `group` starts after a line. */
export const SETTINGS_PAGES: { id: SettingsPage; name: string; icon: IconName; group: number }[] = [
  { id: "agents", name: "Agents", icon: "helper", group: 0 },
  { id: "team", name: "Who does what", icon: "list", group: 0 },
  { id: "prompts", name: "Ruddy System Prompt", icon: "compose", group: 0 },
  { id: "browser", name: "Browser", icon: "globe", group: 1 },
  { id: "apps", name: "Allowed apps", icon: "apps", group: 1 },
  { id: "phone", name: "Phone", icon: "phone", group: 1 },
  { id: "voice", name: "Voice", icon: "mic", group: 1 },
  { id: "general", name: "General", icon: "sliders", group: 2 },
];

/** What the search in the list finds: a page, the row it brings into view (`data-find`), and other words for it. */
export interface SettingsHit {
  page: SettingsPage;
  find: string | null;
  name: string;
  words: string;
}

export const SETTINGS_FIND: SettingsHit[] = [
  { page: "agents", find: null, name: "Sign in or out", words: "account login logout email plan" },
  { page: "agents", find: null, name: "Agent commands", words: "path install cli binary which test" },
  { page: "agents", find: null, name: "Model picker", words: "switch show hide off on" },
  { page: "team", find: null, name: "Who does what", words: "tags roles usual swarm team every project model reasoning" },
  { page: "team", find: "answers", name: "Ruddy answers requests", words: "permissions allow deny approve" },
  { page: "prompts", find: null, name: "Ruddy System Prompt", words: "prompts instructions words custom default reset draft agent" },
  { page: "prompts", find: "prompt:instructions", name: "Manager instructions", words: "system prompt ruddy hand off" },
  { page: "prompts", find: "prompt:answering", name: "Permission rules", words: "system prompt answers requests allow deny approve" },
  { page: "prompts", find: "prompt:assembleSystem", name: "Worker picker prompt", words: "system prompt assemble swarm pick" },
  { page: "prompts", find: "prompt:forkNote", name: "Fork handoff note", words: "system prompt fork thread" },
  { page: "prompts", find: "prompt:protocol", name: "Built-in commands", words: "system prompt locked protocol swarm spawn wait" },
  ...[["claude", "Claude Code"], ["codex", "Codex"], ["agy", "Antigravity"], ["grok", "Grok Build"], ["dsh", "DeepSeek Harness"], ["pi", "Pi"]].flatMap(([id, name]) => [
    { page: "prompts" as const, find: `prompt:${id}-brief`, name: `${name} brief prefix`, words: "system prompt worker start of every brief" },
    { page: "prompts" as const, find: `prompt:${id}-reads`, name: `${name} role description`, words: "system prompt worker reads line" },
  ]),
  { page: "browser", find: "browser-after", name: "Close browsers when not used", words: "idle timeout memory chrome hidden" },
  { page: "browser", find: null, name: "Open browsers", words: "close unused memory chrome" },
  { page: "apps", find: null, name: "Allowed apps", words: "always computer use allow" },
  { page: "phone", find: "phone-codex", name: "Codex in the ChatGPT app", words: "remote mobile phone" },
  { page: "phone", find: "phone-claude", name: "Claude Code in the Claude app", words: "remote control mobile phone" },
  { page: "phone", find: "phone-add", name: "Add a phone", words: "pair code device iphone revoke" },
  { page: "phone", find: "phone-quits", name: "When Ruddy quits", words: "background server keep going stops" },
  { page: "phone", find: "phone-agy", name: "Antigravity in its mobile app", words: "google agy remote control mobile phone" },
  { page: "phone", find: "phone-agy-link", name: "Antigravity link", words: "google agy remote control pair code phone device iphone url" },
  { page: "phone", find: "phone-agy-sync", name: "Antigravity phone turns", words: "google agy remote control sync" },
  { page: "phone", find: "phone-agy-quits", name: "Antigravity when Ruddy quits", words: "google agy remote control background server keep going stops" },
  { page: "phone", find: "phone-grok", name: "Grok Build in its mobile app", words: "xai grok remote control mobile phone pair device" },
  { page: "phone", find: "phone-grok-sync", name: "Grok Build phone turns", words: "xai grok remote control sync" },
  ...(isMac ? [{ page: "voice" as const, find: "system", name: "Voice language", words: "dictation speech apple chinese english microphone" }] : []),
  { page: "voice", find: "now", name: "Test the voice", words: "dictation microphone speech try" },
  { page: "voice", find: "openai", name: "OpenAI voice", words: "gpt transcribe api key speech dictation" },
  { page: "voice", find: "groq", name: "Groq voice", words: "whisper api key speech dictation" },
  { page: "voice", find: "gemini", name: "Gemini voice", words: "google flash api key speech dictation" },
  { page: "voice", find: "siliconflow", name: "SiliconFlow voice", words: "sensevoice api key speech dictation" },
  { page: "voice", find: "custom", name: "OpenAI-compatible voice", words: "custom endpoint server base url api key speech dictation" },
  { page: "general", find: "theme", name: "Theme", words: "dark light appearance system" },
  { page: "general", find: "motion", name: "Motion", words: "reduce reduced motion animation animations streaming replies accessibility appearance system full" },
  { page: "general", find: "storage", name: "Storage", words: "disk space size bytes threads outputs pictures attachments" },
  { page: "general", find: "auto-archive", name: "Auto-archive", words: "inactive threads storage idle old archive retention" },
  { page: "general", find: "clean-up", name: "Clean up storage", words: "clean up free space disk storage outputs details pictures attachments files pasted archived all threads logs clear delete cache" },
  { page: "general", find: "clean-logs", name: "Clean logs", words: "archived threads storage output details space retention clean archived logs" },
  { page: "general", find: "auto-delete", name: "Auto-delete", words: "archived threads storage remove old retention never" },
  { page: "general", find: "auto-update", name: "Automatic updates", words: "update github" },
  { page: "general", find: "version", name: "Version", words: "check for updates about" },
];

const FIND = "ruddy:settings-find";

/** Asks the open page to bring a row into view and mark it for a moment. */
export function findSetting(find: string) {
  window.dispatchEvent(new CustomEvent<string>(FIND, { detail: find }));
}

/** Calls `on` with each row asked for by `findSetting`; returns the way to stop. */
export function onFindSetting(on: (find: string) => void): () => void {
  const listen = (event: Event) => on((event as CustomEvent<string>).detail);
  window.addEventListener(FIND, listen);
  return () => window.removeEventListener(FIND, listen);
}
