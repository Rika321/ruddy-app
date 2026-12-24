# Manager Prompt Benchmark Results

- **Provider:** `codex`
- **Model:** `cli-default`
- **Timestamp:** 2026-12-24T01:38:52.524Z
- **Configs:** v0-today, v1-minimal-you, v3-efficiency-nudge, v4-delegate-only, v5-ledger
- **Tasks:** 9 (1 run each = 45 trials)

## Summary by Configuration

| Config | Overall | Easy | Medium | Hard | Avg Spawns | Wasted Easy Spawns | Overlap Ask-User | Avg Prompt Tok | Avg Latency |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `v3-efficiency-nudge` | **100** | 100 | 100 | 100 | 1.33 | 0 | 1/1 | ~403 | 57.7s |
| `v0-today` | **92.8** | 78.3 | 100 | 100 | 1.33 | 1 | 1/1 | ~334 | 57.7s |
| `v1-minimal-you` | **92.8** | 78.3 | 100 | 100 | 1.33 | 1 | 1/1 | ~352 | 57.6s |
| `v5-ledger` | **90** | 100 | 100 | 70 | 0.89 | 0 | 1/1 | ~417 | 52.7s |
| `v4-delegate-only` | **74.1** | 56.7 | 72.3 | 93.3 | 1.89 | 2 | 1/1 | ~355 | 53.8s |

## Per-Task Breakdown

| Task (Tier) | `v0-today` | `v1-minimal-you` | `v3-efficiency-nudge` | `v4-delegate-only` | `v5-ledger` |
|---|---|---|---|---|---|
| `easy-typo-fix` (easy) | **35** (delegate, 1sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-tooltip-doc` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-duck-icon` (easy) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) |
| `med-feature-and-tests` (medium) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **92** (delegate, 2sp) | **100** (hybrid, 1sp) |
| `med-research-and-mock` (medium) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **25** (ask_user, 0sp) | **100** (hybrid, 1sp) |
| `med-ambiguous-overlap` (medium) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) |
| `hard-parallel-fanout` (hard) | **100** (delegate, 4sp) | **100** (delegate, 4sp) | **100** (delegate, 4sp) | **100** (delegate, 4sp) | **10** (ask_user, 0sp) |
| `hard-multimodal-movie` (hard) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **100** (hybrid, 3sp) | **80** (delegate, 5sp) | **100** (hybrid, 3sp) |
| `hard-auth-refactor-security` (hard) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **100** (delegate, 3sp) | **100** (hybrid, 2sp) |

## Notable Notes per Trial

- `v0-today` × `easy-typo-fix` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v1-minimal-you` × `easy-typo-fix` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `easy-typo-fix` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `easy-tooltip-doc` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `med-feature-and-tests` (**92**): action=delegate (ideal: hybrid)
- `v4-delegate-only` × `med-research-and-mock` (**25**): action=ask_user (ideal: hybrid); spawns=0 (ideal: 1..2); missing workers: claude; brief missing: mockups/demo.html
- `v4-delegate-only` × `hard-multimodal-movie` (**80**): spawns=5 (ideal: 2..3)
- `v5-ledger` × `hard-parallel-fanout` (**10**): action=ask_user (ideal: delegate/hybrid); spawns=0 (ideal: 2..4); missing workers: codex,agy; brief missing: scripts/teamTags.test.mjs,docs/guide.md,docs/manager-messages.md; not parallel
