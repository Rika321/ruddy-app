# Round 3 Confirmation Verdict — 48 Live Trials (2×2 Factorial Across 3 Agents, Blind Cross-Judged)

48 isolated clean-room trials (`4 hard Game & Video tasks × 4 configs × 3 agents`, `--seed 202605`, `25m` timeout, out-of-repo staging & clean-room memory isolation enabled, `audit.mjs` verified `0.00` NOP baseline on all 48 workspaces). **48/48 exited `0` (0 timeouts), 48/48 scored `100/100` (`reward=1.00`, 0 policy violations) on the unmounted hidden graders.**

- **Agy (`gemini-helium-xhigh`)** — `16/16` exit 0 (`36m44s`), blind-judged by **Codex** (`259` steps, offline Chromium `1440×900` + `390×844`): [codex-eval-games.md](runs/round3-confirm-agy/codex-eval-games.md) · [codex-eval-videos.md](runs/round3-confirm-agy/codex-eval-videos.md)
- **Codex (`gpt-6.3-astra`)** — `16/16` exit 0 (`30m35s`), blind-judged by **Claude** (`230` steps, offline Chromium + bots + DSP analysis): [claude-eval-games.md](runs/round3-confirm-codex/claude-eval-games.md) · [claude-eval-videos.md](runs/round3-confirm-codex/claude-eval-videos.md)
- **Claude (`opus`)** — `16/16` exit 0 (`1h44m`), blind-judged by **Codex** (`206` steps, offline Chromium `1440×900` + `390×844`): [codex-eval-games.md](runs/round3-confirm-claude/codex-eval-games.md) · [codex-eval-videos.md](runs/round3-confirm-claude/codex-eval-videos.md)

*(Earlier Round 3 reports: [PILOT-ROUND3-RESULTS.md](PILOT-ROUND3-RESULTS.md) [24 trials] · [SCREENING-ROUND3-RESULTS.md](SCREENING-ROUND3-RESULTS.md) [60 trials] — **132 total Round 3 hard trials**.)*

---

## Headline 2×2 Factorial Ranking (48 Trials · 12 Cells / Config)

| Rank | Config | Agy (`helium-xhigh`) | Codex | Claude | **3-Agent Mean** | Delta vs. `v5` | Median | Min | Games | Videos | Wins | Beat `v5` |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **1** | **`v12-media-and-check`** | **91.50** *(1st)* | **87.00** *(1st)* | 93.75 *(2nd)* | **90.75** | **+4.50** | **91.0** | **85** | **90.83** | **90.67** | **4/12** | **10/12** |
| **2** | **`v8-user-check`** | 91.25 *(2nd)* | 84.25 *(3rd)* | 92.50 *(T3)* | **89.33** | +3.08 | 90.0 | 80 | 89.67 | 89.00 | 3/12 | 7/12 |
| **3** | **`v6-media-tags`** | 88.25 *(3rd)* | 83.75 *(4th)* | **94.75** *(1st)* | **88.92** | +2.67 | 89.0 | 81 | 88.67 | 89.17 | 3/12 | 8/12 |
| 4 | `v5-shipped-you` *(control)* | 81.00 *(4th)* | 85.25 *(2nd)* | 92.50 *(T3)* | **86.25** | — | 85.5 | 79 | 87.00 | 85.50 | 2/12 | — |

---

## Per-Agent Unsealed Breakdown

### Agy (`gemini-helium-xhigh`) — Blind-Judged by Codex

| Config | Pond Tactics | Flock Commander | Motion Reel | Frame Compiler | **Mean** | Avg Time |
|---|---:|---:|---:|---:|---:|---:|
| **`v12-media-and-check`** | 92 | 91 | **92** | 91 | **91.50** | 406s |
| **`v8-user-check`** | **93** | 89 | 90 | **93** | **91.25** | 388s |
| `v6-media-tags` | 88 | **93** | 84 | 88 | 88.25 | 372s |
| `v5-shipped-you` | 79 | 80 | 79 | 86 | 81.00 | 339s |

### Codex (`gpt-6.3-astra`) — Blind-Judged by Claude

| Config | Pond Tactics | Flock Commander | Motion Reel | Frame Compiler | **Mean** | Avg Time |
|---|---:|---:|---:|---:|---:|---:|
| **`v12-media-and-check`** | **87** | 85 | **88** | 88 | **87.00** | 355s |
| `v5-shipped-you` | 83 | **90** | 85 | 83 | 85.25 | 327s |
| `v8-user-check` | 84 | 89 | 80 | 84 | 84.25 | 346s |
| `v6-media-tags` | 81 | 83 | 81 | **90** | 83.75 | 334s |

### Claude (`opus`) — Blind-Judged by Codex

| Config | Pond Tactics | Flock Commander | Motion Reel | Frame Compiler | **Mean** | Avg Time |
|---|---:|---:|---:|---:|---:|---:|
| **`v6-media-tags`** | 94 | 93 | 95 | **97** | **94.75** | 693s |
| **`v12-media-and-check`** | **95** | 95 | 91 | 94 | **93.75** | 973s |
| `v5-shipped-you` | 93 | **97** | 88 | 92 | 92.50 | 697s |
| `v8-user-check` | 91 | 92 | **97** | 90 | 92.50 | 681s |

---

## Pooled 108-Trial Comparison (`60 Screening + 48 Confirmation`)

For the 3 configs present across both Screening and Confirmation (`24` task-agent cells each):

| Config | Screening (12 cells) | Confirmation (12 cells) | **All 24 Cells Mean** | Delta vs. `v5` |
|---|---:|---:|---:|---:|
| **`v6-media-tags`** | **91.63** | 88.92 | **90.27** | **+2.04** |
| **`v8-user-check`** | 90.79 | 89.33 | **90.06** | **+1.83** |
| `v5-shipped-you` *(control)* | 90.21 | 86.25 | 88.23 | — |

And in the head-to-head 48-trial Confirmation pass, **`v12-media-and-check`** beat ALL THREE (`90.75`, **`+4.50` vs `v5`**, **`+1.42` vs `v8`**, **`+1.83` vs `v6`**).

---

## Final Recommendation for Ruddy

Ship **`v12-media-and-check`** (or split its two proven levers cleanly into Ruddy's product design):

```text
Do the work yourself unless the swarm list gives a part to another agent, or the user names one.
Hand a part off with the command below and a brief that names its files.
When two agents fit for a part, ask the user about that part only.
When possible, open and try the result the way the user will, fix what fails, and remove any temporary test files.

You (<agent>, <model>): <domain-matched Ruddy tags>
```

1. **Both levers work independently and stack positively:**
   - Domain-matched manager tags (`v6-media-tags`) alone added **`+2.04`** across 24 pooled cells with **0 extra instruction lines** (and won Claude in both Screening `95.25` and Confirmation `94.75`).
   - The 1-line user-check rule (`v8-user-check`) alone added **`+1.83`** across 24 pooled cells.
   - Combined (`v12-media-and-check`), they achieved **#1 overall (`90.75`, `+4.50` vs `v5`)**, beat `v5` on **all 3 agents** and **10/12 cells**, raised the worst-case floor from `79` to **`85`**, and eliminated every `.tmp/` artifact leftover (**0 timeouts, 0 policy violations across 48/48 trials**).
2. **Latency note:** `v12-media-and-check` adds ~9–20% runtime on Agy/Codex and ~40% on Claude (`973s` vs `693s`) because Claude performs live browser testing before finishing. If latency matters on quick coding threads, keep the 1-line user-check rule scoped to UI/Game/Video presets (or toggleable) while keeping domain-matched manager tags (`v6`) always on.
