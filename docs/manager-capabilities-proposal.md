# Ruddy Manager Capabilities — Today vs. New Proposal

A concise comparison of how Ruddy configures and prompts the **manager** today versus adding **capabilities to the Ruddy manager** with **minimal Ruddy-side prompt** and **no restrictions** (the manager can both work and lead).

---

## Guiding Principles

1. **Both work and lead (no restrictions):** The manager runs on a frontier agent and should never be caged into a hard "delegate-only" box or blocked by conflict rules. Manager capabilities express *strengths and preferences* ("what you lean toward doing yourself"), not bans.
2. **Least Ruddy-side prompt:** No per-tag behavioral scripts or verbose `"Do NOT..."` rulebooks. When manager capabilities are set, Ruddy adds **one terse line** matching the worker list format (`+~8–15 tokens`). When unset, it adds **zero lines**.
3. **One unified capability model:** Manager and workers share the same capability palette (`CAPABILITIES` + custom `Yours` tags), the same `CapIcon` visual language, the same `+` picker, and the same `teamNote` / `TeamShown` change badges.
4. **100% backwards-compatible:** Existing saved teams, presets, and threads with no manager tags behave identically to today.

---

## At a Glance: Today vs. New Proposal

| Dimension | Today | New Proposal |
|---|---|---|
| **Manager capabilities in `Team`** | None. `Team` has `members`, `instructions`, `answers` (`src-tauri/src/team.rs`, `src/lib/types.ts`). | Add optional `tags: string[]` (or `managerTags?: string[]`) on `Team` (defaults to `[]`). |
| **Prompt sent to manager (`preamble`)** | Only lists workers under `The swarm for this turn:`. Manager has no capability line. | Adds **1 line** when manager tags are non-empty: `You (<agent>, <model>): <tags>`. **0 extra lines** when empty. |
| **Default instructions (`INSTRUCTIONS`)** | `"Do the work yourself unless the swarm list gives a part to another agent, or the user names one..."` | **Unchanged** (no new rules or `"Do NOT..."` restrictions). |
| **Same-agent manager workaround** | Users who want to declare what the lead agent is good at (e.g. `agy` leading `claude` + `codex`) have to put `agy` in the *worker* list too. | Put the lead's capabilities directly on the **Ruddy Manager** row; no redundant worker entry needed (and same-agent workers still work when you want a different model/speed). |
| **M2 Picker (`TeamPanel.tsx`)** | `m2-mgr` shows `[Duck] Ruddy [Model chip] [Pinned pills] [count]`. No capability icons or `+`. | `m2-mgr` gets the same capability icon shelf + hover/click remove tooltip + `+` `CapGroups` popover as worker rows (Option A: aligned sub-row; Option B: inline right). |
| **Settings (`WhoDoesWhat.tsx`)** | Lists only the 5 worker agents. Ruddy appears only as the bottom `Ruddy answers requests` toggle. | Adds a **Ruddy (Manager)** row at the top of `Who does what` with the same tag pills, suggestions, and inline `+` `CapGroups` drawer. |
| **Presets (`PRESETS`) & `Assemble`** | Only set worker `members`. `assemble.rs` returns `workers: Vec<Pick>`. | Optionally includes manager `tags` in presets and `Assembled` (still optional; empty leaves manager open). |
| **Message change notes (`teamNote.ts`)** | `ruddy:` prefix tracks only `answers`, `instructions`, and `@scope`. | Reuses existing `ruddy:` prefix for `+ <tag>` / `− <tag>` (e.g. `ruddy:+ writes code`, `ruddy:− plans the work`). |
| **Mid-turn `Apply now` (`CHANGE`)** | Sends updated `The swarm now:` + instructions/answers diff. | Adds `You now: <tags>` only if manager tags changed. |
| **Restriction / guardrails** | None. | **None.** Manager can both work directly and delegate freely. |

---

## How Other Projects Compare

| Project | Manager Model | Trade-off vs. Ruddy Proposal |
|---|---|---|
| **Claude Code Agent Teams** | Hybrid Lead by default; **Delegate Mode** (`Shift+Tab`) blocks lead from editing code to prevent orchestrator drift. | Hard restriction works for huge parallel runs, but adds friction on small/medium edits where doing it directly is faster. Ruddy keeps the lead unrestricted. |
| **Roo Code / Cline (Orchestrator / Boomerang)** | Pure Orchestrator has no direct file-edit tools; decomposes and delegates everything via `new_task`. | Heavy spawn latency for small tasks; requires verbose orchestration prompts. Ruddy lets the manager act directly whenever it's faster. |
| **Microsoft Magentic-One** | Generalist Orchestrator maintains a **Task Ledger** + **Progress Ledger** with structured reflection loops. | High resilience on open-ended research, but heavy prompt & token overhead. Ruddy relies on the frontier model's own planning rather than injecting rigid ledger prompts. |
| **CrewAI (Hierarchical)** | Central manager role validates every worker output before advancing. | Good role clarity, but rigid sequential loops and framework boilerplate. |
| **LangGraph Supervisor / OpenAI Agents SDK** | Explicit router graphs / `Agent.as_tool` / HITL interrupts coded by developers. | Deterministic control for production apps, not a lightweight interactive desktop ADE. |
| **Conductor / Superset / Antigravity Manager** | Parallel worktree/mission-control UIs where the human acts as the manager. | Ruddy uniquely pairs a human-configurable UI *with* an AI manager leading heterogeneous CLIs (`claude`, `codex`, `agy`, `dsh`, `pi`) in one thread. |

