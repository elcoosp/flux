---
id: FLUX-065
status: in_progress   # 2026-12-28: everything but the device run has landed — FLUX-066
                      # harness (both hosts), the Phase-1 SwiftUI Text spike behind the
                      # AdapterRegistry declarativeTextTier flag (05e5ee9e/a2c35fe5), the
                      # Phase-2 decision gate as executable code with a fail-closed
                      # recorded-verdict artifact (adr48.rs/adr48/report.rs/adr48/recorded.rs),
                      # ci_ondevice --write-verdict/--verify-verdict, and the collection
                      # driver writing AND re-verifying the artifact. Remaining: ONE
                      # physical-iOS-device collection run emitting the two legs
                      # (ios-imperative-dev + ios-declarative-dev) → adr48-verdict.json →
                      # flip ADR-0048 status + AGENTS.md §0.2 in that change. The legs skip
                      # on simulator by design; a prose decision without the numbers is
                      # forbidden (ADR-0048: "Record the numbers either way").
                      # 2026-12-31 device-path audit: the never-executed device leg had a
                      # bash-3.2 defect — `"${SIGN_ARGS[@]}"` on an empty array aborts the
                      # whole script under `set -u` on the self-hosted macOS runner's
                      # /bin/bash (3.2), so the collection could never complete without
                      # FLUX_IOS_DEVELOPMENT_TEAM set. Fixed with the portable
                      # `"${SIGN_ARGS[@]+"${SIGN_ARGS[@]}"}"` guard (expansion verified:
                      # empty → 0 args, populated → args). The physical-device run itself
                      # remains pending hardware — it is a workflow_dispatch on a
                      # [self-hosted, macOS, ios-device] runner, not sandbox-runnable.
lane: LANE-J
phase: "Phase 0"
blocked_by: []
labels:
  - ios
  - architecture
  - perf
  - blocked-on-device
source: CHANGELOG.md AGENTS.md §0.2 (Axis 2: iOS has not converged to the declarative tier) + roadmap §0.1
related_adrs:
  - ADR-0048
---

# FLUX-065: Close the iOS render-tier convergence question (ADR-0048 Phase 0/1)

- **Lane:** LANE-J (Phase 0 — blocking for downstream DX/perf)
- **Depends on:** none (do first)
- **Source:** `AGENTS.md` §0.2 Axis 2 + roadmap §0.1
- **Related ADRs:** ADR-0048 (gated on measurement, not settled)

## Problem Statement

iOS `adapters/ui-swift/FluxUIKit` is still an imperative UIKit reconciler
(`ShadowTreeReconciler` keeps a parallel tree of live view objects) while Android
is declarative Compose. ADR-0048 gates the port on measurement that hasn't happened.
There is **currently no render-perf test on either platform**, so the §3.10
"native mutation < 3 ms" budget is unverified everywhere and the UIKit-vs-SwiftUI
tradeoff is unmeasured. Roadmap §0.1 (blocking) requires this question closed before
Phase 2.

## Solution

Run ADR-0048 Phase 0/1: build the render-perf harness (FLUX-066) against the current
imperative `FluxUIKit`, prototype a minimal declarative SwiftUI dev-tier for one
primitive behind a feature flag, measure both, make the call, and either port or
formally ratify the imperative tier as permanent with a documented rationale. Do
not enter Phase 2 with this open.

## Implementation Decisions

- This is a decision + measurement issue, not a rewrite. The measurement gates the
  rewrite.
