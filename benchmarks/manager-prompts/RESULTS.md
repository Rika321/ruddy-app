# Manager Prompt Benchmark — Cross-Agent Results

Results from the **first suite** (`tasks.json`, 9 tasks: 3 Easy / 3 Medium / 3 Hard) across **4 models / 198 trials**:
- `claude/haiku` (54 trials, `results/claude-haiku/`)
- `claude/sonnet` (54 trials, `results/claude-sonnet/`)
- `codex/default` (45 trials, `results/codex-default/`)
- `agy/default` (45 trials, `results/agy-default/`)

## Headline Comparison (0–100 rubric)

| Config | Claude Haiku | Claude Sonnet | Codex | Agy | **4-Model Mean** | Wasted Easy Spawns | Avg Prompt Tok |
|---|---:|---:|---:|---:|---:|---:|---:|
| **`v3-efficiency-nudge`** | **96.1** | **100.0** | **100.0** | **100.0** | **99.0** | **0** | ~403 |
| **`v5-ledger`** | 92.6 | **100.0** | 90.0 | **100.0** | **95.7** | **0** | ~417 |
| **`v1-minimal-you`** | 84.4 | **100.0** | 92.8 | **100.0** | **94.3** | 1 | ~352 |
| **`v0-today`** | 81.1 | 94.6 | 92.8 | 92.8 | **90.3** | 2 | ~334 |
| **`v4-delegate-only`** | 79.3 | 75.6 | 74.1 | 79.7 | **77.2** | **8** | ~355 |

*(Also tested on Claude only: `v2-you-short` scored **93.1** on Haiku and **100.0** on Sonnet at ~346 tok.)*

## Key Takeaways

1. **`v4-delegate-only` (strict Delegate Mode / Boomerang) loses on every single model (77.2 mean).**
   - It wasted spawns on **all 8** Easy direct trials across the 4 models (e.g., spawning a worker for a 1-word typo fix or 2-sentence JSDoc).
   - It also scored worse on Hard multi-modal/hybrid tasks where the manager is faster doing script/coordination directly.
2. **Adding manager capabilities beats `v0-today` on every single model (+4.0 to +15.0 points).**
   - On **Agy**, `v0-today` wasted a spawn on `easy-tooltip-doc` (`35`) because Agy didn't know it had `writes docs`. Adding the 1-line `You (...)` (`v1-minimal-you`) immediately fixed it (`100`).
   - On **Claude Sonnet**, `v1-minimal-you` lifted Hard tasks from `83.7` → `100.0` at just **+18 prompt tokens**.
3. **A tiny 2-sentence efficiency nudge (`v3-efficiency-nudge`) closed the remaining gap (99.0 mean, 0 wasted spawns).**
   - On **Codex**, both `v0-today` and `v1-minimal-you` still delegated a 1-line typo fix (`35`). `v3-efficiency-nudge` fixed it (`100`).
   - On **Claude Haiku**, `v3-efficiency-nudge` jumped from `84.4` → **`96.1`**.
   - It adds **~69 tokens** total vs `v0-today` and **does not restrict the manager** ("both work and lead").
4. **Heavy structured ledgers (`v5-ledger`) gave no win over `v3-efficiency-nudge`** and cost more tokens (~417 vs ~403).

## Second Suite (`tasks-craft.json`, Codex only — 36 trials)

| Config | Overall | Easy | Medium | Hard | Avg Spawns | Wasted Easy | Avg Tok |
|---|---:|---:|---:|---:|---:|---:|---:|
| **`v0-today`** | **89.3** | 100 | 93.5 | 74.5 | 1.42 | 0 | ~357 |
| **`v3-efficiency-nudge`** | **89.3** | 100 | 98 | 70.0 | 1.17 | 0 | ~426 |
| **`v1-minimal-you`** | **84.3** | 100 | 98 | 55.0 | 0.92 | 0 | ~376 |

### Major Product Finding: `You:` Overlap Freeze Bug
Adding `You:` tags exposed a real interaction with Ruddy's `"When two agents fit, ask the user."` rule:
- On `movie-hard-dev-film`, Lead (`claude` opus) had `writes articles · reviews video` and worker `agy` also had `reviews video · writes articles`.
  - `v0-today`: **100** (`hybrid`, 3 spawns)
  - `v1-minimal-you` & `v3-efficiency-nudge`: **10** (`ask_user`, **0 spawns** — froze the entire movie pipeline!)
- On `game-hard-playable-vertical-slice`, `codex` and `agy` both had `playtests`.
  - `v0-today` & `v1-minimal-you`: **10** (`ask_user`, 0 spawns)
  - `v3-efficiency-nudge`: **70** (`ask_user`, 2 spawns — started the clear parts and only asked about playtesting!)

## Why We Built Harder Suites Next

Because frontier models hit `100.0` on `tasks.json`, we added tougher, repo-authentic suites **for review before running**:
- `tasks-ruddy.json` — 9 tasks from real `ruddy-app` commits.
- `tasks-craft.json` — 12 balanced Easy/Medium/Hard tasks across Ruddy, Mallard, Movies, and Mini-games.
- `tasks-hard.json` — 10 adversarial trap tasks (coupled Rust deadlock, fake-easy rename, missing 3D/audio specialist, movie dependency DAG, shared-file collision, partial ambiguity, cost routing, prompt-injection audit, destructive S3 purge, game ship gate).
- `tasks-mixed-swarm.json` — 8 hard mixed **4–5 agent** (`claude` + `codex` + `agy` + `dsh` + `pi`) tasks across Ruddy, Mallard, Movies, and Mini-games (review sheet: `CLAUDE-BENCHMARK-REVIEW.md`).
