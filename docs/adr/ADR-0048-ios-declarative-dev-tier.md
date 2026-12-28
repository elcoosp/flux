# ADR-0048: Converge the iOS dev tier onto declarative SwiftUI

**Status:** Proposed — **gated on measurement** (Phase 0/1 must run before the port
is approved; may be rejected outright if the spike regresses perf). Phase 0/1
**have landed** (2026-12-25/27 — see [Status update](#status-update-2026-12-27)
below); the port-or-ratify call itself still waits for a physical-device run to
produce the recorded verdict artifact, and flips this status when it does.
**Date:** 2026-08-28 (status update 2026-12-27)
**Resolves:** the "doc-reconciliation ADR is pending" note in AGENTS.md §0.2.
**Decision Drivers:** AGENTS.md §0.2 declares that dev and release render through the
same declarative components and that there is **no imperative dev tier**. Android
satisfies this; iOS does not. The gap is not a doc defect — the iOS comments
accurately describe a UIKit implementation that really is what ships — so it cannot
be closed by editing prose. It needs a port.

## Context and Problem Statement

The two platforms diverge on **one** axis, and a previous reading of this repo
conflated it with a second, unrelated one. Both are recorded here so the mistake
is not repeated.

### Axis 1 — in-place prop observation (NOT a divergence)

Both platforms already satisfy §0.2's requirement that the VM re-materializes a
node's props in place and the UI reacts. The mechanism differs by necessity:

* **Android** needs an explicit observable. `ShadowNode.props` lives in a Compose
  `MutableState`, injected via `propsStateFactory` from `FluxSession`. Before
  `6b61fa4` it was a plain `var`, invisible to Compose's snapshot tracking, so the
  UI froze after the first frame and interpolated text appeared to vanish once a
  signal changed.
* **iOS** observes in-place tree mutation natively and needs no state wrapper. The
  `6b61fa4` commit message says so explicitly: *"(Android-only; iOS SwiftUI
  observes in-place tree mutation natively)"*.

`propsStateFactory` deliberately lives in `:host` as a platform-neutral injection
point (no Compose-UI / Android-framework dependency), which is why the JVM suites
still run without an emulator. **Android is not "ahead" here and iOS is not missing
a feature.** Anyone treating `MutableState` as the doctrine iOS must copy has
misread a Compose constraint as an architectural decision.

### Axis 2 — the rendering tier (the real divergence)

| Platform | Dev rendering tier |
|---|---|
| Android | Declarative. `ShadowTreeRenderer` composes from the shadow tree; `DirtyReconciler.reconcileDirty` touches exactly `dependents[S]`. |
| iOS | Imperative. A UIKit adapter kit plus a reconciler that owns live view objects. |

Concretely, on iOS today:

* `adapters/ui-swift/Sources/FluxUIKit` is a UIKit kit: `Text`→`UILabel`,
  `Image`→`UIImageView`, `Button`→`UIButton`, `Column`/`Row`→`UIStackView`,
  `TextField`→`UITextField`, `Router`→`UINavigationController`,
  `Screen`→`UIViewController`, `Component`→plain `UIView`.
* `ShadowTree.swift` stores `let props: [Prop]` — a plain immutable array. There is
  no observable and nothing subscribes to it.
* `ShadowTreeReconciler.swift` therefore keeps a **parallel tree of live view
  objects** (`let adapter: AnyFluxAdapter`, `let view: AnyObject`) which it owns and
  mutates, calling `adapter.create()` for new nodes and `adapter.destroy()` for
  removed ones.
* `FluxHostController` / `FluxAppMain` mount that root `UIView`.
* 20 files import UIKit; effectively none import SwiftUI.

This is precisely the model AGENTS.md §0.2 calls **superseded**: *"dev
implementation: imperative, drives UIView/View directly."* It is still live on iOS.

Note the irony motivating this ADR: the codebase already *claims* iOS is SwiftUI
(the `6b61fa4` message above), while the iOS code is UIKit. The intended
architecture and the shipped architecture disagree, and until now nothing recorded
which was which.

## Decision

**Not yet. This ADR is gated on measurement, not accepted on doctrine.**

§0.2 is a strong architectural argument for converging, but "the doctrine says so"
is not sufficient justification for rewriting nine adapters and the host mount
path. The perf question is open and currently **unanswerable from this repo**:

