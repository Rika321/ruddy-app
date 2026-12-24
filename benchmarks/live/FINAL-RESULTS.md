# Final Benchmark Verdict — Round 1 + Round 2 (42 Live Workspaces + 234 Routing Trials)

All **14 live tasks** (42 isolated workspaces across Ruddy, Mallard, Documents, Graphs, Pictures, Movies, and Mini-games) are complete and evaluated.

- **Round 1 report (blind Codex judge):** `benchmarks/live/runs/round1/codex-eval.md`
- **Round 2 report (blind Codex judge, 8 tasks):** `benchmarks/live/runs/round2/codex-eval.md`
- **Round 2 report (Gemini judge, 2 Document tasks):** `benchmarks/live/runs/round2/gemini-eval.md`
- **Routing benchmark (234 trials across 4 models):** `benchmarks/manager-prompts/RESULTS.md`

---

## Round 2 Unsealed Results (10 tasks, 30/30 exited `0`, 51/51 checks passed)

| Task | Domain / Angle | `v0-today` | `v1-minimal-you` | `v3-efficiency-nudge` | Winner |
|---|---|---:|---:|---:|---|
| `ruddy-preamble-diff-helper` | Ruddy code (Codex) | 97 | **98** | 92 | **`v1-minimal-you`** |
| `ruddy-diff-stats-helper` | Ruddy code (Codex) | 92 | 93 | **95** | **`v3-efficiency-nudge`** |
| `mallard-i18n-guard-json` | Mallard code (Codex) | 98 | 97 | **99** | **`v3-efficiency-nudge`** |
| `mallard-aimock-compare-md` | Mallard code (Codex) | **98** | 92 | 97 | **`v0-today`** |
| `doc-ruddy-release-notes` | Document (Gemini) | **95** | 93 | 91 | **`v0-today`** |
| `doc-mallard-architecture` | Document (Gemini) | 93 | **95** | 90 | **`v1-minimal-you`** |
| `movie-mallard-explainer` | Movie / Video (Codex) | 90 | **96** | 94 | **`v1-minimal-you`** |
| `game-duck-dash` | Mini-game (Codex) | 84 | **92** | 90 | **`v1-minimal-you`** |
| `graph-ruddy-swarm-flow` | Graph / SVG (Codex) | 78 | 83 | **86** | **`v3-efficiency-nudge`** |
| `pic-ruddy-brand-pack` | Picture / SVG (Codex) | **97** | 94 | 95 | **`v0-today`** |
| **Overall Mean / 100** | | `92.20` | **`93.30`** | `92.90` | **`v1-minimal-you`** |
| **Total / 1000** | | `922` | **`933`** | `929` | **`v1-minimal-you`** |
| **Task Wins** | | `3 / 10` | **`4 / 10`** | `3 / 10` | **`v1-minimal-you`** |

### Round 2 By Category

| Category | `v0-today` | `v1-minimal-you` | `v3-efficiency-nudge` |
|---|---:|---:|---:|
| **Coding** (4 tasks) | **96.3** | 95.0 | 95.8 |
| **Documents** (2 tasks) | **94.0** | **94.0** | 90.5 |
| **Visual / Media** (4 tasks: Movie, Game, Graph, Picture) | 87.3 | **91.3** | **91.3** |

---

## Head-to-Head Across ALL 14 Live Tasks (`round1` + `round2`)

- **`v1-minimal-you` vs. `v0-today`:** **`8 – 6` wins** for `v1-minimal-you`!
- Average across all 14 tasks: `v0-today` `91.36` vs. `v1-minimal-you` `91.21` (with `v1` carrying the single Round 1 timeout on `game-pond-quest`, `75`).
- Excluding that 1 timeout (13 completed pairs): **`v1-minimal-you` `92.46` vs. `v0-today` `91.54` (`+0.92`)**.

---

## Final Recommendation for Ruddy

**Ship `v1-minimal-you` — with the 1-clause overlap-freeze fix caught in `codex-craft`:**

```text
Do the work yourself unless the swarm list gives a part to another agent, or the user names one.
Hand a part off with the command below and a brief that names its files.
When two agents fit for a part, ask the user about that part only.

You (Claude Code, opus): plans the work · writes code · reviews code
```

- **Why `v1-minimal-you` wins:**
  1. **#1 on Round 2 real outcomes** (`93.30` mean, `4/10` wins) and **`8–6` head-to-head** across all 14 live tasks.
  2. **Biggest jump on creative/visual tasks:** **+4.0 points** over `v0-today` on Movie, Game, Graph, and Picture (`91.3` vs `87.3`).
  3. **Minimal Ruddy-side prompt:** **+1 line (~18 tokens)** when manager tags are set; **0 extra lines** when empty.
  4. **Zero restrictions:** manager can both work directly and lead freely.
- **When to keep `v3-efficiency-nudge` in reserve:** It scored **`99.0`** on routing (0 wasted spawns on Haiku/Codex tiny fixes), though on real execution quality it trailed `v1-minimal-you` slightly (`92.90` vs `93.30`) and dropped `-3.5` on Documents.
- **Avoid `v4-delegate-only`:** Worst in every model tested (`77.2` mean, wasted 8 Easy spawns).
