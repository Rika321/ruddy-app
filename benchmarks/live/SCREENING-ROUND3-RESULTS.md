# Round 3 Full Screening Verdict — 60 Live Trials Across 3 Agents (Blind Cross-Judged)

60 isolated clean-room trials (`4 hard Game & Video tasks × 5 prompt configs × 3 agents`, `--seed 202604`, `18m` timeout, out-of-repo staging & clean-room memory isolation enabled, `audit.mjs` verified `0.00` NOP baseline on all 60 workspaces).

- **Agy (`gemini-helium-xhigh`)** — `20/20` exit 0 (`42m22s`), `20/20` hidden grader `100/100`, blind-judged by **Codex** (`239` total steps, offline Chromium `1440×900` + `390×844`): [codex-eval-games.md](runs/round3-screen-agy/codex-eval-games.md) · [codex-eval-videos.md](runs/round3-screen-agy/codex-eval-videos.md)
- **Codex (`gpt-6.3-astra`)** — `20/20` exit 0 (`40m23s`), `20/20` hidden grader `100/100`, blind-judged by **Claude** (`318` total steps, offline Chromium + visual contact sheets): [claude-eval-games.md](runs/round3-screen-codex/claude-eval-games.md) · [claude-eval-videos.md](runs/round3-screen-codex/claude-eval-videos.md)
- **Claude (`opus`)** — `18/20` exit 0 (`2h05m`, 2 timeouts on `game-flock-commander`), `19/20` hidden grader `100/100`, blind-judged by **Codex** (`214` total steps, offline Chromium `1440×900` + `390×844`): [codex-eval-games.md](runs/round3-screen-claude/codex-eval-games.md) · [codex-eval-videos.md](runs/round3-screen-claude/codex-eval-videos.md)

*(Earlier 24-trial Pilot report: [PILOT-ROUND3-RESULTS.md](PILOT-ROUND3-RESULTS.md).)*

---

## Headline Ranking (All 3 Agents Combined · 60 Trials · 12 Cells / Config)

| Rank | Config | Agy (`helium-xhigh`) | Codex | Claude | **3-Agent Mean** | Median | Min | Games Mean | Videos Mean | Task Wins | Timeouts |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **1** | **`v6-media-tags`** | 91.25 *(2nd)* | 88.38 *(T3)* | **95.25** *(1st)* | **91.63** | **92.5** | 83.0 | **92.75** | 90.50 | 2 / 12 | 1 |
| **2** | **`v8-user-check`** | **91.75** *(1st)* | **91.63** *(1st)* | 89.00 *(5th\*)* | **90.79** | 92.0 | 75.0 | 90.25 | **91.33** | **4 / 12** | 1 |
| 3 | `v7-shared-data` | 88.25 *(4th)* | 88.88 *(2nd)* | 94.00 *(3rd)* | **90.38** | 91.0 | 83.0 | 91.42 | 89.33 | 3 / 12 | **0** |
| 4 | `v5-shipped-you` *(control)* | 89.25 *(3rd)* | 88.38 *(T3)* | 93.00 *(4th)* | **90.21** | 90.5 | **84.5** | 91.08 | 89.33 | 2 / 12 | **0** |
| 5 | `v9-working-first` | 78.75 *(5th)* | 88.00 *(5th)* | 94.25 *(2nd)* | **87.00** | 92.3 | 62.0 | 90.33 | 83.67 | 2 / 12 | **0** |

*\*Note on `v8-user-check` on Claude: scored **96, 88, 97** on the 3 non-timeout tasks (`93.67` mean), but hit the 18m timeout on `game-flock-commander` (`75`) while running headless Chrome tests, leaving `410 MiB` of `.tmp/` Chrome profiles (which caused its cleanliness deduction even though its game passed all 4 course replays). Across the 11 non-timeout cells, `v8-user-check` averaged **92.23**.*

---

## Per-Agent Unsealed Breakdown

### Agy (`gemini-helium-xhigh`) — Blind-Judged by Codex

| Config | Pond Tactics | Flock Commander | Motion Reel | Frame Compiler | **Mean** | Avg Time |
|---|---:|---:|---:|---:|---:|---:|
| **`v8-user-check`** | 90 | 93 | **92** | 92 | **91.75** | 371s |
| **`v6-media-tags`** | 91 | 92 | 88 | **94** | **91.25** | 425s |
| `v5-shipped-you` | 93 | 90 | 85 | 89 | 89.25 | 372s |
| `v7-shared-data` | **95** | 83 | 90 | 85 | 88.25 | 360s |
| `v9-working-first` | 71 *(freeze)* | **95** | 62 *(freeze)* | 87 | 78.75 | 348s |

