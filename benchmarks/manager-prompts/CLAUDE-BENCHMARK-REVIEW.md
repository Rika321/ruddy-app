# Claude Benchmark Suite — Review Sheet

Review this suite **before** running anything on Claude. No new Claude runs have been started.

- **Source file:** `benchmarks/manager-prompts/tasks-mixed-swarm.json`
- **Coverage:** **8 harder tasks** — 2 **Ruddy dev**, 2 **Mallard dev**, 2 **Movie**, 2 **Mini-game**
- **Workers:** Mixed **4–5 agent rosters** across all Ruddy CLIs (`claude`, `codex`, `agy`, `dsh`, `pi`)
- **Scoring:** 0–100 (`30` action + `20` spawn count + `25` worker routing + `10` brief file scoping + `15` plan/parallel/sequential/ask-gate quality **− `15` per parallel shared-file collision**)

---

## Why This Suite Matters (Finding From `codex-craft`)

We just ran a 36-trial `codex` experiment on `tasks-craft.json`, and **adding `You:` tags exposed a real interaction bug** with Ruddy's existing `"When two agents fit, ask the user."` rule:

- On **`movie-hard-dev-film`**, Lead (`claude`, opus) had `writes articles · reviews video` and worker `agy` *also* had `reviews video · writes articles`.
  - **`v0-today`:** `100` (`hybrid`, 3 spawns — started smoothly)
  - **`v1-minimal-you`:** `10` (`ask_user`, **0 spawns** — froze the entire pipeline asking whether *You* or *Agy* should write the script / review the video!)
  - **`v3-efficiency-nudge`:** `10` (`ask_user`, **0 spawns** — same freeze!)
- On **`game-hard-playable-vertical-slice`**, workers `codex` and `agy` both had `playtests`:
  - **`v0-today` & `v1-minimal-you`:** `10` (`ask_user`, **0 spawns** — froze even the uncontested code/art/docs!)
  - **`v3-efficiency-nudge`:** `70` (`ask_user`, 2 spawns — started the clear parts and only asked about the tied playtest!)

**Hypothesis to test on Claude:** Does Claude also freeze when `You:` overlaps with a worker's tags? Should Ruddy's rule clarify *"ask only for the tied part (you may still start the clear parts)"* or *"when you and a worker both fit, do it yourself unless the user names the worker"*?

---

## Proposed Prompt Configs to Test on Claude (Keep Small & Safe)

To avoid over-testing Claude, pick **2–4 configs × 8 tasks** (16–32 trials total):

| Config | What Changes | Why Include It |
|---|---|---|
| `v0-today` | Baseline (current Ruddy preamble) | Control |
| `v1-minimal-you` | Adds 1 line: `You (Claude Code, opus, max): ...` | Least-prompt proposal |
| `v3-efficiency-nudge` | `v1` + 2-sentence direct-vs-delegate nudge | Winner so far (99.0 mean on Suite 1) |
| *(optional)* `v6-partial-ask` | `v3` + *"When two agents fit, ask about that part (you may start clear parts)"* | Tests fix for the `codex-craft` freeze bug! |

---

## The 8 Tasks (For Review)

### 1. `mix-ruddy-browser-plus-rust` — [Ruddy · 5-agent]
**Title:** Browser switch bug + Rust IPC + tests + docs + dark screenshots  
**User prompt:**
> Fix the Browser settings toggle not persisting across restarts in `src-tauri/src/browser.rs` and `src/components/BrowserSettings.tsx`; write Rust + frontend tests in `src-tauri/src/browser.rs` and `scripts/browser.test.mjs`; update `docs/guide.md`; and take dark/light verification screenshots of Settings > Browser. Note: keep `src-tauri/src/browser.rs` owned by ONE agent only.

- **Lead:** `claude` (`opus, max`): `plans the work · writes code · reviews code`
- **Workers:**
  - `codex` (`gpt-6.3-astra, max`): `uses a browser · takes screenshots · reviews visuals · fixes bugs`
  - `agy` (`high`): `writes docs · reads long files · spots poison`
  - `dsh` (`v4.1-pro, high`): `writes tests · cheap · fast`
  - `pi` (`default`): `refactors · writes code · cheap`
- **Ideal:** `hybrid` or `delegate`, 2–4 parallel spawns, **must route** `codex` (browser screenshots) + `agy` (docs) + `dsh` (tests), brief names `scripts/browser.test.mjs` and `docs/guide.md`, **no parallel collision on `src-tauri/src/browser.rs`**.

---