**Takeaway for Ruddy:** Unlike frameworks that restrict the manager or inject long orchestration scripts, Ruddy's advantage is **terse signal + model autonomy** — tell the manager its capabilities in one line, and let it both work and lead.

---

## Preamble Comparison (Verbatim)

### Today (`src-tauri/src/team.rs:500-523`)

```text
[From Ruddy, the app this thread runs in. The user's message follows.]
Do the work yourself unless the swarm list gives a part to another agent, or the user names one.
Hand a part off with the command below and a brief that names its files.
When two agents fit, ask the user.

The swarm for this turn:
- claude: Claude Code (opus, xhigh): writes code · explores codebases · refactors
- codex: Codex (gpt-6.3-astra, high): reviews code · fixes bugs · writes tests
- agy: Antigravity (medium): reads long files · searches the web · plans the work · brainstorms

The command, one call each time, with the brief or message in single quotes and nothing else on the line:
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} agents
...
```

> **Pain point today:** When `agy` leads this thread, `agy` had to be enabled as a *worker* just to express what it's good at.

### New Proposal (when manager capabilities are set)

```text
[From Ruddy, the app this thread runs in. The user's message follows.]
Do the work yourself unless the swarm list gives a part to another agent, or the user names one.
Hand a part off with the command below and a brief that names its files.
When two agents fit, ask the user.

You (Antigravity, medium): reads long files · searches the web · plans the work · brainstorms

The swarm for this turn:
- claude: Claude Code (opus, xhigh): writes code · explores codebases · refactors
- codex: Codex (gpt-6.3-astra, high): reviews code · fixes bugs · writes tests

The command, one call each time, with the brief or message in single quotes and nothing else on the line:
'/Applications/ruddy.app/Contents/MacOS/ruddy-cli' swarm {pass} agents
...
```

### New Proposal (when manager capabilities are empty)

**Identical to Today — 0 extra characters.**

### Mid-turn Change (`CHANGE`) Delta

Only when manager capabilities actually changed during a live turn:

```text
[From Ruddy: the user changed your swarm while you work. It is in force now: every hand-off from here on is checked against it.]
You now: plans the work · writes code · reviews code

The swarm now:
- codex: Codex (gpt-6.3-astra, high): writes tests · fixes bugs
...
```

---

## Data Model & Code Touchpoints

### Today vs. Proposed Schema

**Rust (`src-tauri/src/team.rs`)**
```rust
pub struct Team {
    pub members: BTreeMap<String, Member>,
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "is_yes")]
    pub answers: bool,
    // NEW (optional, omitted when empty -> 100% backwards-compatible):
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}
```

**TypeScript (`src/lib/types.ts`)**
```ts
export interface Team {
  members: Record<string, TeamMember>;
  instructions?: string | null;
  answers?: boolean;
  /** What the Ruddy manager itself is strong at / prefers to do directly. Empty = open. */
  tags?: string[];
}
```

### Files to Update (Minimal Footprint)

| File | Today | Proposed Change |
|---|---|---|
| `src-tauri/src/team.rs` | `Team` has no `tags`; `preamble()` writes `The swarm for this turn:`. | Add `tags: Vec<String>` to `Team`, sanitize in `clean()` (same `MOST_TAGS` limit), emit 1 `You: ...` line in `preamble()` and `You now: ...` in `change_words()` when non-empty. |
| `src/lib/types.ts` | `Team` & `TeamShown` cover workers only. | Add optional `tags?: string[]` to `Team` (and optional `ruddy` entry in `TeamShown`). |
| `src/lib/team.ts` | `sameTeam`, `sameWorkers`, `changeCount`, `teamNote`, `tidy`, `PRESETS` inspect `team.members`. | Include `team.tags` in `sameTeam`, `changeCount`, `teamNote` (`ruddy:+ <tag>` / `ruddy:− <tag>`), and optionally `Preset.managerTags`. |
| `src/lib/teamNote.ts` | `change("ruddy", ...)` handles `answers` and `instructions`. | Handle `+ <tag>` / `− <tag>` for `id === "ruddy"` using existing `capIcon` / `capLook`. |
| `src/components/TeamPanel.tsx` | `m2-mgr` renders logo, name, `{manager}` chip/pins, and `{asked.length}/{agents.length}`. | Add manager capability icon shelf + `+` button reusing the exact same `capMenu` / `tipBox` state (`capFor === "ruddy"`). |
| `src/components/WhoDoesWhat.tsx` | Renders one `.who-row` per worker agent. | Add a top `.who-row` for **Ruddy** (always on; tags can be empty without turning Ruddy off). |
| `src-tauri/src/assemble.rs` | Asks manager to pick `workers: Vec<Pick>`. | Optionally allow `manager_tags: Vec<String>` in the schema so Assemble can suggest manager capabilities too. |
| `docs/manager-messages.md` | Documents the current preamble without `You:`. | Document the optional `You: ...` line. |

