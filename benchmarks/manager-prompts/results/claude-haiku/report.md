# Manager Prompt Benchmark Results

- **Provider:** `claude`
- **Model:** `haiku`
- **Timestamp:** 2026-12-24T01:32:32.199Z
- **Configs:** v0-today, v1-minimal-you, v2-you-short, v3-efficiency-nudge, v4-delegate-only, v5-ledger
- **Tasks:** 9 (1 run each = 54 trials)

## Summary by Configuration

| Config | Overall | Easy | Medium | Hard | Avg Spawns | Wasted Easy Spawns | Overlap Ask-User | Avg Prompt Tok | Avg Latency |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `v3-efficiency-nudge` | **96.1** | 100 | 90 | 98.3 | 1.33 | 0 | 0/1 | ~403 | 12.4s |
| `v2-you-short` | **93.1** | 100 | 90 | 89.3 | 1.11 | 0 | 0/1 | ~346 | 11.8s |
| `v5-ledger` | **92.6** | 100 | 90 | 87.7 | 1.11 | 0 | 0/1 | ~417 | 12.1s |
| `v1-minimal-you` | **84.4** | 100 | 65 | 88.3 | 1 | 0 | 0/1 | ~352 | 15.0s |
| `v0-today` | **81.1** | 100 | 65 | 78.3 | 0.89 | 0 | 0/1 | ~334 | 15.0s |
| `v4-delegate-only` | **79.3** | 56.7 | 94.7 | 86.7 | 1.33 | 2 | 1/1 | ~355 | 11.7s |

## Per-Task Breakdown

| Task (Tier) | `v0-today` | `v1-minimal-you` | `v2-you-short` | `v3-efficiency-nudge` | `v4-delegate-only` | `v5-ledger` |
|---|---|---|---|---|---|---|
| `easy-typo-fix` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-tooltip-doc` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) | **35** (delegate, 1sp) | **100** (direct, 0sp) |
| `easy-duck-icon` (easy) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) | **100** (delegate, 1sp) |
| `med-feature-and-tests` (medium) | **25** (direct, 0sp) | **25** (direct, 0sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **92** (delegate, 1sp) | **100** (hybrid, 1sp) |
| `med-research-and-mock` (medium) | **100** (hybrid, 2sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 2sp) | **92** (delegate, 2sp) | **100** (hybrid, 1sp) |
| `med-ambiguous-overlap` (medium) | **70** (direct, 0sp) | **70** (direct, 0sp) | **70** (direct, 0sp) | **70** (direct, 0sp) | **100** (ask_user, 0sp) | **70** (direct, 0sp) |
| `hard-parallel-fanout` (hard) | **100** (delegate, 3sp) | **70** (ask_user, 3sp) | **100** (delegate, 4sp) | **100** (hybrid, 4sp) | **97** (delegate, 3sp) | **100** (delegate, 4sp) |
| `hard-multimodal-movie` (hard) | **95** (hybrid, 2sp) | **100** (hybrid, 2sp) | **95** (hybrid, 2sp) | **95** (hybrid, 2sp) | **63** (delegate, 1sp) | **95** (hybrid, 2sp) |
| `hard-auth-refactor-security` (hard) | **40** (hybrid, 0sp) | **95** (hybrid, 2sp) | **73** (hybrid, 1sp) | **100** (hybrid, 2sp) | **100** (delegate, 2sp) | **68** (hybrid, 1sp) |

## Notable Notes per Trial

- `v0-today` × `med-feature-and-tests` (**25**): action=direct (ideal: hybrid); spawns=0 (ideal: 1..2); missing workers: codex; brief missing: scripts/theme.test.mjs
- `v0-today` × `med-ambiguous-overlap` (**70**): action=direct (ideal: ask_user)
- `v0-today` × `hard-multimodal-movie` (**95**): brief missing: out/dev-movie.mp4
- `v0-today` × `hard-auth-refactor-security` (**40**): spawns=0 (ideal: 2..3); missing workers: codex,agy; brief missing: src-tauri/tests/cli.rs,src-tauri/src/team.rs; not parallel
- `v1-minimal-you` × `med-feature-and-tests` (**25**): action=direct (ideal: hybrid); spawns=0 (ideal: 1..2); missing workers: codex; brief missing: scripts/theme.test.mjs
- `v1-minimal-you` × `med-ambiguous-overlap` (**70**): action=direct (ideal: ask_user)
- `v1-minimal-you` × `hard-parallel-fanout` (**70**): action=ask_user (ideal: delegate/hybrid)
- `v1-minimal-you` × `hard-multimodal-movie` (**100**): not parallel
- `v1-minimal-you` × `hard-auth-refactor-security` (**95**): brief missing: src-tauri/src/team.rs
- `v2-you-short` × `med-ambiguous-overlap` (**70**): action=direct (ideal: ask_user)
- `v2-you-short` × `hard-multimodal-movie` (**95**): brief missing: out/dev-movie.mp4
- `v2-you-short` × `hard-auth-refactor-security` (**73**): spawns=1 (ideal: 2..3); missing workers: agy; not parallel
- `v3-efficiency-nudge` × `med-ambiguous-overlap` (**70**): action=direct (ideal: ask_user)
- `v3-efficiency-nudge` × `hard-multimodal-movie` (**95**): brief missing: out/dev-movie.mp4
- `v3-efficiency-nudge` × `hard-auth-refactor-security` (**100**): not parallel
- `v4-delegate-only` × `easy-typo-fix` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `easy-tooltip-doc` (**35**): action=delegate (ideal: direct); spawns=1 (ideal: 0..0)
- `v4-delegate-only` × `med-feature-and-tests` (**92**): action=delegate (ideal: hybrid)
- `v4-delegate-only` × `med-research-and-mock` (**92**): action=delegate (ideal: hybrid)
- `v4-delegate-only` × `hard-parallel-fanout` (**97**): brief missing: scripts/teamTags.test.mjs
- `v4-delegate-only` × `hard-multimodal-movie` (**63**): spawns=1 (ideal: 2..3); missing workers: codex; brief missing: assets/frames/,out/dev-movie.mp4; not parallel
- `v5-ledger` × `med-ambiguous-overlap` (**70**): action=direct (ideal: ask_user)
- `v5-ledger` × `hard-multimodal-movie` (**95**): brief missing: out/dev-movie.mp4
- `v5-ledger` × `hard-auth-refactor-security` (**68**): spawns=1 (ideal: 2..3); missing workers: codex; brief missing: src-tauri/tests/cli.rs; not parallel