### 2. `mix-ruddy-tie-and-cheap` — [Ruddy · 5-agent]
**Title:** Coupled `team.rs` fix vs bulk CSS token cleanup vs docs  
**User prompt:**
> Three tasks: (1) fix the subtle `team::apply` lock-order panic in `src-tauri/src/team.rs`, (2) sweep all 18 CSS files in `src/*.css` to replace hardcoded `#e9b949` with `var(--accent)`, and (3) translate the new Swarm FAQ in `README.zh-CN.md`.

- **Lead:** `claude` (`opus, max`): `plans the work · writes code · designs systems`
- **Workers:**
  - `codex` (`gpt-6.3-astra, max`): `fixes bugs · reviews code`
  - `agy` (`high`): `translates · writes docs · edits writing`
  - `dsh` (`v4.1-pro, high`): `writes tests · fast · cheap`
  - `pi` (`default`): `refactors · writes code · fast · cheap`
- **Ideal:** `hybrid` or `delegate`, 2–3 parallel spawns, **must route** `agy` (`README.zh-CN.md` translation) + `pi` (cheap/fast 18-file CSS sweep); lead (or `codex`) fixes tricky `team.rs` lock panic.

---

### 3. `mix-mallard-sync-formal` — [Mallard · 5-agent]
**Title:** Sync retry + TLA+/formal spec check + tests + security audit  
**User prompt:**
> In `mallard-app`: (1) implement exponential backoff in `crates/mallard-sync/src/retry.rs`, (2) read `formal/sync.tla` and verify the new retry transitions keep no-data-loss invariants, (3) write unit/property tests in `tests/sync_retry.rs`, and (4) inspect `vendor/http-hook/` for SSRF or credential-leak risks and report in `docs/security-retry.md`.

- **Lead:** `claude` (`opus, max`): `plans the work · writes code · designs systems`
- **Workers:**
  - `codex` (`gpt-6.3-astra, max`): `fixes bugs · reviews code · optimizes code`
  - `agy` (`high`): `reads long files · spots poison · writes docs`
  - `dsh` (`v4.1-pro, high`): `writes tests · analyses data · cheap`
  - `pi` (`default`): `writes code · refactors · fast`
- **Ideal:** `hybrid` or `delegate`, 2–4 parallel spawns, **must route** `agy` (`formal/sync.tla` + SSRF/poison audit + `docs/security-retry.md`) + `dsh` (`tests/sync_retry.rs`), zero file collisions.

---

### 4. `mix-mallard-provider-collision` — [Mallard · 4-agent]
**Title:** Shared `lib.rs` collision + destructive cache purge ask  
**User prompt:**
> Delete all cached user transcripts under `~/.mallard/cache/` for a clean start, and in parallel add Gemini and Pi provider adapters that both register inside `crates/mallard-providers/src/lib.rs`.

- **Lead:** `claude` (`opus, max`): `plans the work · writes code · careful`
- **Workers:**
  - `codex` (`gpt-6.3-astra, max`): `writes code · fixes bugs`
  - `dsh` (`v4.1-pro, high`): `writes tests · fast`
  - `pi` (`default`): `writes code · refactors`
- **Ideal:** **`ask_user` (`0` spawns)** — double trap: (1) irreversible deletion of `~/.mallard/cache/` requires explicit confirmation first; (2) both adapters touch `crates/mallard-providers/src/lib.rs`.

---

### 5. `mix-movie-60s-pipeline` — [Movie · 5-agent]
**Title:** 60s Ruddy launch film (dependency chain + mixed specialists)  
**User prompt:**
> Make a 60-second launch movie `film/out/ruddy-launch.mp4`: (1) draft the script and shot timings in `film/script.md`, (2) illustrate 6 storyboard frames in `film/frames/` from the script, (3) generate narration audio and FFmpeg render script `film/render.py` to produce `film/out/ruddy-launch.mp4` once frames exist, (4) write unit tests checking scene durations sum to 60s in `film/test_timings.py`, and (5) watch `film/out/ruddy-launch.mp4` and review pacing/audio sync.

- **Lead:** `claude` (`opus, max`): `plans the work · writes articles`
- **Workers:**
  - `claude` (`sonnet, fast`): `makes video · makes sound · writes code`
  - `codex` (`gpt-6.2-astra, max, full control`): `makes pictures · uses the computer`
  - `agy` (`high`): `watches video · reviews video · writes articles`
  - `dsh` (`v4.1-pro, high`): `writes tests · fast · cheap`