* There is **no render-perf test on either platform.** iOS has `VMDispatchPerfTests`,
  `DeserializeAllocPerfTests` and `StringTablePerfTests` — all VM/wire, none
  measuring view mutation. Android has no render benchmark at all.
* §3.10's budget row already *presumes* this architecture ("under the unified tier
  this is measured as *observable props write → next composed frame* for a ~50-node
  subtree, < 3 ms"), but nothing verifies it. The budget is unverified on **both**
  platforms today.
* The theory is genuinely two-sided. Imperative UIKit mutation is cheap (`label.text = x`
  and done — no diff, no body re-evaluation), and SwiftUI adds both. But the current
  iOS reconciler runs a full pass over a parallel object tree it owns, whereas
  `reconcileDirty` touches exactly `dependents[S]`. For a large tree with a small
  dirty set the declarative path may well be *faster*; for a tiny tree with a large
  dirty set, slower. Which dominates is an empirical question about tree size and
  dirty-set ratio.

Therefore, in order:

**Phase 0 (do this first, cheap).** Land the missing render benchmark on *both*
platforms against the §3.10 budget: observable-props write → next composed frame for
a ~50-node subtree, plus a single-leaf-dirty case and an all-dirty case. This is
independently worth having — it verifies a budget that is currently unenforced — and
it is a small, low-collision change. *(LANDED as FLUX-066 — see the status update.)*

**Phase 1 (spike, not a rewrite).** Port **one** leaf adapter (`Text` is the
smallest) to SwiftUI behind the existing kit and measure it against the UIKit
implementation on the same device using the Phase-0 benchmark. *(LANDED as the
`DeclarativeTextAdapter` prototype behind the `AdapterRegistry(declarativeTextTier:)`
flag — see the status update.)*

**Phase 2 (gate).** Proceed with the full port **only if** the spike holds the
< 3 ms budget and does not regress the single-update path by more than 10%. If it
regresses materially, this ADR is **rejected** and §0.2 must be amended to permit a
platform-specific imperative tier on iOS — the doctrine yields to the measurement,
not the reverse. Record the numbers either way; do not leave this as a half-done
TODO.

The two legs this gate consumes are machine-produced, not hand-copied: the host
harnesses emit the `ios-imperative-dev` / `ios-declarative-dev` records, and
collection runs persist the decision as a recorded artifact (`adr48-verdict.json`,
embedded legs included) that re-verifies fail-closed — see the status update for
the exact chain.

The port itself, if the gate passes, is:

1. Replace the nine UIKit adapters with SwiftUI views reading the same props
   contract. Prop access stays name-derived (§3.2, FNV-1a-32 masked to `u16` via
   `Props.propIndex`) — **no positional indices**, and missing/renamed fields keep
   degrading to `null`/default rather than throwing (§3.5).
2. Retire the reconciler's view-ownership model. `ShadowTreeReconciler` stops
   owning `AnyObject` views and `adapter.create()`/`destroy()`; SwiftUI derives the
   view tree from the shadow tree instead.
3. Keep node-id-keyed identity semantics. Keyed reconciliation must still reorder
   rather than recreate, preserving scroll position, text and screen state across
   diffs and router push/pop (§3.5).
4. Interop, not rewrite: genuinely UIKit-only components (and third-party views)
   enter through `UIViewRepresentable`, per §0.2.
5. Hold adapter **contract version 1**. This port changes the platform lowering,
   not the wire or props contract, so no protocol version bump and no new opcodes.

## Consequences

**Positive.** §0.2 becomes true on both platforms; the component vocabulary
converges so a primitive is defined once per platform rather than once per platform
*per tier*; iOS gains free in-place observation instead of manual view mutation;
the "superseded Appendix F" caveat can finally be deleted.

**Negative / risks.** This touches every file in `adapters/ui-swift` plus the iOS
host mount path — a large, high-collision diff. `UINavigationController`-based
routing has no one-line SwiftUI equivalent, so `Router`/`Screen` need real design
work. Per-node adapter factories and `WeakReference`-held executors (§3.5, the
FLUX-007 leak history) must be preserved under a value-type view model.

**Verification gate.** Per the maintainer's standing requirement, green tests are
not sufficient: this must be proven with an actual run on the physical Poco
(Android parity check) and the iPhone 17 Pro simulator, with rendered-state
evidence — tap increments re-render, hot-reload of an interpolated string
re-renders, scroll position and router state survive a delta. Any temporary
instrumentation must be stripped before landing.

## Sequencing (why this ADR lands before the code)

