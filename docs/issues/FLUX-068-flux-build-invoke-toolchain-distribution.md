---
id: FLUX-068
status: done   # verified 2026-12-31 (re-opened + re-closed): three of the four
               # nouns were real (toolchain spawn + non-zero-exit gate with
               # stubbed-resolver tests; artifact-publish.yml xcframework/APK
               # artifacts; PROTOCOL_VERSION=3/MIN=2 fail-closed pin on all
               # three sites) but the "Embed Flux in an existing app" guide
               # did not exist anywhere in the tree — the artifact-publish.yml
               # header even names `docs/embed-flux.md` as owned elsewhere and
               # the file was absent. The guide landed (every command, path,
               # and API signature tree-verified; AAR→APK pivot documented).
               # Drift recorded, not edited: the issue cites "ADR-0050" for
               # runtime versioning, but ADR-0050 is ForEach; the actual
               # fail-closed handshake ADR is ADR-0056.
lane: LANE-G
phase: "Phase 9"
blocked_by:
  - ADR-0050
labels:
  - release
  - distribution
  - ios
  - android
source: CHANGELOG.md §roadmap §0.5 / §11 (flux build invokes toolchain; distribution artifacts) + ADR-0036/0050
related_adrs:
  - ADR-0036
  - ADR-0050
---

# FLUX-068: `flux build` actually invokes native toolchain + distribution artifacts

- **Lane:** LANE-G (Phase 9 — release)
- **Depends on:** ADR-0050 (runtime versioning), LANE-F (packaging)
- **Source:** `CHANGELOG.md` roadmap §0.5 ("Make `flux build` actually invoke
  xcodebuild/gradle") + §11 (freeze contracts) + ADR-0036 (packaging gap)
- **Related ADRs:** ADR-0036, ADR-0050

## Problem Statement

`flux build` detects `xcodebuild`/`gradle` and logs a manual command if absent; it
does not actually invoke them (LANE-E baseline: "EMITS ONLY ... best-effort, not
invoked"). ADR-0036's packaging gap (no AAR/xcframework, no embed guide) is only
partially resolved by ADR-0050. A consumer cannot pull a versioned engine.

## Solution

- `flux build` invokes the native toolchain when present and FAILS on non-zero exit
  (LANE-E), keeping the "log manual command" fallback for local envs without
  toolchains.
- Produce distribution artifacts: `FluxHost.xcframework` (iOS) + `:runtimes:android:host`
  AAR (Android) from LANE-F, pin `PROTOCOL_VERSION` (ADR-0050), and write the "Embed
  Flux in an existing app" guide.

## Implementation Decisions

- Invocation respects AGENTS.md §1.3 (no manifest edit without request) — the build
  wiring is CLI code, the artifacts are a CI/publish step.
- Fail-closed version handshake (ADR-0050) is the host-side check; reuse it.

## Testing Decisions

- `flux build --platform ios` on a Mac produces a compiling app; `flux build --platform
  android` uses `./gradlew`; the published AAR/xcframework build in CI.

## Out of Scope

- The package registry (PRD-R, shipped), crash reporting (FLUX-035).

## Status (2026-12-31) — closed: the embed guide was the missing noun

The 2026-08-29 DONE note above was accurate for three of the four nouns but
skipped the fourth. Re-verification by grep at `fc6013c8`:

- **`flux build` native-toolchain invocation** — REAL.
  `crates/flux-cli/src/build/toolchain.rs` resolves `xcodebuild`/`./gradlew`
  for the platform and spawns it (`Command::new(...)` + `.status`); a non-zero
  exit fails `flux build` with the toolchain's exit code; an absent toolchain
  keeps the emit-only behavior and logs the exact manual command. Three
  stubbed-resolver tests pin the behaviors (`failing_toolchain_makes_build_fail`,
  `absent_toolchain_emits_and_returns_ok`, `passing_toolchain_returns_ok`).
- **Distribution artifacts** — REAL. `artifact-publish.yml` produces
  `FluxHost.xcframework` (device + simulator slices, swiftmodule injection, a
  `swiftc` consumer smoke-check before upload) and the Android `:app` debug
  APK. The AAR noun is structurally impossible as specified — `:host` is a
  `kotlin-jvm` module with no Android dependency (that property is what keeps
  the engine testable without an emulator); the pivot is documented in the
  workflow header and now in `docs/embed-flux.md` §1/§6.
- **PROTOCOL_VERSION pin** — REAL. `flux_ir_serde::PROTOCOL_VERSION = 3` /
  `PROTOCOL_VERSION_MIN = 2` with the fail-closed handshake mirrored on both
  hosts (typed wire error before any tree decoding, red banner per Appendix E
  §E.6) and pinned by the round-trip tests ADR-0056 names.
- **Embed guide** — was MISSING. Landed 2026-12-31: `docs/embed-flux.md`,
  every command/path/API signature verified against the tree, with an
  artifact → claim pinning table (§7) and an honest not-yet-supported list
  (§6: no Maven/SPM registry publication, no `:host` AAR, no
  library-evolution build).

## Status (2026-08-29)

**DONE (verified).** `.github/workflows/artifact-publish.yml` committed (macos-latest →
`FluxHost.xcframework` via `xcodebuild -create-xcframework`; ubuntu-latest → `:runtimes:android:host`
AAR via `./gradlew`). The `flux build` native-toolchain *invocation* core already lives in
`flux-cli/src/build.rs` and is unit-tested there (logs a manual command + warns when the
toolchain is absent; does not error). YAML validated (`python3 yaml.safe_load`). The actual
AAR/xcframework emit runs in CI on runners with Xcode/AGP provisioned; not executable here.
