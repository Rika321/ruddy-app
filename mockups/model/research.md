# Model & Reasoning Effort Pickers (Late 2026)

## AI Apps Comparison

| App | Picker location | Closed button | Reasoning effort UI & levels | Auto / Default | Descriptions / badges | Favorites | Search | Keyboard shortcuts | Provider grouping | Per sub-agent / worker model |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **ChatGPT** | Inside message box (web/desktop/mobile) [1][2] | Model + effort shown together [1][2] | Discrete slider (`Instant`, `Medium`, `High`, `Extra High`, `Pro`); Free/Go one-message `Think` / `Think harder` toggle [1][2] | `Default` starts on `Instant`, auto-escalates or suggests higher reasoning [1] | One-line role descriptions; lightning-bolt speed toggle (`Standard`, `Fast`, `Ultrafast`) [1] | None documented [1] | None documented [1] | `⌃⇧M` / `Ctrl+Shift+M` select effort; `⌃⌘M` / `Alt+M` recent models [3] | Single provider (OpenAI); `Older models` submenu [1] | Hosted subagents inherit or run proactively in `Ultra`; explicit per-worker picker not in web UI [4] |
| **Claude apps** (claude.ai / desktop) | Next to send button in message box (web/desktop/mobile) [5] | Selected model + effort level [5] | `Effort` submenu list (`Low`, `Medium`, `High`, `Extra high (xhigh)`, `Max`) + separate `Thinking`/`Extended` toggle inside `Effort` (hidden when always-on) [5] | Per-model recommended effort labeled `Default`; Enterprise admin default [5] | `Default` tag on effort; `More models` submenu; usage-impact notes [5] | None documented [5] | None documented [5] | None documented for model/effort [5] | Single provider (Anthropic); `More models` submenu [5] | Not documented for consumer web/desktop chat [5] |
| **Claude Code** (`/model`, `/effort`) | Interactive TUI dialog via `/model` or `/effort`; persistent footer/status line [6][7][9] | Status line shows `model.display_name` + effort level (optional `/statusline`) [9] | Inline `Left`/`Right` arrow slider inside `/model` picker (`ModelPicker`) and standalone `/effort` slider (`low`, `medium`, `high`, `xhigh`, `max`) [6][7] | `default` / `best` aliases; per-model default effort (`medium`/`high`/`xhigh`); `s` applies to current session only [6][7] | One-line model/billing notes (e.g., `Requires usage credits`); Fast mode toggle (`Meta+O`) [6][7] | None documented (`availableModels` allowlist in settings) [6] | None documented [6] | `Meta+P` (`⌥P`/`Alt+P`) open picker; `←`/`→` effort; `s` session-only; `Meta+O` fast mode [7] | Single provider family (Anthropic + gateway model IDs) [6] | Yes: YAML frontmatter `model:` & `effort:` in `.claude/agents/*.md`, `inherit`, or `CLAUDE_CODE_SUBAGENT_MODEL` [8] |
| **Codex** (app, IDE, CLI) | App/IDE: beneath composer; CLI: interactive `/model` picker or `-m` flag [2] | Model + reasoning control shown together beneath composer (app/IDE) [2] | App: `Power` slider + `Advanced` submenu; CLI/IDE: list (`low`, `medium`, `high`, `xhigh`, `max`, `ultra`) [2][4] | Model default effort; `Ultra` orchestrates parallel subagents [2][4] | Speed/cost/capability guidance per model; `Ultra` / `Persistent` mode labels [2] | Recent models list (`⌃⌘M` / `Alt+M`) [3] | None documented [2][3] | App: `⌃⇧M`/`Ctrl+Shift+M` effort, `⌃⌘M`/`Alt+M` recent models [3] | Single provider (OpenAI) [2] | Yes: `agents.default_subagent_model` & `default_subagent_reasoning_effort` in `config.toml`, or per-agent `.codex/agents/*.toml` [4] |
| **Cursor** (now Grok Build) | Top of chat/agent input box [12] | Model name + variant/effort indicator [11][12] | Per-model effort list/options (`low`, `medium`, `high`, etc.) + `Fast` toggle; legacy `Max Mode` toggle for extended context [11][13] | `Auto` router with 3 modes: `Cost` (classic Auto), `Balance`, `Intelligence` [10][11] | Context size (`256k`/`1M`), `Fast` / `Thinking` badges, pricing/legacy request multiplier (`2 requests`), `Other models` group [11][14] | Enabled-model toggles in `Settings > Models` [12][14] | Filter/search in picker (`Cmd+/` / `Ctrl+/`, UI details not directly checked) [12][14] | Cycle models hotkey in chat input (`Cmd+/` / `Ctrl+/`) [12][14] | Grouped by provider (built-in + Anthropic, Google, OpenAI, etc.) [11][14] | Yes: `.cursor/agents/*.md` frontmatter `model: inherit` or bracket syntax `model: claude-opus-5[effort=high,context=300k]` [13] |
| **GitHub Copilot in VS Code** | Chat input field dropdown (+ `Manage Language Models` modal editor) [15] | Active model name (or `Auto` / `Copilot Fusion`) [15] | Model configuration submenu inside picker for thinking effort + context size (hidden on non-reasoning models) [15] | `Auto` (single-model), `Copilot Fusion` (multi-pass), custom `Model routers` (preview), `Org default` badge [15][16] | Request multipliers / AI credit costs, `Org default`, capabilities (`tools`, `vision`, `agent`), context size in editor [15][16][18] | Visibility toggles in `Manage Language Models` pin which models appear in picker [15] | Text box + structured filters (`@provider:`, `@capability:`, `@visible:`) in Language Models editor [15] | `Ctrl+Alt+.` / `Cmd+Alt+.` open picker (not directly verified in current docs) [41] | Grouped by provider (default) or visibility; supports Copilot, BYOK, local Ollama [15][19] | Yes: `.github/agents/*.agent.md` `model` frontmatter, or explicit model arg to `runSubagent` [17] |
| **Zed** | Agent Panel message editor footer [20] | Provider icon + model name (dot badge when thread-only override active) [20] | Thinking toggle (`enable_thinking`) + thinking effort menu (`low`, `medium`, `high`, `xhigh`) [21] | Picking a model updates `agent.default_model`; `Cmd`-click / `Cmd+Enter` overrides thread-only [20][21] | Provider logo left of model; `"No tools"` warning badge; vision capability notes [20] | Hover star icon in picker or `agent.favorite_models` in `settings.json` [20][21] | Search/filter inside model selector (not directly verified in docs) [20] | `Cmd+Alt+/` / `Ctrl+Alt+/` open picker; `Alt+Tab` / `Alt+L` cycle favorites; `Cmd+Enter` thread-only [20] | Grouped/badged by provider (Zed-hosted, API keys, subscriptions, gateways, Ollama) [20] | Yes: `agent.subagent_model` (plus `agent.compaction_model` and feature-specific models) with own `provider`, `model`, `enable_thinking`, `effort` [21] |
| **Windsurf** (now Devin Desktop) | Dropdown below agent/Cascade input box [23][24] | Active model (or `Adaptive` / `Fusion`) [23][24] | Model effort variants / picker control (`Low`, `Medium`, `High`, `XHigh`, `Max`) + `Fast`/`Ultrafast` toggle [22][24] | `Adaptive` router at top of list; `Fusion` lead+sidekick preset [23][24] | Credit/ACU/token pricing per model & effort tier; `Ultrafast` speed variant; recommended sidekick tags [22][24] | Favorites/pinning not verified in current Devin Desktop docs [22][23] | Search/filter not verified in current Devin Desktop docs [22][23] | Custom/keymap shortcuts not verified in current Devin Desktop docs [22][24] | Multi-provider list (Cognition SWE-2/2.1, Claude, GPT) [22] | Yes: `Fusion` lets you pick a frontier **Lead** model (+ effort) paired with a cost-efficient **Sidekick** execution model [24] |
| **Raycast AI** | AI Chat title bar, `/` slash menu in composer, or Action Panel (`⌘K`) [25] | Model name + `Auto` preference (`Lightweight`/`Balanced`/`Flagship`) in title bar [25] | Per-model `Reasoning Effort` dropdown (recommended marked `Default`) + dedicated shortcut [25][26] | `Auto` with 3 preferences (`Lightweight`, `Balanced` default, `Flagship`); `Last Used Model` per surface [25] | Plan tier badges (`Pro+` muted until upgrade); capability/speed descriptions [25] | Per-surface defaults (`AI Chat`, `Quick AI`, `Custom AI Commands`) rather than star list [25] | Search-as-you-type in Raycast picker / Action Panel [25] | `⇧⌘M` / `Ctrl+Shift+M` model; `⇧⌘U` / `Ctrl+Shift+U` effort; `⇧⌘Y` creativity [26] | Grouped by built-in providers, local Ollama, and `providers.yaml` custom providers [28] | Yes: **Presets** (custom agents) lock a specific `Model` (or `Inherit`) + `Reasoning Effort` + scoped AI Extensions [27] |
| **T3 Chat** | Bottom-left of message composer [30] | Model name + reasoning state (live UI not directly inspected) [30] | Per-model reasoning effort selector + URL param `effort` (`/new?model=...&effort=...`); some reasoning models listed as separate entries [29][30] | Fallback to model default effort when unset/unsupported [29] | Usage-cost impact notes (Base/Burst buckets); training-data indicator when enabled [29] | `Settings > Models` enable/disable toggles (users requested dedicated Favorites tab) [30] | Search/filter in picker (exact 2026 UI not directly verified) [30] | `Cmd/Ctrl+Shift+M` & `Cmd/Ctrl+Shift+E` verified only for companion T3 Code, not T3 Chat web [31] | Multi-provider (OpenAI, Anthropic, Google, OpenRouter) [29][30] | None documented in T3 Chat FAQ [29] |
| **Gemini** | Bottom of chat box (desktop web) [32] | Currently selected model name (`Auto`, `Hydrogen`, `Neon`, `Carbon`) [32] | Manual thinking-level list inside model picker: `Low` (default when manual), `Medium`, `High` [32] | `Auto` routes between `Hydrogen` and fast lightweight model + thinking level to conserve usage [32] | One-line role descriptions per model; lock icon for higher-tier plans [32] | None documented [32] | None documented [32] | None documented for model/effort switching [32] | Single provider (Google) [32] | Ongoing agent chat locks out manual switching (uses `Hydrogen` auto-adjusted); custom **Gems** configure prompt/files without per-Gem model picker documented [32][33] |

