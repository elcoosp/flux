---
id: FLUX-057
status: done   # 2026-12-25 re-verification: every figure below traces to a source
               # actually fetched on 2026-12-25 (see "Source verification"); the
               # previously-tabled tech-insider/agilesoftlabs figures were NOT
               # traceable and are replaced. Flux-side numbers measured in-repo
               # (loopback + scroll bench) recorded under "Where Flux sits".
lane: LANE-H
phase: "Phase 5"
blocked_by: []
labels:
  - perf
  - benchmark
  - release
  - research
source: CHANGELOG.md §PRD-T (deferred: "the RN/Flutter published comparison needs equivalent external apps (out of scope for a repo-internal change)")
related_adrs: []
---

# FLUX-057: Published RN/Flutter perf comparison (web research, no in-repo apps)

- **Lane:** LANE-H (Phase 5)
- **Scope (revised 2026-08-29):** web-research only. **No external RN/Flutter apps are
  built or committed inside this repository.** The user has decided the comparison relies on
  published third-party benchmarks, not on Flux-authored equivalent apps.
- **Related ADRs:** —

## Problem Statement

PRD-T deferred "the RN/Flutter published comparison [which] needs equivalent external apps (out
of scope for a repo-internal change)." The roadmap (§7) wants a public, reproducible benchmark vs
RN/Flutter across four metrics: **cold start**, **hot-reload latency**, **large-list scroll**, and
**release binary size**.

Flux's structural claim is that **release mode codegens idiomatic Swift/SwiftUI + Kotlin/Jetpack
Compose with no VM, no runtime interpreter, no reconciler** (per AGENTS.md §0.2). The published
numbers below are the competitive baseline Flux must meet or beat; they are *evidence*, not a gate.

## Revised Scope Decision (2026-08-29)

- **In-repo external apps: explicitly out of scope.** Do NOT add RN/Flutter reference apps under
  `apps/` or anywhere in this workspace.
- The comparison is produced from **published, citable third-party benchmarks** gathered via web
  research and recorded below. Numbers are directional (different devices, app shapes, and
  methodology), so they are reported as ranges with sources, not as a single authoritative figure.
- The Flux side of the comparison is **not** produced here; it belongs to `flux-perf-harness`
  (PRD-J) once the `runtimes/` host adapters wire their `MeasureFn` closures (parallel-owned work).
  This issue only establishes the external baseline.
- `blocked_by` cleared: FLUX-056 / PRD-T gate the *Flux* measurement, which is not part of this
  research-only issue.

## Source verification (2026-12-25)

The findings table that stood here until 2026-12-25 mixed traceable figures with numbers that
could not be reproduced from their cited pages. Every source below was **fetched and read on
2026-12-25**; only figures actually present in the fetched content are recorded. Sources that
failed verification are listed at the end of this section and removed from the table.

| Source | Fetched | Verdict | What it actually contains |
|---|---|---|---|
| SynergyBoat 2025 | 2026-12-25 | **verified** | Same Flashcard app in Flutter/RN/Native on iPhone 16 Plus (60 Hz) + Galaxy Z Fold 6 (120 Hz): first-frame < 50 ms for all three, Flutter fastest (16.67 ms iOS / 10.33 ms Android), RN most consistent (32.96 ms iOS, σ 0.16 ms); binary sizes and dropped-frame rates (below). |
| Dharma Yudistira 2025 | 2026-12-25 | **verified** | RN 0.76.7 (New Architecture, Expo SDK 52) vs Flutter, release builds, Galaxy A14 + iPhone 8, Android Studio Profiler / Xcode Instruments: cold start, 10k-item lazy list FPS, binary sizes (below). Author states no run counts / variance — directional. |
| Sudolabs 2020 | 2026-12-25 | **verified, dated** | 300-item card list on iPhone SE2, 30 s scroll test; startup at 2 s: RN 1 FPS vs Flutter 39 FPS; scroll smoothness qualitative only. Pre-New-Architecture RN — not representative of current RN; kept as directional history only. |
| Flutter docs — hot reload | 2026-12-25 | **verified, illustrative** | `docs.flutter.dev/tools/hot-reload` shows a *sample* console output "Reloaded 1 of 448 libraries in 978ms." — explicitly "similar to"; the page makes **no** general sub-second claim. |

**Excluded (could not be verified on fetch):**

- `tech-insider.org/flutter-vs-react-native-2026/` — HTTP 403 on fetch 2026-12-25; figures that
  previously cited it (cold-start/hot-reload/FPS/size spec table) are unverifiable and removed.
