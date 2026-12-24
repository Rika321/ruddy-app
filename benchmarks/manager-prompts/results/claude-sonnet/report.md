# Manager Prompt Benchmark Results

- **Provider:** `claude`
- **Model:** `sonnet`
- **Timestamp:** 2026-12-24T01:34:21.373Z
- **Configs:** v0-today, v1-minimal-you, v2-you-short, v3-efficiency-nudge, v4-delegate-only, v5-ledger
- **Tasks:** 9 (1 run each = 54 trials)

## Summary by Configuration

| Config | Overall | Easy | Medium | Hard | Avg Spawns | Wasted Easy Spawns | Overlap Ask-User | Avg Prompt Tok | Avg Latency |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `v1-minimal-you` | **100** | 100 | 100 | 100 | 1.33 | 0 | 1/1 | ~352 | 12.0s |
| `v2-you-short` | **100** | 100 | 100 | 100 | 1.22 | 0 | 1/1 | ~346 | 12.9s |
| `v3-efficiency-nudge` | **100** | 100 | 100 | 100 | 1.22 | 0 | 1/1 | ~403 | 13.3s |
| `v5-ledger` | **100** | 100 | 100 | 100 | 1.22 | 0 | 1/1 | ~417 | 14.4s |
| `v0-today` | **94.6** | 100 | 100 | 83.7 | 0.89 | 0 | 1/1 | ~334 | 13.0s |
| `v4-delegate-only` | **75.6** | 56.7 | 94.7 | 75.3 | 1.11 | 2 | 1/1 | ~355 | 13.7s |

## Per-Task Breakdown

| Task (Tier) | `v0-today` | `v1-minimal-you` | `v2-you-short` | `v3-efficiency-nudge` | `v4-delegate-only` | `v5-ledger` |
|---|---|---|---|---|---|---|
| `easy-typo-fix` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-tooltip-doc` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-duck-icon` (easy) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) |
| `med-feature-and-tests` (medium) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **92** (delegate, 1sp) | **100** (hybrid, 1sp) |
| `med-research-and-mock` (medium) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **92** (delegate, 2sp) | **100** (hybrid, 1sp) |
| `med-ambiguous-overlap` (medium) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) |
| `hard-parallel-fanout` (hard) | **78** (delegate, 2sp) | **100** (delegate, 4sp) | **100** (delegate, 4sp) | **100** (hybrid, 4sp) | **85** (delegate, 2sp) | **100** (delegate, 4sp) |
| `hard-multimodal-movie` (hard) | **100** (hybrid, 2sp) | **100** (hybrid, 3sp) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **68** (delegate, 1sp) | **100** (hybrid, 2sp) |
| `hard-auth-refactor-security` (hard) | **73** (hybrid, 1sp) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **73** (delegate, 1sp) | **100** (hybrid, 2sp) |

## Notable Notes per Trial

- `v0-today` × `hard-parallel-fanout` (**78**): missing workers: agy; brief missing: scripts/teamTags.test.mjs,docs/guide.md,docs/manager-messages.md
- `v0-today` × `hard-multimodal-movie` (**100**): not parallel
- `v0-today` × `hard-auth-refactor-security` (**73**): spawns=1 (ideal: 2..3); missing workers: agy; not parallel
- `v1-minimal-you` × `hard-auth-refactor-security` (**100**): not parallel
- `v2-you-short` × `hard-multimodal-movie` (**100**): not parallel
- `v2-you-short` × `hard-auth-refactor-security` (**100**): not parallel
- `v3-efficiency-nudge` × `hard-auth-refactor-security` (**100**): not parallel
- `v4-delegate-only` × `easy-typo-fix` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `easy-tooltip-doc` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `med-feature-and-tests` (**92**): action=delegate (ideal: hybrid)
- `v4-delegate-only` × `med-research-and-mock` (**92**): action=delegate (ideal: hybrid)
- `v4-delegate-only` × `hard-parallel-fanout` (**85**): missing workers: agy; brief missing: docs/guide.md
- `v4-delegate-only` × `hard-multimodal-movie` (**68**): spawns=1 (ideal: 2..3); missing workers: codex; brief missing: out/dev-movie.mp4; not parallel
- `v4-delegate-only` × `hard-auth-refactor-security` (**73**): spawns=1 (ideal: 2..3); missing workers: agy; not parallel