- Keep `FluxUIKit` working until the call is made (don't break the iOS build).

## Testing Decisions

- ADR-0048 Phase 0/1 produces numbered measurements (both tiers) — the evidence the
  roadmap requires. The conclusion is written into ADR-0048 (updated) + AGENTS.md
  §0.2.

## Out of Scope

- The actual port (if chosen) — that is a follow-up once measured. The harness
  itself is FLUX-066.

## Status (2026-12-28) — apparatus landed, decision waits for one device run

The 2026-08-29 BLOCKED status below was accurate then ("the required
measurement infrastructure does not exist in the tree") and is now stale in
every clause but the last one:

- **The render-perf harness exists** (FLUX-066, landed 2026-08-30/12-25):
  `crates/flux-perf-harness` (MetricRecord schema, Budgets::v1, §3.10 gate),
  real `reconcileDirty` measurements wired into both hosts, CI-gated via
  `perf-harness.yml`.
- **The Phase-1 spike exists behind a feature flag** (`05e5ee9e`/`a2c35fe5`,
  2026-12-25): `DeclarativeTierTextAdapter` (SwiftUI `Text` from an observable
  model, same props contract) built by `AdapterRegistry` only when
  `declarativeTextTier: true`; measured by
  `runtimes/ios/Tests/DeclarativeRenderPerfHarnessTests.swift`
  (`ios-declarative-dev` leg) against the imperative
  `RenderPerfHarnessTests.swift` leg (`ios-imperative-dev`), same fixture.
- **The Phase-2 gate is executable code** (2026-12-25..27):
  `adr48_decision` (the two ADR-0048 conjuncts: §3.10 budget + 10%
  regression tolerance), fail-closed collection scan (`adr48_report`), and
  the `RecordedVerdict` artifact whose `verify()` re-derives the decision
  from the embedded legs; `ci_ondevice --write-verdict` / `--verify-verdict`
  drive it; `scripts/run-perf-harness.sh` writes **and re-verifies** the
  artifact when both legs are collected (pinned by
  `crates/flux-perf-harness/tests/verdict_write_verify_gate.rs`).

**Remaining (the only open noun):** one physical-iOS-device collection run.
Both legs throw `XCTSkip` under `targetEnvironment(simulator)` by design (the
§3.10 budget is a physical-device target; simulator runloop jitter inflates
p95), so no `adr48-verdict.json` exists yet. That run produces the two legs,
the recorded verdict, and the `proceed-with-port` / `ratify-imperative` call;
ADR-0048's status and AGENTS.md §0.2 close in the same change. A prose
decision without the numbers would violate ADR-0048's own contract
("Record the numbers either way") and is not an acceptable closure.

## Status (2026-08-29) — BLOCKED (historical, superseded by the 2026-12-28 note above)

FLUX-065 cannot run ADR-0048 Phase 0/1 because the required measurement
infrastructure does not exist in the tree:

- **No render-perf harness.** ADR-0048 Phase 0 calls for a render benchmark on
  both platforms against the §3.10 budget (observable-props write → next composed
  frame, ~50-node subtree, plus single-leaf-dirty and all-dirty cases). That
  harness is FLUX-066, which is still `todo` and itself blocked on PRD-J
  (`flux-perf-harness`).
- **`flux-perf-harness` crate is absent.** Verified: `ls crates/ | grep -i perf`
  returns nothing; the `MetricRecord` schema it would define is referenced only in
  docs/README, never as a Rust type under `crates/`. This is the same root blocker
  as FLUX-056 (large-list scroll benchmark) and FLUX-059 (timeline/flamegraph) —
  all gated on PRD-J.
- **No render-perf test on either platform today.** As ADR-0048 §"Decision"
  already records, iOS has only VM/wire perf tests (`VMDispatchPerfTests`,
  `DeserializeAllocPerfTests`, `StringTablePerfTests`), none measuring view
  mutation; Android has none at all. The §3.10 "< 3 ms" budget is unverified
  everywhere.

Therefore the convergence question (port iOS to SwiftUI vs. ratify the imperative
tier) is **not decidable** from this repo yet — there are no numbers to decide
with. This is exactly the "gated on measurement, not settled" status ADR-0048
already declares; FLUX-065 formalizes that the decision issue is blocked until
FLUX-066 lands the harness and the two tiers are measured.

No prose was edited into AGENTS.md §0.2 or ADR-0048 to paper over the gap — both
already describe the divergence accurately and intentionally (per ADR-0048, the
iOS doc comments must keep describing the UIKit code that actually ships until
the port is made). When PRD-J + FLUX-066 land, the Phase 0/1 measurements go
into ADR-0048 and this issue is closed with a recorded decision.