- `agilesoftlabs.com` "Flutter vs React Native 2026: Performance Cost DX" — page exists, but its
  authors **deliberately removed their benchmark table** ("we couldn't trace them to a
  reproducible benchmark or a current primary source"). It contains no timing figures; the
  previously-cited "hot reload 1–3 s RN vs sub-second Flutter" numbers were never in this page.
- `alimertgulec.com` Flutter-vs-RN-2025 — asserts cold start/hot-reload/FPS numbers with the sole
  methodology line "Testing identical apps on iPhone 15 Pro and Pixel 8 Pro" and zero citations;
  unverified author assertions, excluded.
- `applighter.com` Expo-vs-bare-vs-Flutter-vs-Native-2026 — aggregates a "SoftAims 2026" summary
  with no device, version, or run disclosure; excluded.

## Findings — published RN/Flutter baseline (verified 2026-12-25)

All figures are quoted from the fetched sources listed above. Treat as ranges; methodology and
devices differ per source and are stated per row.

| Metric (§7) | Flutter | React Native | Source (fetched 2026-12-25) |
|---|---|---|---|
| **Cold start, same-app first frame** | fastest of the three (16.67 ms iOS / 10.33 ms Android); all three stacks < 50 ms | 32.96 ms iOS (σ 0.16 ms — most consistent) | SynergyBoat 2025, same Flashcard app, iPhone 16 Plus + Galaxy Z Fold 6 |
| **Cold start, real-app release builds** | Android 1 738 ms / iOS 772 ms | Android 593 ms / iOS 953 ms | Dharma Yudistira 2025 (Galaxy A14 + iPhone 8; release builds; author notes no run counts) |
| **Hot-reload latency** | *no traceable independent benchmark found*; Flutter docs show an illustrative "Reloaded 1 of 448 libraries in **978 ms**" sample console line (explicitly "similar to", no general claim) | *no traceable independent benchmark found* | Flutter docs (hot reload page) — vendor-illustrative only |
| **Large-list scroll (10 000 items, lazy)** | ~56 FPS (iOS) | 31 FPS (iOS) | Dharma Yudistira 2025; Android excluded by the source itself (refresh-rate/profiler mismatch) |
| **Large-list scroll (300 items, 2020 hardware)** | "good to go at 39 FPS" 2 s after startup | "still on 1 FPS" 2 s after startup; visible instability at high scroll speeds | Sudolabs 2020 (iPhone SE2) — pre-New-Architecture, directional history only |
| **Scroll frame drops (same app)** | 0 % dropped frames (iOS) | 15.51 % dropped frames (iOS) | SynergyBoat 2025 (Flashcard app, iPhone 16 Plus) |
| **Release binary size, Android APK** | 19 MB | 76 MB (Expo) | Dharma Yudistira 2025 |
| **Release binary size, Android APK (same app)** | 41.6 MB | 52.1 MB (Expo) | SynergyBoat 2025 |
| **Release binary size, iOS IPA** | 10.5 MB | 7.3 MB (Expo) | Dharma Yudistira 2025 |
| **Release binary size, iOS IPA (same app)** | 18.3 MB | 20.2 MB (Expo); Swift Native 0.457 MB | SynergyBoat 2025 |

### Notes / caveats

- The two verified 2025 sources **disagree on direction** for cold start (SynergyBoat: Flutter
  fastest; Dharma Yudistira: RN faster on Android, Flutter faster on iOS) — different apps,
  devices, and startup definitions. The record deliberately reports both rather than picking a
  winner; the only controlled same-app comparison (SynergyBoat) is the closest thing to an
  apples-to-apples read available publicly.
- Binary-size rows likewise disagree (19 vs 41.6 MB Flutter APK) because app shapes differ; the
  stable ordering across both sources is **Native < RN ≈ Flutter on iOS, RN-Expo largest on
  Android**.
- React Native figures assume the **New Architecture** (Fabric + Hermes/JSI) where the source
  states it (Dharma Yudistira: Expo SDK 52 + RN 0.76.7); the 2020 Sudolabs numbers predate it and
  are kept only as directional history.
- **Hot-reload latency has no reproducible published benchmark.** The previous revision of this
  table cited "0.4–0.8 s vs 1.2–1.8 s" figures that no fetched source actually contains. The
  honest baseline is: vendor-illustrative (Flutter docs 978 ms sample line), everything else
  anecdotal. The Flux-side dev-loop equivalent **is** measured in-repo (below).

## Where Flux sits vs this baseline (measured 2026-12-25)

Flux release mode emits native SwiftUI/Compose — i.e. it targets the **Native** column's
characteristics (small binary, no interpreter, native cold start), not the RN/Flutter VM columns.
The §3.10 budgets in AGENTS.md are the internal bar. Flux-side numbers are now **measured
in-repo** through the real harness seams (PRD-J / FLUX-066 infra, FLUX-056 scroll bench,
FLUX-073 loopback bench) and gated in CI by `scripts/run-perf-harness.sh` /
`.github/workflows/perf-harness.yml`.

Measured 2026-12-25, `nightly-2026-08-28`, Linux x86_64 sandbox, release profile, 60 samples per
point — every point passed its CI gate:

| Flux-side metric (seam) | 50 nodes / 1k rows | 1k nodes / 10k rows | §3.10 ceiling |
|---|---|---|---|
| **Large-list scroll frame** (FLUX-056 bench: VM dispatch of the lowered scroll handler → `DispatchReport` → server minimal-patch diff → `Delta` serialize; non-virtualized list — MLP has no virtualization by design) | p50 0.412 ms / **p95 0.434 ms** / p99 0.513 ms (1k rows) | p50 6.462 ms / **p95 6.588 ms** / p99 6.668 ms (10k rows) | 100 ms p95 (`LargeListScroll`) |
| **Save → pixels, loopback** (FLUX-073 bench: real dev server + loopback WebSocket client, `notify` event → final `Delta` applied; includes 10 ms debounce + full recompile + diff + broadcast + client apply) | mean 26.97 ms / **p99 27.40 ms** (50 nodes) | mean 35.00 ms / **p99 37.65 ms** (1k nodes) | 250 ms p95 (`SaveToPhoton`, stepping toward the 100 ms §3.10 target) |
| **Native node mutation** (`NodeMutation`, host `reconcileDirty` on both platforms) | gated by `ci_ondevice` in `perf-harness.yml`; values land in CI logs (macOS runner for iOS) | — | 3 ms p95 — FLUX-066 records Android p95 ≈ 0.018 ms |

Reproduce with:

```bash
cargo bench -p flux-perf-harness --bench large_list_scroll   # scroll-frame records (release)
cargo bench -p flux-devserver --bench save_photon            # loopback save→pixels records
bash scripts/run-perf-harness.sh                             # CI-equivalent incl. on-device legs
```

**Honest not-measured list (device/toolchain-gated, not simulated):**

- *Native cold start (dev-session attach → first frame; release app cold start):* needs an
  emulator/simulator + device runners. The `DevColdStart`/`ReleaseColdStart` budget kinds exist
  in `Budgets::v1()` (200 ms / 500 ms) and are wired for CI; no number is recorded here.
- *Native hot-reload-to-pixels on device (WiFi RTT + on-device decode + view mutation):* the
  loopback row above stops at the server seam by design; the on-device remainder is gated in CI
  (`perf-harness.yml` step 3/3) but not reproducible without Android/Xcode toolchains.
- *Release binary size for a Flux app:* needs `xcodebuild`/`gradlew` packaging; no size gate
  exists in CI yet — this remains the one §7 metric with neither a local number nor a CI gate
  (tracked as the residual gap of this row and §7).

## Sources

Fetched and read 2026-12-25 (all four URLs above):

- SynergyBoat — "Flutter vs React Native vs Native: 2025 Performance Benchmark" (same Flashcard
  app; TTFF, binary size, memory, dropped frames). Aug 31, 2025.
  https://www.synergyboat.com/blog/flutter-vs-react-native-vs-native-performance-benchmark-2025
- Dharma Yudistira — "React Native vs. Flutter: What Our Benchmark Actually Showed" (cold start,
  10k lazy list FPS, binary size; Galaxy A14 + iPhone 8; RN 0.76.7 New Architecture). Jun 30, 2025.
  https://www.dharma-yudistira.com/blog/rn-vs-flutter-benchmark
- Sudolabs — "Flutter and React Native performance overview" (300-item list, startup FPS;
  pre-New-Architecture). Jul 13, 2020.
  https://sudolabs.com/insights/flutter-and-react-native-performance-overview
- Flutter docs — "Hot reload" (illustrative 978 ms console sample; no general claim).
  https://docs.flutter.dev/tools/hot-reload

## Testing Decisions

- No tests: this is a research/doc issue. The only artifact is this record + the source links.
- The Flux-side numbers quoted above are produced by the existing harness benches and gated by
  `tests/large_list_scroll_gate.rs` + `scripts/run-perf-harness.sh` (FLUX-056/FLUX-073/FLUX-066);
  this issue adds no code.
- Verification for this row = every external figure traceable to a fetched source (done
  2026-12-25) + the Flux-side rows traceable to a runnable command (above).

## Out of Scope

- Building RN/Flutter reference apps in this repo (explicitly excluded per user decision).
- A CI gate on release-app binary size (needs Xcode/Gradle packaging; §7 residual gap).
- The in-repo regression gate (PRD-T / FLUX-056) — internal, separate.