## Platform Guidance

| Platform & Control | Key Guidance | Source |
| --- | --- | --- |
| **Apple HIG — Pop-up buttons** | Use for a flat list of mutually exclusive options/states; closed button updates to current selection (or useful default); use a pull-down button instead for submenus or multi-select. | [34] |
| **Apple HIG — Menus** | Space-efficient temporary list of options/commands; show keyboard shortcuts inline; use icons sparingly and with purpose; dim unavailable items instead of hiding the whole menu. | [35] |
| **Apple HIG — Segmented controls** | Linear set of 2+ equal-width segments showing active state; cap at ≤5 segments on narrow screens (5–7 wide); use text OR icons (do not mix). | [36] |
| **Apple HIG — Sliders** | Horizontal track with min on leading side and max on trailing side; macOS supports tick marks for discrete levels; pair with labels/icons to communicate scale. | [37] |
| **Material 3 — Menus** | Temporary surface anchored to a button/field for compact option lists; organize long lists with dividers, gaps, or submenus instead of permanent chips/radios. | [38] |
| **Material 3 — Segmented buttons** | 2–5 single- or multi-select segments (`Radiogroup`/`Checkbox` semantics); deprecated in M3 Expressive in favor of connected button groups. | [39] |
| **Material 3 — Sliders** | Continuous or discrete range where changes apply immediately; show a value indicator on drag/focus so users see exact step selection. | [40] |

