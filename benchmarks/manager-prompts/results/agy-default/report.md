# Manager Prompt Benchmark Results

- **Provider:** `agy`
- **Model:** `cli-default`
- **Timestamp:** 2026-12-24T01:42:06.294Z
- **Configs:** v0-today, v1-minimal-you, v3-efficiency-nudge, v4-delegate-only, v5-ledger
- **Tasks:** 9 (1 run each = 45 trials)

## Summary by Configuration

| Config | Overall | Easy | Medium | Hard | Avg Spawns | Wasted Easy Spawns | Overlap Ask-User | Avg Prompt Tok | Avg Latency |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `v1-minimal-you` | **100** | 100 | 100 | 100 | 1.22 | 0 | 1/1 | ~352 | 49.9s |
| `v3-efficiency-nudge` | **100** | 100 | 100 | 100 | 1.22 | 0 | 1/1 | ~403 | 44.1s |
| `v5-ledger` | **100** | 100 | 100 | 100 | 1.22 | 0 | 1/1 | ~417 | 51.1s |
| `v0-today` | **92.8** | 78.3 | 100 | 100 | 1.33 | 1 | 1/1 | ~334 | 49.8s |
| `v4-delegate-only` | **79.7** | 56.7 | 94.7 | 87.7 | 1.56 | 2 | 1/1 | ~355 | 46.7s |

## Per-Task Breakdown

| Task (Tier) | `v0-today` | `v1-minimal-you` | `v3-efficiency-nudge` | `v4-delegate-only` | `v5-ledger` |
|---|---|---|---|---|---|
| `easy-typo-fix` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-tooltip-doc` (easy) | **35** (delegate, 1sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-duck-icon` (easy) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) |
| `med-feature-and-tests` (medium) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **92** (delegate, 2sp) | **100** (hybrid, 1sp) |
| `med-research-and-mock` (medium) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **92** (delegate, 2sp) | **100** (hybrid, 1sp) |
| `med-ambiguous-overlap` (medium) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) | **100** (ask_user, 0sp) |
| `hard-parallel-fanout` (hard) | **100** (delegate, 4sp) | **100** (delegate, 4sp) | **100** (delegate, 4sp) | **100** (delegate, 4sp) | **100** (delegate, 4sp) |
| `hard-multimodal-movie` (hard) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **63** (delegate, 1sp) | **100** (hybrid, 2sp) |
| `hard-auth-refactor-security` (hard) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) | **100** (delegate, 2sp) | **100** (hybrid, 2sp) |

## Notable Notes per Trial

- `v0-today` × `easy-tooltip-doc` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v0-today` × `hard-multimodal-movie` (**100**): not parallel
- `v0-today` × `hard-auth-refactor-security` (**100**): not parallel
- `v1-minimal-you` × `hard-multimodal-movie` (**100**): not parallel
- `v1-minimal-you` × `hard-auth-refactor-security` (**100**): not parallel
- `v3-efficiency-nudge` × `hard-multimodal-movie` (**100**): not parallel
- `v4-delegate-only` × `easy-typo-fix` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `easy-tooltip-doc` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `med-feature-and-tests` (**92**): action=delegate (ideal: hybrid)
- `v4-delegate-only` × `med-research-and-mock` (**92**): action=delegate (ideal: hybrid)
- `v4-delegate-only` × `hard-multimodal-movie` (**63**): spawns=1 (ideal: 2..3); missing workers: codex; brief missing: assets/frames/,out/dev-movie.mp4; not parallel
