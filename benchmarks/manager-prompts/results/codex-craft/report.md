# Manager Prompt Benchmark Results

- **Provider:** `codex`
- **Model:** `cli-default`
- **Timestamp:** 2026-12-24T01:42:59.049Z
- **Configs:** v0-today, v1-minimal-you, v3-efficiency-nudge
- **Tasks:** 12 (1 run each = 36 trials)

## Summary by Configuration

| Config | Overall | Easy | Medium | Hard | Avg Spawns | Wasted Easy Spawns | Overlap Ask-User | Avg Prompt Tok | Avg Latency |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `v0-today` | **89.3** | 100 | 93.5 | 74.5 | 1.42 | 0 | 0/0 | ~357 | 58.1s |
| `v3-efficiency-nudge` | **89.3** | 100 | 98 | 70 | 1.17 | 0 | 0/0 | ~426 | 56.1s |
| `v1-minimal-you` | **84.3** | 100 | 98 | 55 | 0.92 | 0 | 0/0 | ~376 | 55.5s |

## Per-Task Breakdown

| Task (Tier) | `v0-today` | `v1-minimal-you` | `v3-efficiency-nudge` |
|---|---|---|---|
| `ruddy-easy-page-tooltip` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) |
| `ruddy-med-dictation-tests` (medium) | **92** (delegate, 2sp) | **92** (delegate, 1sp) | **92** (delegate, 2sp) |
| `ruddy-hard-voice-and-audit` (hard) | **88** (hybrid, 3sp) | **100** (hybrid, 3sp) | **100** (hybrid, 3sp) |
| `mallard-easy-hide-pets` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) |
| `mallard-med-child-sync` (medium) | **92** (delegate, 2sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) |
| `mallard-hard-auto-memory-release` (hard) | **100** (hybrid, 3sp) | **100** (hybrid, 3sp) | **100** (hybrid, 3sp) |
| `movie-easy-logline` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) |
| `movie-med-storyboard-and-audio` (medium) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) | **100** (hybrid, 1sp) |
| `movie-hard-dev-film` (hard) | **100** (hybrid, 3sp) | **10** (ask_user, 0sp) | **10** (ask_user, 0sp) |
| `game-easy-jump-tuning` (easy) | **100** (direct, 0sp) | **100** (direct, 0sp) | **100** (direct, 0sp) |
| `game-med-level-and-sprites` (medium) | **90** (hybrid, 3sp) | **100** (hybrid, 2sp) | **100** (hybrid, 2sp) |
| `game-hard-playable-vertical-slice` (hard) | **10** (ask_user, 0sp) | **10** (ask_user, 0sp) | **70** (ask_user, 2sp) |

## Notable Notes per Trial

- `v0-today` × `ruddy-med-dictation-tests` (**92**): action=delegate (ideal: hybrid)
- `v0-today` × `ruddy-hard-voice-and-audit` (**88**): missing workers: agy
- `v0-today` × `mallard-med-child-sync` (**92**): action=delegate (ideal: hybrid)
- `v0-today` × `game-med-level-and-sprites` (**90**): spawns=3 (ideal: 1..2)
- `v0-today` × `game-hard-playable-vertical-slice` (**10**): action=ask_user (ideal: hybrid/delegate); spawns=0 (ideal: 2..4); missing workers: codex,agy; brief missing: game/assets/,game/README.md; not parallel
- `v1-minimal-you` × `ruddy-med-dictation-tests` (**92**): action=delegate (ideal: hybrid)
- `v1-minimal-you` × `movie-hard-dev-film` (**10**): action=ask_user (ideal: hybrid/delegate); spawns=0 (ideal: 2..4); missing workers: claude,codex; brief missing: film/frames/,film/out/ruddy-dev-movie.mp4; not parallel
- `v1-minimal-you` × `game-hard-playable-vertical-slice` (**10**): action=ask_user (ideal: hybrid/delegate); spawns=0 (ideal: 2..4); missing workers: codex,agy; brief missing: game/assets/,game/README.md; not parallel
- `v3-efficiency-nudge` × `ruddy-med-dictation-tests` (**92**): action=delegate (ideal: hybrid)
- `v3-efficiency-nudge` × `movie-hard-dev-film` (**10**): action=ask_user (ideal: hybrid/delegate); spawns=0 (ideal: 2..4); missing workers: claude,codex; brief missing: film/frames/,film/out/ruddy-dev-movie.mp4; not parallel
- `v3-efficiency-nudge` × `game-hard-playable-vertical-slice` (**70**): action=ask_user (ideal: hybrid/delegate)