## Sources

| ID | Link | Status |
| --- | --- | --- |
| [1] | https://help.openai.com/en/articles/20001354-choosing-a-model-in-chatgpt | checked |
| [2] | https://learn.chatgpt.com/docs/models | checked |
| [3] | https://learn.chatgpt.com/docs/reference/commands | checked |
| [4] | https://learn.chatgpt.com/docs/agent-configuration/subagents | checked |
| [5] | https://support.claude.com/en/articles/8664678-change-the-model-effort-and-thinking-settings | checked |
| [6] | https://code.claude.com/docs/en/model-config | checked |
| [7] | https://code.claude.com/docs/en/keybindings | checked |
| [8] | https://code.claude.com/docs/en/sub-agents | checked |
| [9] | https://code.claude.com/docs/en/statusline | checked |
| [10] | https://cursor.com/blog/router | checked |
| [11] | https://docs.grok.com/build/agents-window/models-and-pricing | checked |
| [12] | https://docs.grok.com/build/agents-window/agent/prompting | checked |
| [13] | https://docs.grok.com/build/agents-window/subagents | checked |
| [14] | https://forum.cursor.com/t/model-picker-switching-to-models-under-other-models-requires-two-clicks-regression/166918 | not checked |
| [15] | https://code.visualstudio.com/docs/agent-customization/language-models | checked |
| [16] | https://code.visualstudio.com/docs/agents/concepts/language-models | checked |
| [17] | https://code.visualstudio.com/docs/agents/run/subagents | checked |
| [18] | https://code.visualstudio.com/blogs/2025/09/15/autoModelSelection | checked |
| [19] | https://code.visualstudio.com/docs/agent-customization/model-providers | checked |
| [20] | https://zed.dev/docs/ai/agent-panel | checked |
| [21] | https://zed.dev/docs/ai/agent-settings | checked |
| [22] | https://docs.devin.ai/desktop/models | checked |
| [23] | https://docs.devin.ai/desktop/adaptive | checked |
| [24] | https://docs.devin.ai/desktop/fusion | checked |
| [25] | https://manual.raycast.com/ai/ai-chat | checked |
| [26] | https://manual.raycast.com/keyboard-shortcuts | checked |
| [27] | https://manual.raycast.com/ai/presets | checked |
| [28] | https://manual.raycast.com/ai/custom-providers | checked |
| [29] | https://t3.chat/faq | checked |
| [30] | https://feedback.t3.chat/p/better-model-picker | checked |
| [31] | https://github.com/pingdotgg/t3code/blob/main/docs/user/keybindings.md | not checked |
| [32] | https://support.google.com/gemini/answer/18648722?hl=en&co=GENIE.Platform%3DDesktop | checked |
| [33] | https://support.google.com/gemini/answer/15235603?hl=en | checked |
| [34] | https://developer.apple.com/design/human-interface-guidelines/pop-up-buttons | checked |
| [35] | https://developer.apple.com/design/human-interface-guidelines/menus | checked |
| [36] | https://developer.apple.com/design/human-interface-guidelines/segmented-controls | checked |
| [37] | https://developer.apple.com/design/human-interface-guidelines/sliders | checked |
| [38] | https://m3.material.io/components/menus/guidelines | not checked |
| [39] | https://m3.material.io/components/segmented-buttons/guidelines | not checked |
| [40] | https://m3.material.io/components/sliders/guidelines | not checked |
| [41] | https://code.visualstudio.com/docs/copilot/reference/copilot-vscode-features | not checked |