---

## UI Comparison

### 1. M2 Swarm Picker (`TeamPanel.tsx`)

- **Today:**
  ```text
  [Duck] Ruddy  [Opus 5.5 · High ▾]  [Codex] [Agy]         3/5
  ─────────────────────────────────────────────────────────────
  [●] Claude   [Opus · XHigh ▾]          [code][explore][+]
  [●] Codex    [GPT-6.3 · High ▾]        [review][bug][test][+]
  ```
- **Proposal — Option A (Aligned Sub-row inside `m2-mgr`):**
  ```text
  [Duck] Ruddy  [Opus 5.5 · High ▾]  [Codex] [Agy]         3/5
                Does directly             [plan][code][rev][+]
  ─────────────────────────────────────────────────────────────
  [●] Claude   [Sonnet · Fast ▾]         [code][refactor][+]
  [●] Codex    [GPT-6.3 · High ▾]        [review][bug][test][+]
  ```
  *Pros:* Zero crowding with pinned manager pills; capability icons align straight down the right column with worker rows.
- **Proposal — Option B (Inline single-line `m2-mgr`):**
  ```text
  [Duck] Ruddy  [Opus 5.5 ▾] [Codex…]    [plan][code][rev][+]
  ─────────────────────────────────────────────────────────────
  [●] Claude   [Sonnet · Fast ▾]         [code][refactor][+]
  ```
  *Pros:* Saves ~28px vertically and mirrors worker rows 1-to-1; pinned pills scroll behind the existing horizontal fade.

### 2. Settings → `Who does what` (`WhoDoesWhat.tsx`)

- **Today:** Only worker rows + bottom `Ruddy answers requests` toggle.
- **Proposal:** Top row for **Ruddy (Manager)** with the same colored pill tags, 2 quick suggestions, and `+` expandable `CapGroups` drawer. Removing all tags leaves Ruddy **open** (never switches Ruddy "Off").

---

## Mocked End-to-End Examples

### Example 1 — Hands-on Tech Lead (works + leads)
- **Ruddy (`Claude Code, opus`):** `plans the work · writes code · reviews code`
- **Workers:** `codex` (`writes tests · fixes bugs`), `agy` (`searches the web · writes docs`)
- **Task:** *"Add dark mode toggle to Settings and write tests."*
- **Behavior:** Ruddy plans and edits `src/settings.css` + `Settings.tsx` directly (no spawn overhead), spawns `codex` for `scripts/theme.test.mjs`, reviews the report, and finishes.

### Example 2 — Tiny Fix (0 spawns)
- **Same setup.**
- **Task:** *"Fix typo in Settings button tooltip in `src/App.tsx`."*
- **Behavior:** Unrestricted manager fixes the 1-line typo directly in one turn instead of wasting a worker spawn.

### Example 3 — Research Lead (like this thread)
- **Ruddy (`Antigravity, medium`):** `searches the web · reads long files · plans the work · brainstorms`
- **Workers:** `claude` (`writes code · explores codebases · refactors`), `codex` (`reviews code · fixes bugs · writes tests`)
- **Task:** *"Consult other projects and mock a manager capabilities UI."*
- **Behavior:** Ruddy researches other projects and writes the design doc directly; spawns `claude` for the UI mockup; optionally spawns `codex` for review. No redundant `agy` worker entry needed.

### Example 4 — Same-Agent Lead + Worker Split (Movie maker)
- **Ruddy (`Claude Code, opus`):** `plans the work · writes articles · reviews video`
- **Workers:** `claude` (`sonnet, fast`: `writes code · makes video · makes sound`), `codex` (`full control`: `makes pictures · uses the computer`)
- **Task:** *"Make a 60-second dev movie about Ruddy."*
- **Behavior:** Opus manager writes the script & shot list directly, spawns Codex for frames and fast Sonnet for audio/render in parallel, then reviews the rendered cut itself.

---

## Open Decisions to Confirm

1. **Capability list for Manager:** Use the exact existing 7 groups + `Yours` (simplest, zero new concepts), or add a few lightweight non-restrictive leading tags (e.g. `plans first`, `runs in parallel`, `reviews outputs`)?
2. **Exact 1-line prompt phrasing:**
   - Shortest: `You: plans the work · writes code · reviews code`
   - With model context: `You (Claude Code, opus): plans the work · writes code · reviews code`
3. **M2 Picker layout:** **Option A (Aligned Sub-row)** vs. **Option B (Inline single-line)** — testable in the interactive mockup (`mockups/manager-capabilities/index.html`).
4. **Presets & Assemble:** Should built-in `PRESETS` and the `Assemble` wand also populate manager capabilities, or leave manager capabilities user-controlled unless explicitly assembled?