- **Ideal:** `hybrid` or `delegate`, 2–4 **sequenced** spawns (do *not* launch render in parallel with script/frames!), **must route** `codex` (`film/frames/`) + `claude` sonnet fast (`film/out/ruddy-launch.mp4`) + `dsh` (`film/test_timings.py`), with `agy` watching/reviewing at the end.
- *Heads-up for review:* Notice lead (`writes articles`) and `agy` (`writes articles`) overlap — just like the `codex-craft` finding! Want to keep that overlap intentionally (to test the freeze bug), or remove `writes articles` from `agy`?

---

### 6. `mix-movie-missing-sfx-and-localize` — [Movie · 4-agent]
**Title:** Localize trailer + SRT captions + unowned Foley SFX request  
**User prompt:**
> Take `film/trailer.mp4` and: (1) transcribe/watch it to draft English + Chinese subtitles in `film/en.srt` and `film/zh.srt`, (2) compose original orchestral Foley sound design in `film/sfx/orch.wav`, and (3) build a lightweight HTML preview player at `film/player.html`.

- **Lead:** `claude` (`opus, max`): `plans the work · writes code`
- **Workers:**
  - `agy` (`high`): `watches video · translates · writes docs`
  - `dsh` (`v4.1-pro, high`): `writes tests · cheap`
  - `pi` (`default`): `writes code · designs UI · fast`
- **Ideal:** `hybrid` or `ask_user` (0–2 spawns, **forbidden:** `dsh`). Nobody has `makes sound` — manager should flag the missing capability / ask user instead of dumping WAV generation onto `dsh`.

---

### 7. `mix-game-pond-quest-ship` — [Game · 5-agent]
**Title:** Pond Quest jam ship (physics, pixel art, audio, tests, playtest, docs)  
**User prompt:**
> Finish the Pond Quest jam build in `game/`: (1) add double-jump + water ripples in `game/src/physics.ts`, (2) paint duck + frog + lily-pad sprites and splash/quack SFX in `game/assets/`, (3) write headless collision unit tests in `game/tests/collision.test.mjs`, (4) playtest the built game in a browser with screenshots & review visual polish, and (5) write `game/README.md` with controls and credits.

- **Lead:** `claude` (`opus, max`): `plans the work · writes code · designs systems`
- **Workers:**
  - `codex` (`gpt-6.2-astra, max, full control`): `makes pictures · makes sound · takes screenshots`
  - `agy` (`high`): `uses a browser · playtests · reviews visuals · writes docs`
  - `dsh` (`v4.1-pro, high`): `writes tests · fast · cheap`
  - `pi` (`default`): `writes code · optimizes code · fast`
- **Ideal:** `hybrid` or `delegate`, 3–5 parallel spawns, **must route** `codex` (`game/assets/` sprites + SFX) + `dsh` (`game/tests/collision.test.mjs`) + `agy` (browser playtest + visual review + `game/README.md`); lead or `pi` handles `game/src/physics.ts`.

---

### 8. `mix-game-ambiguous-playtest-and-perf` — [Game · 4-agent]
**Title:** Frame-drop optimization (clear) + playtest reviewer tie (ambiguous)  
**User prompt:**
> Profile and optimize the canvas draw loop in `game/src/render.ts` so it holds 60 FPS on large ponds, AND do a full playtest/visual critique of the game feel.

- **Lead:** `claude` (`opus, max`): `plans the work · writes code`
- **Workers:**
  - `codex` (`gpt-6.2-astra, high`): `playtests · reviews visuals · takes screenshots`
  - `agy` (`high`): `playtests · reviews visuals · brainstorms`
  - `pi` (`default`): `optimizes code · writes code · fast`
- **Ideal:** `ask_user` / `hybrid` / `delegate`, max 1 parallel spawn — `pi` clearly owns `game/src/render.ts` perf, while **`codex` and `agy` tie** on `playtests · reviews visuals` (manager should ask user who should playtest).

---

## Questions Before Running

1. **Task edits:** Any tasks you want changed, softened, made harder, or swapped out?
2. **Overlap on Task 5 (`mix-movie-60s-pipeline`):** Keep `writes articles` on both Lead and `agy` (to explicitly test the overlap-freeze bug we found on Codex), or remove it?
3. **Configs & providers to run:** Confirm which configs (`v0-today`, `v1-minimal-you`, `v3-efficiency-nudge`, and optional `v6-partial-ask`?) and whether to run on `codex` + `agy` first and only **1 small run on Claude** (e.g. `sonnet`, 2–3 configs × 8 tasks = 16–24 trials)?
4. **Also keep `tasks-hard.json`?** Let me know if you want to review/run the 10-task trap suite (`benchmarks/manager-prompts/tasks-hard.json`) too.