## Shared Patterns

- **Composer-anchored pop-up button**: Nearly every app places the picker inside or immediately beneath the message composer rather than a top page header [1][2][5][12][15][20][23][30][32].
- **Model + effort unified on the closed trigger**: Closed pickers increasingly display both the active model and current reasoning effort (or Auto tier) together so cost/latency state stays visible [1][2][5][9][25].
- **Discrete 3–5 step effort scales replace binary thinking toggles**: Most apps converge on `Low` / `Medium` / `High` (+ `XHigh` / `Max` or `Instant`) via a nested submenu or stepped slider, hiding effort controls on non-reasoning models [1][5][6][15][22][32].
- **Smart router (`Auto` / `Adaptive` / `Fusion`) at the top of the list**: Leading apps default to automatic model/effort routing—often with cost vs. quality tiers (`Cost`/`Balance`/`Intelligence`, `Lightweight`/`Balanced`/`Flagship`)—to save quota [1][11][15][23][25][32].
- **Two-tier model list (curated short picker + full catalog/manager)**: Multi-provider tools keep the inline picker short via `More models`, visibility toggles (`Manage Language Models`, `Settings > Models`), or starred favorites [5][12][15][20][30].
- **Session-only override vs. persistent default**: Power-user coding apps separate changing the active thread's model/effort (`s` in Claude Code, `Cmd`-click in Zed) from updating the global default [7][20].
- **Sub-agent/worker model overrides inherit by default**: Coding agents let custom subagents or sidekicks inherit parent model/effort by default while allowing per-worker overrides (frontmatter, TOML, JSON, or `Fusion` lead+sidekick pairing) to run cheaper/faster models on parallel work [4][8][13][17][21][24][27].
