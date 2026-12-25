# Live Outcome Benchmarks (Isolated Worktrees + Blind Codex Evaluation)

Unlike `benchmarks/manager-prompts/` (which tests Turn 1 routing plans with no tools), this workspace measures **actual final output quality** across isolated **git worktrees** (Ruddy & Mallard) and fresh **folders** (Movie & Mini-game), evaluated **blind** by a **Codex** worker.

> `worktrees/`, `runs/`, and `sealed/` are git-ignored via `.gitignore`, so running benchmarks never pollutes this repo.

## Layout

- `tasks.json` — **18 real, distinct tasks** (14 Round 1–2 tasks + **4 Round 3 hard Game & Video tasks**):
  - **Coding — Ruddy (`git-worktree`, Codex judges):** `ruddy-manager-tags`, `ruddy-preamble-diff-helper`, `ruddy-diff-stats-helper`
  - **Coding — Mallard (`git-worktree`, Codex judges):** `mallard-release-check`, `mallard-i18n-guard-json`, `mallard-aimock-compare-md`
  - **Document (`git-worktree`, Gemini judges):** `doc-ruddy-release-notes`, `doc-mallard-architecture`
  - **Graph / Diagram (`folder`, Codex judges):** `graph-ruddy-swarm-flow` (SVG + light/dark preview)
  - **Picture / Brand (`folder`, Codex judges):** `pic-ruddy-brand-pack` (banner, state badges, app icon SVGs)
  - **Video / Movie (`folder`, Codex judges):** `movie-ruddy-teaser` (30s teaser), `movie-mallard-explainer` (45s explainer + SRT)
  - **Mini-game (`folder`, Codex judges):** `game-pond-quest` (lily-pad platformer), `game-duck-dash` (endless runner)
  - **Round 3 Hard Game & Video (`tier: "hard"`, `round: 3`, unmounted hidden graders + Codex blind judge):**
    - `game-pond-tactics` — decoupled turn-based grid tactics (`game/src/engine.js` + BFS + knockback/currents + deterministic AI + multi-step undo + solvability `node --test`)
    - `game-flock-commander` — fixed-timestep boids herding + river currents + pressure-plate gates (`game/src/sim.js` verified at 30/60/120Hz)
    - `video-ruddy-motion-reel` — 60s programmatic 60 FPS keyframe motion-graphics film (`film/src/timeline.js` seekable determinism + Web Audio score + bilingual `en.srt`/`zh.srt`)
    - `video-frame-compiler` — offline Python Pillow (`PIL`) 192-frame `640x360` render compiler + pure Python stereo 44.1kHz `audio.wav` synth + A/V-synced `player.html` + `unittest`
- `configs.json` — **12 prompt configs** (`v0-today`, `v1-minimal-you`, `v3-efficiency-nudge`, `v4-partial-ask`, plus Round 3 additions `v5-shipped-you` through `v12-media-and-check`).
- `graders/round3.mjs` — Unmounted hidden graders inspired by [`agentvfs/vfs-bench`](https://github.com/agentvfs/vfs-bench) (never copied into agent workspaces): runs deep determinism/media/SRT probes (using the resolved Pillow `python3`), flags offline `file://` CORS & external-CDN policy violations, and writes `verifier.json` + `reward.txt` (`0.00`–`1.00`).
- `audit.mjs` — Catalog integrity checker and `nop` baseline verifier (confirms untouched workspaces score `0.00` before spending any tokens).
- `setup.mjs` — Creates isolated worktrees/folders (supports `--round <N>`, `--tier <tier>`, `--tasks`, `--configs`) and writes `BENCHMARK_PROMPT.md` inside each one.
- `execute.mjs` — Runs isolated workspaces concurrently (`--timeout-min 15`, `--provider agy|codex|claude`, `--model`, `--seed <int> | --no-shuffle`, `--dry-run`) with **randomized trial order**, **Pillow `python3` preflight + `PATH` pinning**, and **clean-room memory isolation & out-of-repo folder staging ON by default** (`--no-isolation` to disable):
  - **Codex:** per-trial ephemeral `CODEX_HOME` containing only `auth.json` + `--ephemeral --no-read-memories --ignore-user-config --ignore-rules`
  - **Claude Code:** `--safe-mode --no-session-persistence --setting-sources "" --strict-mcp-config --disable-slash-commands` + `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` (switches `--safe-mode` to `--bare` when `ANTHROPIC_API_KEY` is set)
  - **Antigravity (`agy`):** `--new-project --no-server --disable-slash-commands --settings '{"historySize":0}'` (plus empty ephemeral `HOME` + `modelProvider: "gemini"` when `GEMINI_API_KEY` is set)
  - **Folder staging:** stages `type: "folder"` tasks in `/tmp/ruddy-bench-stage/` during execution so no agent can traverse `..` into `ruddy-app`, sibling configs, or `graders/`, then syncs results back to `worktrees/<runId>/<slug>/` and cleans up. Tested by `node --test benchmarks/live/execute.test.mjs`.
- `collect.mjs` — Runs objective checks + unmounted hidden graders, captures diffs/files, shuffles into **blind labels (`A`, `B`, `C`)**, and seals the real mapping in `runs/<runId>/sealed/key.json`.
- `judge-brief.mjs` — Generates the exact blind evaluation brief for a **Codex worker** (never exposes `key.json`).
- `cleanup.mjs` — Safely removes worktrees, prunes git metadata, and optionally deletes branches/run artifacts.

## Workflow

```bash
# 1. Create isolated workspaces for Round 3 hard Game & Video tasks
node benchmarks/live/setup.mjs --run round3 --round 3 --configs v0-today,v1-minimal-you,v3-efficiency-nudge

# 2. Audit catalog + verify untouched NOP baseline scores 0.00
node benchmarks/live/audit.mjs --run round3

# 3. Execute each workspace in Ruddy or via execute.mjs
node benchmarks/live/execute.mjs --run round3 --concurrency 4 --timeout-min 15

# 4. Run objective checks + unmounted hidden graders and package anonymized blind bundles (A, B, C...)
node benchmarks/live/collect.mjs --run round3

# 5. Print the blind brief to hand to a Codex worker for outcome evaluation
node benchmarks/live/judge-brief.mjs --run round3

# 6. Once you've read codex-eval.md, reveal which config was A / B / C:
cat benchmarks/live/runs/round3/sealed/key.json

# 7. Clean up workspaces when done
node benchmarks/live/cleanup.mjs --run round3 --delete-branches
```

## Tips

- Start with **1–2 tasks** first (e.g. `--tasks ruddy-manager-tags,game-pond-quest`) to verify timing and quota before running all 4.
- Every git worktree automatically symlinks the parent repo's `node_modules/` so `tsc` and `node --test` work immediately without reinstalling packages.
- Remember: **blind evaluation ignores how work was distributed** — Codex scores only whether the final result works, looks/reads great, stays clean, and handles edge cases.
