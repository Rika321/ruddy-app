# Live Outcome Benchmarks (Isolated Worktrees + Blind Codex Evaluation)

Unlike `benchmarks/manager-prompts/` (which tests Turn 1 routing plans with no tools), this workspace measures **actual final output quality** across isolated **git worktrees** (Ruddy & Mallard) and fresh **folders** (Movie & Mini-game), evaluated **blind** by a **Codex** worker.

> `worktrees/`, `runs/`, and `sealed/` are git-ignored via `.gitignore`, so running benchmarks never pollutes this repo.

## Layout

- `tasks.json` — **14 real, distinct tasks** covering **all 6 angles**:
  - **Coding — Ruddy (`git-worktree`, Codex judges):** `ruddy-manager-tags`, `ruddy-preamble-diff-helper`, `ruddy-diff-stats-helper`
  - **Coding — Mallard (`git-worktree`, Codex judges):** `mallard-release-check`, `mallard-i18n-guard-json`, `mallard-aimock-compare-md`
  - **Document (`git-worktree`, Gemini judges):** `doc-ruddy-release-notes`, `doc-mallard-architecture`
  - **Graph / Diagram (`folder`, Codex judges):** `graph-ruddy-swarm-flow` (SVG + light/dark preview)
  - **Picture / Brand (`folder`, Codex judges):** `pic-ruddy-brand-pack` (banner, state badges, app icon SVGs)
  - **Video / Movie (`folder`, Codex judges):** `movie-ruddy-teaser` (30s teaser), `movie-mallard-explainer` (45s explainer + SRT)
  - **Mini-game (`folder`, Codex judges):** `game-pond-quest` (lily-pad platformer), `game-duck-dash` (endless runner)
- `configs.json` — 4 prompt configs (`v0-today`, `v1-minimal-you`, `v3-efficiency-nudge`, `v4-partial-ask`).
- `setup.mjs` — Creates isolated worktrees/folders and writes `BENCHMARK_PROMPT.md` inside each one.
- `collect.mjs` — Runs objective checks (`tsc`, tests, JS syntax, frame count), captures diffs/files, shuffles into **blind labels (`A`, `B`, `C`)**, and seals the real mapping in `runs/<runId>/sealed/key.json`.
- `judge-brief.mjs` — Generates the exact blind evaluation brief for a **Codex worker** (never exposes `key.json`).
- `cleanup.mjs` — Safely removes worktrees, prunes git metadata, and optionally deletes branches/run artifacts.

## Workflow

```bash
# 1. Create isolated worktrees/folders for a run
node benchmarks/live/setup.mjs --run round1 --configs v0-today,v1-minimal-you,v3-efficiency-nudge

# 2. Execute each task in its own folder under benchmarks/live/worktrees/round1/
#    (Open each folder as a thread in Ruddy, or run your agent CLI there using BENCHMARK_PROMPT.md.)

# 3. Run objective checks and package anonymized blind bundles (A, B, C...)
node benchmarks/live/collect.mjs --run round1

# 4. Print the blind brief to hand to a Codex worker for outcome evaluation
node benchmarks/live/judge-brief.mjs --run round1

# 5. Once you've read codex-eval.md, reveal which config was A / B / C:
cat benchmarks/live/runs/round1/sealed/key.json

# 6. Clean up worktrees when done
node benchmarks/live/cleanup.mjs --run round1 --delete-branches
```

## Tips

- Start with **1–2 tasks** first (e.g. `--tasks ruddy-manager-tags,game-pond-quest`) to verify timing and quota before running all 4.
- Every git worktree automatically symlinks the parent repo's `node_modules/` so `tsc` and `node --test` work immediately without reinstalling packages.
- Remember: **blind evaluation ignores how work was distributed** — Codex scores only whether the final result works, looks/reads great, stays clean, and handles edge cases.
