# AGENTS.md — Flux Project Agent Operating Manual

> **Read this file in its entirety before touching any file in this repository.**
> Failure to follow these conventions will result in your work being rejected.

---

## 0. Project Identity

### 0.1 What Flux is

**Flux** is a write-once UI language for native iOS/Android development. A Rust
dev server parses `.flux` source, lowers it to a Reactive Tree IR, diffs it, and
ships binary patches (MessagePack, Appendix D) over WebSocket to a precompiled
host app. The host app contains an embedded register-based bytecode VM
(Appendix E), a SolidJS-style signal graph, and a shadow tree of **observable
prop nodes**. In release mode, the same IR is codegen'd to idiomatic
Swift/SwiftUI and Kotlin/Jetpack Compose — no VM, no runtime, no reconciler.

**You are building the MLP.** The spec is in `/docs/spec/mlp-spec.md` and
`/docs/spec/mlp-appendices.md`. Read the relevant appendix before starting any
work. Do not improvise architecture — follow the spec, and where this manual
and the spec disagree on the dev rendering model, **this manual is current**
(§0.2); a doc-reconciliation ADR is pending.

### 0.2 The unified component tier (load-bearing doctrine)

Dev and release render through **the same declarative components**:

* The shadow tree is **not** a tree of native views. Each `ShadowNode` holds its
  materialized props in a platform observable (Compose `MutableState` via
  `propsStateFactory` on Android; the SwiftUI equivalent on iOS).
* **Dev:** the VM re-materializes a node's props in place; the observable fires;
  only affected leaves recompose. Dirty-subset reconciliation
  (`reconcileDirty`) touches exactly `dependents[S]` of written signals — never
  the whole tree.
* **Release:** codegen emits the same component vocabulary with literals
  (`flux-codegen-swift` / `flux-codegen-kotlin`).
* There is **no imperative dev tier**. UIKit/`android.view`-based libraries
  interop through the platforms' own wrappers (`UIViewRepresentable` /
  `AndroidView`) and become Flux views that way.
