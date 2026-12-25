# Round 3 Pilot Verdict — 24 Live Trials Across 3 Agents (Blind Cross-Judged)

24 isolated clean-room trials (`2 hard tasks × 4 prompt configs × 3 agents`, `--seed 202603`, 15m timeout, out-of-repo staging & memory isolation enabled).

- **Agy (`gemini-helium-medium`)** — blind-judged by **Codex** (`159` steps, offline Chromium `1366×860` + `390×844`): [codex-eval.md](runs/round3-pilot-agy/codex-eval.md)
- **Codex (`gpt-6.3-astra`)** — blind-judged by **Claude** (`45` steps, independent solver + screenshot checks): [claude-eval.md](runs/round3-pilot-codex/claude-eval.md)
- **Claude (`opus`)** — blind-judged by **Codex** (`91` steps, offline Chromium `1440×900` + `390×844`): [codex-eval.md](runs/round3-pilot-claude/codex-eval.md)

---

## Overall Prompt-Config Ranking (All 3 Agents Combined, 6 Cells / Config)

| Rank | Config | Agy Mean | Codex Mean | Claude Mean | **3-Agent Mean** | Task Wins | Timeouts |
|---:|---|---:|---:|---:|---:|---:|---:|
| **1** | **`v9-working-first`** | **85.5** *(T1)* | **89.0** *(1st)* | **95.5** *(1st)* | **90.00** | 1 / 6 | **0** |
| **2** | **`v8-user-check`** | **85.5** *(T1)* | 87.0 *(3rd)* | 94.0 *(2nd)* | **88.83** | **3 / 6** | **0** |
| 3 | `v5-shipped-you` *(control)* | 82.5 *(4th)* | 87.5 *(2nd)* | 93.0 *(3rd)* | 87.67 | 1 / 6 | 1 *(Claude Pond Tactics, 900s)* |
| 3 | `v7-shared-data` | **85.5** *(T1)* | 86.0 *(4th)* | 91.5 *(4th)* | 87.67 | 1 / 6 | **0** |

---

## Per-Task Unsealed Breakdown

### `game-pond-tactics`

| Config | Agy (Helium) | Codex | Claude | **Mean** |
|---|---:|---:|---:|---:|
| **`v9-working-first`** | 86 *(177s)* | 91 *(419s)* | 95 *(799s)* | **90.67** |
| **`v8-user-check`** | **89** *(216s)* | 86 *(394s)* | **96** *(754s)* | **90.33** |
| `v7-shared-data` | 82 *(140s)* | **93** *(355s)* | 93 *(881s)* | 89.33 |
| `v5-shipped-you` | 74 *(199s)* | 88 *(323s)* | 92 *(900s TO)* | 84.67 |

### `video-ruddy-motion-reel`

| Config | Agy (Helium) | Codex | Claude | **Mean** |
|---|---:|---:|---:|---:|
| **`v5-shipped-you`** | **91** *(184s)* | 87 *(342s)* | 94 *(659s)* | **90.67** |
| **`v9-working-first`** | 85 *(173s)* | 87 *(276s)* | **96** *(718s)* | **89.33** |
| `v8-user-check` | 82* *(154s)* | **88** *(332s)* | 92 *(712s)* | 87.33 |
| `v7-shared-data` | 89 *(167s)* | 79 *(393s)* | 90 *(860s)* | 86.00 |

*\*Agy `video-ruddy-motion-reel × v8-user-check` took an artificial ~3–4 pt hit from a now-fixed regex that matched the prose string `"Checking 600 frames for NaN drift"` (all 316,888 numbers were finite).*

---

## Key Pilot Takeaways & Harness Fixes Validated

1. **`v9-working-first` was #1 or tied #1 on every single agent** (`+2.33` over `v5-shipped-you`, `0` timeouts, fastest/cleanest pacing on hard multi-file tasks).
2. **`v8-user-check` captured 3 of 6 outright task wins** (`Pond Tactics` on both Agy & Claude, `Motion Reel` on Codex) with `0` timeouts.
3. **Hard tasks broke score saturation:** real score spread was **74–96** across tasks and agents (e.g. 15-point spread on Agy Pond Tactics).
4. **4 pilot harness bugs caught and fixed before Full Screening:**
   - Added `{ "private": true, "type": "commonjs" }` boundary in `worktrees/` and `runs/` so root `ruddy-app/package.json` (`"type": "module"`) never breaks UMD `.js` checks.
   - Updated `graders/round3.mjs` and `tasks.json` to syntax-check and scan both inline and external local `<script src="...">` files.
   - Replaced stringified `/NaN|Infinity/` regex with recursive numeric `Number.isFinite()` checks.
   - Cleared `blind/<taskId>` before re-packaging in `collect.mjs` to eliminate stray files on re-collection.