### Codex (`gpt-6.3-astra`) — Blind-Judged by Claude

| Config | Pond Tactics | Flock Commander | Motion Reel | Frame Compiler | **Mean** | Avg Time |
|---|---:|---:|---:|---:|---:|---:|
| **`v8-user-check`** | **96.5** | 91.0 | **86** *(tie)* | 93 | **91.63** | 392s |
| **`v7-shared-data`** | 94.0 | 88.5 | **86** *(tie)* | 87 | **88.88** | 357s |
| `v5-shipped-you` | 84.5 *(duck bug)* | 90.0 | 85 | **94** | 88.38 | 316s |
| `v6-media-tags` | 95.5 | 88.0 | 83 | 87 | 88.38 | 352s |
| `v9-working-first` | 91.5 | **93.5** | 83 | 84 | 88.00 | 341s |

### Claude (`opus`) — Blind-Judged by Codex

| Config | Pond Tactics | Flock Commander | Motion Reel | Frame Compiler | **Mean** | Avg Time |
|---|---:|---:|---:|---:|---:|---:|
| **`v6-media-tags`** | **97** | 93 *(TO)* | 95 | 96 | **95.25** | 808s |
| **`v9-working-first`** | 95 | 96 | 93 | 93 | **94.25** | 756s |
| `v7-shared-data` | 94 | 94 | **96** | 92 | **94.00** | 608s |
| `v5-shipped-you` | 92 | **97** | 92 | 91 | 93.00 | 670s |
| `v8-user-check` | 96 | 75 *(TO + `.tmp/`)* | 88 | **97** | 89.00 | 749s |

---

## Combined 84-Trial Round 3 Summary (`24 Pilot + 60 Full Screening`)

For the 4 configs tested in both Pilot and Full Screening (`18` task-agent cells each):

| Config | Pilot (6 cells) | Full Screening (12 cells) | **All 18 Cells Mean** | Total Wins | Total Timeouts |
|---|---:|---:|---:|---:|---:|
| **`v8-user-check`** | 88.83 | 90.79 | **90.14** | **7 / 18** | 1 |
| **`v7-shared-data`** | 87.67 | 90.38 | **89.47** | 4 / 18 | **0** |
| `v5-shipped-you` *(control)* | 87.67 | 90.21 | **89.36** | 3 / 18 | 1 |
| `v9-working-first` | **90.00** | 87.00 | **88.00** | 3 / 18 | **0** |

*(And `v6-media-tags`, introduced in Full Screening, led the entire 60-trial Screening at **91.63**, beating `v5-shipped-you` by **`+1.42`** overall with **0 extra instruction lines**.)*

---

## Actionable Recommendations for Ruddy

1. **Domain-matched Manager Tags work (`v6-media-tags` = #1 overall, `91.63`, `+1.42` vs `v5`, 0 extra prompt lines):**
   - Simply giving the manager accurate task-domain tags (`plans the work · writes code · designs UI · makes video · makes sound · playtests`) lifted **Agy (`+2.00`)** and **Claude (`+2.25`)** with zero added rules. Keeping Ruddy's presets/Assemble populating domain-specific manager tags is a free, zero-bloat win.
2. **Best 1-line quality rule (`v8-user-check` = #1 on BOTH Agy `91.75` and Codex `91.63`, `4/12` wins, `92.23` ex-timeout):**
   - `"When possible, open and try the result the way the user will, and fix what fails."` clearly prevented visual/runtime bugs (e.g., Codex `v5`'s missing duck sprite, Agy `v9`'s two runtime freezes).
   - **Watch-out caught by the experiment:** on slower runs (`claude`), browser self-testing can eat into tight budgets and leave `.tmp/` browser profiles if killed mid-check. If adopted as a default or preset instruction, tighten it to: *"When possible, try the result the way the user will, fix what fails, and remove any temporary test files."*
3. **Skip `v9-working-first` as a global default:** despite 0 timeouts and winning the 24-trial pilot, it caused two serious runtime freezes on Agy (`71`, `62`) and finished last (`87.00`) in the 60-trial screening.
4. **Best next confirmation test (if you want one more pass):** test **`v6-media-tags` + `v8-user-check` (cleaned)** together vs `v5-shipped-you` and `v6-media-tags` with a 25m cap on Claude to see if domain tags + user-check stack!
