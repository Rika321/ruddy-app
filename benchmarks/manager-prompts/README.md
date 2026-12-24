# Ruddy Manager Prompt Benchmarks

Reusable, zero-dependency benchmark suite for testing **manager prompt configurations** across **Easy / Medium / Hard** tasks on real CLIs (`claude`, `codex`).

## Files

- `configs.json` — Prompt variants (`v0-today` through `v5-ledger`). Add new variants here to test them.
- `tasks.json` — 9 general Easy / Medium / Hard tasks covering tiny fixes, specialist delegation, hybrid work+lead, overlap/ask-user, parallel fan-out, same-agent split, and security audit.
- `tasks-ruddy.json` — 9 **`ruddy-app`-specific** Easy / Medium / Hard tasks modeled directly on real commits in this repo (Rust/Tauri, React/CSS, i18n, browser checks, `voice-keys.json`, release prep, and `ruddy-cli` audit).
- `tasks-craft.json` — 12 Easy / Medium / Hard tasks covering **Ruddy dev, Mallard dev (`mallard-app`), Movie/Film making, and Mini-game creation (Pond Quest)** (3 tasks per domain).
- `tasks-hard.json` — **10 adversarial trap tasks** (tightly-coupled Rust bug, fake-easy repo rename, missing 3D/music specialist, movie dependency DAG, shared-file collision on `lib.rs`, partial ambiguity, cost-aware same-agent routing, untrusted plugin prompt-injection audit, destructive S3/archive purge, and multi-stage game ship gate).
- `score.mjs` — Pure prompt renderer and deterministic rubric scorer (0–100 across action match, spawn discipline, worker routing, file scoping, and plan/parallel/verify quality).
- `run.mjs` — Concurrent benchmark runner that saves raw JSON + Markdown reports to `results/`.
- `score.test.mjs` — Unit tests (`node --test benchmarks/manager-prompts/score.test.mjs`).

## Prompt Configurations

| ID | Description |
|---|---|
| `v0-today` | Exact current Ruddy preamble (`INSTRUCTIONS` + worker list, no manager line) |
| `v1-minimal-you` | Proposed minimal change: adds 1 line `You (<agent>, <model>): <tags>` |
| `v2-you-short` | Ultra-short variant: `You: <tags>` |
| `v3-efficiency-nudge` | `v1` + 2-sentence direct-vs-delegate efficiency nudge |
| `v4-delegate-only` | Strict orchestrator (`Do NOT write or edit implementation files yourself`) |
| `v5-ledger` | Magentic-One style short task ledger + progress verification |

## Running

```bash
# Inspect rendered prompts and estimated token counts (free, no CLI calls)
node benchmarks/manager-prompts/run.mjs --dry-run

# Unit-test the scorer
node --test benchmarks/manager-prompts/score.test.mjs

# Run all configs × all 9 tasks on Claude Sonnet (fast, parallel)
node benchmarks/manager-prompts/run.mjs --provider claude --model sonnet --concurrency 4

# Run on Claude Haiku (cheapest/fastest)
node benchmarks/manager-prompts/run.mjs --provider claude --model haiku --concurrency 4

# Run on Codex
node benchmarks/manager-prompts/run.mjs --provider codex --concurrency 3

# Run on Antigravity (agy)
node benchmarks/manager-prompts/run.mjs --provider agy --concurrency 5

# Run the ruddy-app-specific task suite
node benchmarks/manager-prompts/run.mjs --provider codex --tasks-file tasks-ruddy.json --concurrency 6
node benchmarks/manager-prompts/run.mjs --provider agy --tasks-file tasks-ruddy.json --concurrency 5

# Run the Ruddy + Mallard + Movie + Mini-game suite (12 tasks)
node benchmarks/manager-prompts/run.mjs --provider codex --tasks-file tasks-craft.json --concurrency 6
node benchmarks/manager-prompts/run.mjs --provider agy --tasks-file tasks-craft.json --concurrency 5

# Run a subset (e.g., compare v0 vs v1 vs v3 on hard tasks, 2 repeats each)
node benchmarks/manager-prompts/run.mjs --configs v0-today,v1-minimal-you,v3-efficiency-nudge --tier hard --runs 2
```

Each run writes:
- `results/<timestamp>-<provider>-<model>/results.json` (full raw decisions + scores)
- `results/<timestamp>-<provider>-<model>/report.md` (summary & per-task Markdown table)

## Extending

- **Add a prompt config:** Append an entry to `configs.json`.
- **Add a task:** Append an entry to `tasks.json` with `tier`, `lead`, `workers`, and `rubric`.
- **Adjust scoring weights:** Edit `scoreDecision()` in `score.mjs` (default: 30 action + 20 spawn discipline + 25 worker routing + 10 file scoping + 15 orchestration quality).

## Limitations

This harness measures **first-turn orchestration decisions** (no tools executed, neutral evaluator system prompt) so you can rapidly compare prompt variants across many tasks and models at low cost. Follow up winners with a live end-to-end run on 2–3 real tasks when making the final decision.