* Old Appendix F text ("dev implementation: imperative, drives UIView/View
  directly") describes a **superseded** model. Write all new code to the
  unified model. One component, two feeders: dev is fed by the VM, release by
  codegen — the component is the same.

**Convergence status (as of the current tree — verified, not aspirational).**
Two *independent* axes; do not conflate them:

**Axis 1 — in-place prop observation: BOTH PLATFORMS SATISFY §0.2.**
The VM re-materializes a node's props in place and the UI reacts. The
*mechanism* differs by necessity, and that is fine:

| Platform | How in-place mutation is observed |
|---|---|
| Android | Needs an explicit observable: props live in a Compose `MutableState` injected via `propsStateFactory`. A plain `var` is invisible to Compose's snapshot tracking, so the UI froze after the first frame (fixed in `6b61fa4`). |
| iOS | Observes in-place tree mutation natively; no explicit state wrapper is required. |

`propsStateFactory` lives in `:host` precisely so this stays a *platform-neutral*
injection point (no Compose-UI/Android-framework dep, so the JVM suites still
run). Android is **not** "ahead" here and iOS is **not** missing a feature.

**Axis 2 — the rendering tier: iOS HAS NOT converged.** This is the real
divergence:

| Platform | Dev rendering tier |
|---|---|
| Android | Declarative. `ShadowTreeRenderer` composes; `DirtyReconciler.reconcileDirty` touches only `dependents[S]`. |
| iOS | **Still imperative in production.** `adapters/ui-swift/Sources/FluxUIKit` is a UIKit kit (`Text`→`UILabel`, `Image`→`UIImageView`, `Router`→`UINavigationController`); `ShadowTreeReconciler` keeps a parallel tree of live view objects it owns and mutates via `adapter.create()`/`destroy()`; `FluxHostController`/`FluxAppMain` mount a real `UIView` tree. 20 files import UIKit; the one SwiftUI import is the ADR-0048 Phase-1 measurement spike (`DeclarativeTierTextAdapter.swift`), which the `AdapterRegistry` builds **only** when `declarativeTextTier: true` — it is not installed by default and ships no user-facing behavior change. |

This is exactly the "dev implementation: imperative, drives UIView/View
directly" model called superseded above — still live on iOS.

Consequently the iOS doc comments *accurately describe the code that exists
today* and intentionally still say "UIView tree". Do **not** rewrite them to
claim a SwiftUI/declarative implementation that does not exist — that would make
the docs lie about the code. Whether iOS *should* be ported at all is an open
question gated on measurement, not a settled decision — see **ADR-0048**. The
measurement infrastructure ADR-0048 requires has landed: the FLUX-066
render-perf harness measures the real `reconcileDirty` on both hosts against
the §3.10 "native view mutation < 3 ms" budget (CI-enforced via
`perf-harness.yml`), the Phase-1 declarative spike exists behind the
`declarativeTextTier` registry flag, and the Phase-2 port-or-ratify gate is
executable (`crates/flux-perf-harness/src/adr48.rs`, recorded verdict artifact
re-verified fail-closed). The **call itself remains open**: both iOS legs skip
on a simulator by design (physical-device budget), so no recorded verdict
exists yet. Do not start the port on doctrine alone; a physical-device
collection run must produce `adr48-verdict.json`, and ADR-0048's status plus
this section flip in the same change that lands those numbers. If the port
lands, update the iOS comments and this section in the same change. Both kits remain adapter **contract version 1**, and the props contract
(§3.2 derived indices, degrade-to-default) already holds on both platforms.

### 0.3 Repository map

| Path | Contents |
|---|---|
| `crates/flux-syntax` | `Span`, `NodeId`, `compute_node_id`, node tags |
| `crates/flux-parser` | Lexer (Indents/Dedents, keyword map) + parser, `Ast`, `Decl`, `Expr` |
| `crates/flux-types` | Type checker (`type_check`) |
| `crates/flux-ir` | Arena IR, `lower`, `prop_index_for_name`, `LoweredIr` |
| `crates/flux-ir-serde` | IR serialization for tests/fixtures |
| `crates/flux-differ` | Tree diffing — `diff` over two lowered arenas |
| `crates/flux-vm-ref` | Reference VM (`run`, `run_resumable`, `resume`) for ISA vectors |
| `crates/flux-parity` | Dev/release parity harness + trace diffing |
| `crates/flux-devserver` | `Pipeline`, `DevServer`, frame/diff/patch, asset server |
| `crates/flux-codegen-swift` / `flux-codegen-kotlin` | Release codegen + ADR-0027 node-ID bridge |
| `crates/flux-codegen-core` | Shared data-driven emitter, `Backend` trait, primitive registry (ADR-0047) |
| `crates/flux-cli` | `flux init/dev/build/doc` |
| `crates/flux-devtools-ui` | DevTools on gpui (**nightly toolchain required**) |
| `adapters/ui-kotlin`, `adapters/ui-swift` | Dev adapter kits (contract version 1) |
| `runtimes/android/host` | Pure-JVM reactive core: VM, signals, shadow tree, wire, `FluxExecutor` |
| `runtimes/android/app` | Android shell: `FluxHostActivity`, `FluxSession`, `FluxRoot`, `FluxTreeView` |
| `runtimes/ios` | XcodeGen project (`project.yml`, scheme `FluxApp`) |
| `stdlib/` | Stdlib `.flux` sources (reflected by `flux doc`) |
| `docs/spec`, `docs/adr`, `docs/scripts/check-adr-numbering.sh` | Spec, ADRs, numbering guard |
| `scripts/` | `manifest-steward.sh` |

### 0.4 State of play

* **Grammar migration in flight (ADR-0029):** the lexer already emits
  `Indent`/`Dedent`/`Newline` layout tokens, but sample projects and some
  fixtures still use brace syntax. See §3.6 before writing any `.flux` test
  source.
* **CLI v0.1 shipped:** `init`, `dev`, `build`, `doc`. `flux build` emits
  generated sources under `platforms/<platform>/Generated/` and **invokes** the
  native toolchain when present — it emits generated sources first, then spawns
  `xcodebuild` (cwd `./runtimes/ios`, `-project FluxApp.xcodeproj`) / `./gradlew`
  from the repo root and FAILS CLOSED on a non-zero exit (release gate, FLUX-068).
  When the toolchain is absent it logs the exact manual build command and a
  warning (emit-only fallback, non-fatal); it is not an error. The new renderer
  (ADR-0041) emits SwiftUI/Kotlin-Jetpack sources, not
  imperative UIKit/Android-View text.
* **ADRs referenced by code:** 0027 (R-graph threading, lifecycle, node-ID
  bridge), 0029 (Appendix B grammar repairs), 0041 (gpui DevTools UI),
  0044 (async futures / result cells), 0045 (unified sync/async capability
  bridge), 0047 (unified data-driven codegen), 0048 (iOS dev-tier convergence,
  gated on measurement). Before filing a new ADR, run
  `bash docs/scripts/check-adr-numbering.sh` and take the next sequential number
  (currently ≥ 0049; 0046 dream-syntax hand-written parser, 0047 unified
  data-driven codegen and 0048 iOS convergence have landed).
* **Issue prefixes in use:** FLUX-001 … FLUX-047 (foundation, hosts, adapter
  kits, CI, registry, hot-reload, codegen, CLI, wire fixtures). Actual ranges
  go past 023 into the 04x series now (e.g. FLUX-047 = unified data-driven
  codegen), so treat the ceiling as the highest seen, not 023.

---

## 1. Core Engineering Principles

### 1.1 Test-Driven Development (Non-Negotiable)

**Every line of production code must be preceded by a failing test.** No exceptions.

The cycle:
1. **Red** — Write a test that describes the desired behavior. Run it. It must fail.
2. **Green** — Write the minimum code to make the test pass. Do not add anything else.
3. **Refactor** — Improve the code while keeping tests green.

Rules:
- Never write production code without a failing test that requires it.
- Never comment out a test. Fix it or delete it with justification.
- Never use `#[ignore]`, `xtest`, or `pending` to skip a test.
- Tests are production code: no duplication, clear names, single responsibility.
- Test names describe behavior: `test_counter_increments_on_tap`, not `test_1`.
- One assert per test when possible; multiple asserts must describe one behavior.
- Test the public API, not private implementation details.
- Unit-test host/adapter Kotlin on the **plain JVM** wherever possible —
  `runtimes/android/host` and `adapters/ui-kotlin` deliberately have no Android
  dependency so their suites run without an emulator. Keep it that way.

### 1.2 Quality Bar — 20+ Year Senior Engineer

- **No `unwrap()`, `expect()`, `panic!()`, `!!`, or force-try in production
  code.** `unreachable!()` only when genuinely impossible, proven in a comment.
- **No `TODO`, `FIXME`, `HACK`, `TEMPORARY` comments.** Fix now or file an issue.
- **No commented-out code.** Delete it.
- **No dead code.** Zero compiler warnings (`cargo check`, `swift build`,
  `kotlinc`/`ktlint`).
- **No magic numbers.** Named constants only.
- **No functions longer than 40 lines. No files longer than 300 lines.**
- **No more than 3 levels of nesting. No more than 4 parameters** (use a
  struct/builder).
- **Every public API has a doc comment** (what / returns / errors / example).
- **Every error message is actionable** (what, where, why, how — see §3.11).
- **Every `unsafe`, `@unchecked`, or `@Suppress` has a safety comment.**

### 1.3 Dependency Policy

**Always use the latest stable version.** Pin with `^MAJOR`; never pin a patch
version except for a security advisory. Before adding a dependency: prefer
stdlib/existing deps; require active maintenance (< 6 months) and > 1000 stars
or authoritative recommendation; run `cargo audit`.

**Manifests are frozen** (`Cargo.toml`, `build.gradle.kts`, `settings.gradle.kts`,
`Package.swift`, `project.yml`). Agents do not edit them. Append dependency
requests to `MANIFEST_REQUESTS.md`; the weekly manifest-steward workflow
applies them.

Approved dependencies (do not remove or replace without an ADR):

| Language | Dependency | Purpose |
|---|---|---|
| Rust | `tokio`, `tokio-tungstenite` | Async runtime, WebSocket server |
| Rust | `notify` | File watching |
| Rust | `axum` | HTTP asset server |
| Rust | `rmp-serde` | MessagePack wire serialization |
| Rust | `blake3` | Content addressing (wire interning / prop+closure hashes) |
| Rust | `clap`, `tracing`, `tracing-subscriber` | CLI, logging |
| Rust | `serde` / `serde_derive`, `thiserror`, `anyhow` (CLI only) | Serde, errors |
| Rust | `criterion`, `insta`, `proptest`, `cargo-nextest` | Bench, snapshots, props, runner |
| Swift | `Foundation` / `UIKit` / `SwiftUI` / `XCTest` | Platform, testing |
| Kotlin | `androidx.compose.*`, `okhttp3`, `kotlinx.coroutines` | UI, WebSocket, async |
| Kotlin | `junit-jupiter`, `mockk`, `turbine` | Testing |

New dependencies require an ADR (§1.3 vetting first).

---

## 2. Language-Specific Standards

### 2.1 Rust

- `cargo fmt` zero changes; `cargo clippy -- -D warnings` zero warnings.
- `#![forbid(unsafe_code)]` in every `lib.rs`. `#![warn(missing_docs,
  missing_debug_implementations, rust_2018_idioms, unreachable_pub)]`.
- **Errors:** `thiserror` in library crates; `anyhow` only in the CLI binary.
  Never `unwrap/expect/panic` — use `?`. Every error type carries a `Span`.
  `Result<T, E>` over `Option<T>` for failures.
- **Types:** `&str`/`&[T]` params; `Cow` for maybe-owned strings; `Arc` only
  across threads, `Rc` single-threaded; `parking_lot` locks; `ahash` for
  hot-path maps; `SmallVec` for usually-small vectors; enums over bool flags;
  `#[non_exhaustive]` on public enums; `#[must_use]` on `Result`-returning fns.
- **Memory:** arena-allocate same-lifetime data (see `flux-ir/src/arena.rs`);
  `Vec::with_capacity`; avoid `format!` in hot paths (use `write!` into a
  pre-allocated `String`).
- **Async:** `tokio` runtime; `tokio::select!` over spawn+channel when one will
  do; `tokio::sync::mpsc` for channels. **Edition 2024, `resolver = "3"`,
  `rust-version` 1.86, actual toolchain `nightly`** (set in `rust-toolchain.toml`;
  `flux-devtools-ui` needs a newer-than-stable channel for `std::hint::cold_path`)
  — write edition-2024 Rust.
- **Testing:** unit tests in-file; integration tests in `tests/`; `proptest`
  for invariants; `insta` for codegen snapshots; `criterion` in `benches/`.
  **Always `cargo nextest run`, never `cargo test`** — except doctests
  (`cargo test --doc`). Never pipe nextest through `tail`/`head`.
- **Docs:** `///` on every public item; `# Examples`, `# Errors`, `# Panics`
  sections where applicable; `cargo doc` clean.
- **Modules:** one responsibility per module; **`mod.rs` is forbidden**
  (`module_name.rs` + `module_name/`); re-export at crate root; `pub(crate)`
  for internals.

### 2.2 Swift

- `swift-format` + SwiftLint with project configs; zero warnings. Swift 5.10+;
  do not write Swift-4-compatible code.
- `struct` for values; `final class` for all classes; `actor` for shared
  mutable state; `@MainActor` on all UI-touching code; document every `weak`/
  `unowned`; `let` over `var`; enums with associated values over tuples;
  `Codable` synthesis; `@Observable` (iOS 17+) with `ObservableObject` fallback
  for iOS 16.
- Never `try!`/`try?` in production — `do/catch`. Custom errors conform to
  `LocalizedError`. Errors carry spans. Top-level `catch` in
  `FluxExecutor.dispatch()` — a VM error never escapes.
- `autoreleasepool` for tight `NSObject` loops; zero-copy binary reads via
  `withUnsafeBytes`; avoid `AnyObject`.
- `XCTest`; `setUp/tearDown`; custom `Equatable` + `XCTAssertEqual`;
  `measure {}` for perf; test on simulator and device when available.
- Concurrency: `DispatchQueue.global(qos: .userInitiated)` for VM evaluation,
  main queue for UI, `CADisplayLink` for frames; never
  `DispatchQueue.main.sync` from main.
- `///` docs on public items; `// MARK: -` organization.

### 2.3 Kotlin

- `ktlint` default rules; zero violations. Kotlin 2.0+; no Java-compat Kotlin
  except at Java boundaries.
- `val` over `var`; `data class` for values; `sealed class/interface` for
  restricted hierarchies; `value class` for inline wrappers
  (e.g. `@JvmInline value class NodeId(val value: UInt)`); `internal` for
  module-private; `@VisibleForTesting` for test access.
- Coroutines: `suspend` fns; cold `Flow`, hot `StateFlow`;
  `Dispatchers.Default` for VM evaluation, `Dispatchers.Main` for UI,
  `withContext` to switch; **never `runBlocking` in production** (tests only);
  `supervisorScope` for fault-tolerant parallel work.
- Catch specific exception types, never bare `Exception`/`Throwable`;
  exceptions carry `Span`s; top-level `try/catch` in `FluxExecutor.dispatch()`.
- JUnit 5, MockK, Turbine, `@ParameterizedTest`, `kotlinx.coroutines.test`
  (`runTest`). Emulator target: Pixel 5, API 34.
- Compose: `@Composable` functions only; `remember { mutableStateOf(…) }`;
  `derivedStateOf`; `Modifier` chains; `LaunchedEffect`/`DisposableEffect`.
- KDoc on every public declaration; `// region` folding.

---

## 3. Flux-Specific Conventions

### 3.1 File Ownership (Boundary Contract)

- You may **READ** any file; you may **WRITE** only inside your assigned
  directory.
- You may **not** modify any manifest (§1.3) — requests go to
  `MANIFEST_REQUESTS.md`.
- If you need a type that doesn't exist in `flux-syntax`, file an issue; the
  orchestrator adds it in a dedicated `flux-syntax` pass. Do not add it
  yourself.

### 3.2 Node IDs and Prop Indices (both load-bearing)

There are **two** node-ID spaces; do not conflate them.

**1. Canonical span-based IDs (ADR-0027 bridge).** These drive the
type-checker/LSP/codegen bridge and are `u32` FNV-1a-32 hashes (FLUX-071)
from `flux_syntax::compute_node_id(parent_id, tag, span, key)` — **never
sequential**. Tags matter: expressions lower under `ExprTag`, declarations
under `DeclTag`. Both wrap a `NodeKind` wire discriminant (`Component` = 0 …
`Screen` = 6); `DeclTag` sets the high family bit (`0x80`) so the two families
occupy disjoint byte ranges (`ExprTag` ∈ 0..=127, `DeclTag` ∈ 128..=255). Using
the wrong family silently produces an ID that matches nothing (the codegen
bridge in `flux-codegen-*/bridge.rs` depends on getting this exactly right).

**2. Content-addressed wire IDs (FLUX-074, item A).** The devserver's wire path
re-keys the merged tree to **content-addressed** ids via
`IRArena::content_address()` *after* lowering. These ids fold a node's wire
`kind`, `component_id`, prop *value* hash, its children's content ids
(bottom-up, recursive), its position among siblings, and its parent's content
id — and **ignore source spans**. Because a pure text-above edit shifts spans
but not content or structure, a node's content-addressed id is stable across
that edit, so the differ's state-preserving `Reattach` keeps the host's view
instance (scroll/focus/animation) alive across hot reload instead of tearing it
down. The ADR-0027 signal-graph side-tables (`signal_deps`/`prop_thunk`/
`prop_layout`/`item_slot`) and the pipeline's external `prop_thunks` table are
re-keyed in lockstep by `content_address`. Hosts still consume ids as opaque
`u32`; the change only alters *which* `u32` each node gets — no protocol bump.

Both spaces are stable across edits where structure doesn't change; this drives
state preservation and hot-swap.

**Prop indices** are FNV-1a-32 of the prop *name*, masked to `u16`
(`flux_ir::lower::prop_index_for_name`). Host kits **derive** them the same
way (`PropsIndex.propIndexForName` in `adapters/ui-kotlin`) — never hardcode a
positional index, never invent your own numbering. A hardcoded index desyncs
from the server and produces silently blank UI.

### 3.3 Wire Protocol

Appendix D is normative — every field, offset, encoding rule. Do not deviate;
additions require an ADR and a protocol version bump. MessagePack via
`rmp-serde`; string interning rules in §3.8.

### 3.4 VM and Capabilities

Appendix E is frozen — **no new opcodes without an ADR.** The ISA is
intentionally minimal; monomorphization means type-specific ops (`ADD_I64`,
`ADD_F64`).

The **capability system is the extension point**: a `CapabilityRegistry` maps
`(capId, methodId) → impl` and is threaded into the VM. `CALL_CAP` returns a
**result-cell signal id**; cells are `Ready` / `Pending` / `Error` (ADR-0044).
Synchronous capabilities settle the cell before returning; async capabilities
leave it `Pending` and an injected `AsyncResolver` settles it
(`FluxBytecodeVM.runResumable` + `FluxExecutor.dispatchAsync`, ADR-0045).
Capability ids must be **derived deterministically** (same rule on server and
both hosts), never hand-assigned. Lifecycle hooks (`onMount`/`onCleanup`)
register per-node closures that run through the same VM.

### 3.5 Adapter Contract (unified tier)

* **Props are the contract.** Adapters read props only through the typed
  accessors on `Props`/`PropsIndex` (§3.2). Missing/renamed fields degrade to
  `null`/default, never throw.
* One **declarative** implementation per platform per component. Dev renders
  the shadow tree through it (`FluxTreeView` on Android); release codegen emits
  the same vocabulary. Convergence direction (pending ADR): each component's
  platform lowering lives in **one place** shared by the dev renderer and the
  codegen template — do not add a fourth independent copy of a component
  mapping.
* Adapter kits are platform-neutral and JVM/Swift-testable: adapters declare
  intent through `FluxNativeView.setProperty`, hosts translate to real views.
* **Per-node adapter instances via factories** (`FluxAdapterFactory`) — shared
  singletons leak per-node state across siblings (FLUX-007 history). Executors
  are held through `WeakReference`.
* **Keyed reconciliation preserves identity** (`Reconcile.kt`): children match
  by `nodeId`; a node that already exists is reordered, **never recreated** —
  this is what preserves scroll position, text, and screen state across diffs
  and router push/pop.

### 3.6 Grammar Transition (ADR-0029)

The lexer emits `Indent`/`Dedent`/`Newline` layout tokens, but brace-syntax
sources still exist (sample projects, some codegen fixtures). Before writing or
editing a `.flux` test source or fixture, **check which surface that crate's
existing tests assume** and match it. New surface syntax (keywords, token
kinds) lands only via a syntax ADR; the lexer keyword map in
`crates/flux-parser/src/lexer.rs` is the choke point.

### 3.7 Threading — the R-graph (ADR-0027)

The reactive core — signal graph, string resolver, closure table, shadow-tree
mutations — is confined to a single injected `ReactiveDispatcher` (production:
main thread; tests: `StandardTestDispatcher`). Frame bytes are deserialized
**off** that dispatcher, then every stateful step runs `withContext` back onto
it. `dispatch`/`receiveFrame` are `@MainThread`-annotated, mirroring Swift's
`@MainActor`. **Never write signals or mutate the shadow tree from another
thread.** Cross-thread work (network, timers, capabilities) settles results
back onto the reactive dispatcher.

### 3.8 String Interning and Canonical IDs (INV-1)

The host **never synthesizes canonical string ids**. Strings missing from the
wire table are interned by the `InternString` → `StringInterned` RPC against
the dev server, cached in the O(1) reverse index (`StringInterning`). The
deterministic high-half local fallback exists **only** for an unreachable dev
server in dev mode and surfaces as a non-fatal error. Under any future
OTA/production path this fallback is forbidden — canonicality is absolute.

### 3.9 CLI Surface

`flux init <name>` · `flux dev [--root] [--ws-host] [--ws-port] [--http-port]`
(defaults 7331/7332; `--ws-host 0.0.0.0` exposes the server to physical devices
on the LAN) · `flux build --platform ios|android [--root]` (emits
`platforms/<platform>/Generated/`; native toolchains invoked when present (FLUX-068), emit-only fallback when absent)
· `flux test [<files>] [--root <dir>]` (headless component tests: `<root>/tests/<stem>.test.flux` +
`<stem>.test.json` spec; taps dispatch the real lowered handler bytecode on the reference VM,
expectations read signal cells + the shadow tree; FLUX-034 — example: `cargo run -p flux-cli --
test --root examples/counter-test`) · `flux doc` (stdlib JSON schema from `stdlib/`) · `flux add <pkg>
[--registry <url>] [--ref <name>] [--root]` (git-registry package checkout
vendored under `packages/<pkg>/`, pinned in `flux.toml` `[dependencies]`;
roadmap §9 Phase 7 + ADR-0061 — vendored sources compile with the app, and
the pipeline's module loader resolves `use <pkg>` from the vendored entry).
Project config:
`flux.toml` (`[project] name/entry`, `[dev] ws_port/http_port`,
`[dependencies] pkg = "<commit-sha>"`, `[registry] url`); ignore file:
`.fluxignore`.

### 3.10 Performance Budgets

The **headline budget is `Save → pixels` (save→photon)**: the wall-clock from a
`.flux` save to the host applying the final patch. This is the number a developer
actually feels during hot reload — every per-stage micro-budget below exists only
to localize *where* a regression in it lives. The end-to-end number is measured by
the LANE-H harness (`crates/flux-devserver/tests/save_to_photon.rs` and
`benches/save_photon.rs`): it drives a real `DevServer` plus a headless loopback
WebSocket client, edits a fixture N >= 50 times per tree size, and reports p50/p99
plus a JSON `MetricRecord` (schema in `crates/flux-perf-harness`, gated via
`Budgets::v1()`). That loopback baseline excludes WiFi RTT, on-device decode,
signal re-eval, view mutation, layout and raster — until a physical-device /
simulator runner exists, treat the loopback numbers as the honest baseline to
tighten against, not the LAN number.

| Operation | Budget | How to verify |
|---|---|---|
| Parse 500-line file | < 5 ms | `cargo bench` |
| Type check 500-line file | < 3 ms | `cargo bench` |
| Diff 50-node tree | < 1 ms | `cargo bench` |
| Serialize 50-node patch | < 1 ms | `cargo bench` |
| VM eval 50-instruction handler | < 2 ms | `XCTest measure` / JUnit benchmark |
| Signal propagation (10 dirty cells) | < 1 ms | same |
| Native view mutation (single update) | < 3 ms | same — under the unified tier this is measured as *observable props write → next composed frame* for a ~50-node subtree |
| **Save → pixels (loopback e2e, 50-node)** | **< 100 ms (p99)** | `crates/flux-devserver/tests/save_to_photon.rs` + `benches/save_photon.rs` — LANE-H |
| **Save → pixels (loopback e2e, ~1k-node)** | **< 100 ms (p99)** | same — LANE-H |

**Measured loopback baseline (FLUX-073, `debounce` = 10 ms, 2026-08-29):**
50-node p50 ≈ 43 ms / p99 ≈ 45 ms; ~1k-node p50 ≈ 46 ms / p99 ≈ 50 ms. Both sit
well inside the 250 ms `SaveToPhoton` gate ceiling (the generous starting ceiling
per `Budgets::v1()`); tighten toward the §3.10 `< 100 ms` target as the
watcher/debounce contribution is measured and reduced. The dominant loopback cost
is the `notify` debounce window (`DEFAULT_DEBOUNCE` = 50 ms) plus the
`spawn_blocking` WS round-trip — measure the debounce contribution first, it alone
is the cheapest, highest-leverage knob.

If you exceed a budget, profile (`cargo bench -- --profile-time=5` /
Instruments / Android Profiler) before submitting.

### 3.11 Error Messages

Every error includes **what** ("expected `Int`, got `String`"), **where**
(file:line:col from span), **why** (hint: "`count` was previously inferred as
`Int` at line 18"), and **how** to fix. Rust-style rendering with source
snippet and caret. VM/wire faults in the host show a red banner, never a crash
(Appendix E §E.6).

### 3.12 Logging

`tracing` (Rust), `os_log` (Swift), `android.util.Log` (Kotlin). Levels:
ERROR/WARN/INFO/DEBUG/TRACE; never INFO or DEBUG in hot paths without a level
check. Host trace emission is guarded by `BuildFlags.DEBUG` (a `const val`, so
R8 strips the call sites from release — keep it that way; runtime toggles
break the compile-out).

---

## 4. Git Conventions

### 4.1 Commit Messages

`<type>(<scope>): <subject>` — types: `feat fix refactor test docs chore perf
ci`; scopes: `parser types ir serde differ devserver codegen-swift
codegen-kotlin cli ios android stdlib tests`. Reference the FLUX issue.

### 4.2 Branching — NONE: commit directly to `main`

All agents work on `main` at once. No branches, no worktrees, no PRs.

- **Commit only your own affected files**, atomically, per logical change.
- **Shared-index hazard (critical):** the shared index usually contains other
  agents' staged files. Always commit with
  `git commit --only <your/files> -m "…"` — never `git add -A` +
  `git commit`, never `git commit -a`. Verify with
  `git diff --cached --name-only` before any commit.

### 4.3 Commit autonomously — do NOT ask to commit

When your change is complete and you have **verified it green** (the relevant
test/lint/build command from §5 actually run and passed — not merely
inspected), you MUST commit it yourself. Do not end your turn by asking the
user "should I commit?" or "want me to commit?". Shipping the verified commit
is part of finishing the job.

- Run the verification FIRST (e.g. `cargo nextest run -p <crate>`, `cargo clippy
  -p <crate> --all-targets`, `cargo fmt`, `swift test`, `./gradlew test`). Only
  commit once that command reports success.
- Then commit immediately with `git commit --only <your/files> -m "…"` (§4.2
  rules still apply: `--only`, never `git add -A`, no other agents' files).
- One logical change per commit; group tightly-related files (e.g. the table,
  its parity guard, and the kit registration that the guard enforces) into a
  single commit.
- Reference the FLUX issue and follow the `<type>(<scope>): <subject>` form
  (§4.1) in the message body. State what was verified (e.g.
  "107 passed; clippy clean").
- Do not commit build junk, untracked generated bundles, or other agents'
  files. If a verification step cannot run in the available environment, say so
  explicitly in your final report and still commit what you could verify — do
  not block on asking.

---

## 5. Reviewer Checklist (Self-Review Before Committing)

**Rust:** fmt clean · clippy `-D warnings` clean · `cargo nextest run` green ·
`cargo test --doc` green · `cargo doc` clean · benchmarks within budget · no
unwrap/expect/panic in non-test code · no TODO/FIXME/dead code · public items
documented · errors carry what/where/why/how · files ≤ 300 lines, functions
≤ 40, nesting ≤ 3 · edge cases covered (empty, max, boundary, Unicode).

**Swift:** `swift-format lint` · SwiftLint zero warnings · XCTest green · no
`try!`/`try?`/force-unwrap in production · `@MainActor` respected · errors
localized with spans.

**Kotlin:** ktlint zero violations · JUnit 5 green · no `runBlocking` in
production · coroutines confined per §3.7 · MockK/Turbine used where
appropriate · JVM-only modules stay Android-free.

**Flux-specific:** prop indices derived, never hardcoded (§3.2) · node IDs via
`compute_node_id` with the correct tag family (§3.2) · per-node adapter
factories, no shared instances (§3.5) · keyed reconciliation never recreates
existing nodes (§3.5) · no signal writes or shadow-tree mutations off the
reactive dispatcher (§3.7) · no locally synthesized canonical string ids
(§3.8) · new `.flux` sources match their crate's grammar surface (§3.6) · new
opcodes/wire fields only via ADR (§3.3–3.4).