At the time of writing the tree is not in a state to accept this port:

* `cargo build --workspace` is **red** — an untracked
  `crates/flux-codegen-core/src/view_tree.rs` has a non-exhaustive `match` on the
  `#[non_exhaustive]` `BinOp` enum (missing `_` arm). `cargo doc` passes because
  rustdoc is lenient, which is how it went unnoticed.
* Multiple agents hold uncommitted work in `runtimes/ios`, `runtimes/android`,
  `adapters/ui-swift` and `adapters/ui-kotlin` — exactly the files this port
  rewrites. `ButtonAdapter.swift` additionally carries live DEBUG instrumentation
  (`NSLog`, plus tap coordinates written to `UserDefaults` and
  `NSTemporaryDirectory()`) that must be stripped first (§1.2).

Accept this ADR now to fix the *record* (AGENTS.md §0.2 has been updated to
describe both axes accurately), then schedule the port once the build is green and
those lanes have landed. Until then the iOS doc comments stay as they are: they
describe the code that exists, which is the property that makes documentation worth
reading.

## Status update (2026-12-27)

The situational claims above were written 2026-08-28 against the tree of that
day and are now stale where they describe missing infrastructure. Per this
ADR's own rule ("the iOS doc comments must keep describing the code that
actually ships"), the record follows the code — nothing here changes the
**decision**, which stays gated on the device-run numbers. What landed since:

- **Phase 0 — the render benchmark exists on both platforms** (FLUX-066,
  `57c88fe4` 2026-08-30). The §3.10 node-mutation budget is executable:
  `crates/flux-perf-harness` defines the `MetricRecord` schema, `Budgets::v1`,
  and the gate; the Android host measures the real `reconcileDirty` on the JVM
  and the iOS host has the equivalent leg (`RenderPerfHarnessTests.swift`,
  timed `reconcileDirty` over the same 24-leaf fixture). The budget is
  enforced in CI (`perf-harness.yml` gates every collected record via
  `ci_ondevice`). The §"There is no render-perf test on either platform"
  bullet in the Decision section described 2026-08-28 and no longer holds.
- **Phase 1 — the one-primitive SwiftUI spike exists behind a feature flag**
  (`05e5ee9e`/`a2c35fe5`, 2026-12-25): `adapters/ui-swift/.../DeclarativeTierTextAdapter.swift`
  derives `Text` from an observable model via SwiftUI, renders the same props
  contract as `TextAdapter`, and is built by `AdapterRegistry` **only** when
  `declarativeTextTier: true` — the imperative tier keeps shipping by
  default. Its measurement leg is `runtimes/ios/Tests/DeclarativeRenderPerfHarnessTests.swift`
  (`Scenario::IosDeclarativeDev`), same fixture, same timing window contract
  as the imperative leg. The "effectively none import SwiftUI" claim in
  AGENTS.md §0.2 was correspondingly stale and has been corrected there.
- **Phase 2 — the gate is executable code, not prose** (`260ada17`…`bbd7ed61`,
  2026-12-25..27): `crates/flux-perf-harness/src/adr48.rs` implements the two
  conjuncts exactly as written above (`REGRESSION_TOLERANCE = 1.10`, the
  §3.10 spike-budget check), fails closed on partial/duplicated/malformed leg
  collections (`adr48/report.rs`), and persists the verdict either way as a
  `RecordedVerdict` artifact (`adr48/recorded.rs`) whose `verify()` re-derives
  the decision from the embedded legs (RED-ON-REVERT applied to the decision
  itself). `ci_ondevice --write-verdict` writes it, `--verify-verdict` replays
  it, `scripts/run-perf-harness.sh` writes **and re-verifies** it on any run
  where both legs were collected, and `perf-harness.yml` uploads the artifact
  whenever it exists.

**What is still open — and the only thing left before this ADR resolves:**
both iOS legs skip on a simulator by design (the §3.10 budget is a
physical-device target; `RenderPerfHarnessTests`/`DeclarativeRenderPerfHarnessTests`
throw `XCTSkip` under `targetEnvironment(simulator)`), so no `adr48-verdict.json`
exists yet. One physical-iOS-device collection run produces the two legs, the
recorded verdict, and the `proceed-with-port` / `ratify-imperative` call; this
ADR's status and AGENTS.md §0.2 flip in the same change that lands those
numbers. Nothing else is missing: no prose decision can be made before then,
and none may be faked.
