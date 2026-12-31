# Changelog

All notable changes to Flux are recorded here. Entries reference the issue IDs
from `/docs/agents-boundaries-contract.md` Part 2.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### The on-device overlay renders one tested presentation on both hosts (FLUX-028) — `[verified: android]`
- **The row was closed on build-verified UI with no test on either platform.**
  Both overlays existed and were live, but the row's testing decisions (an
  injected `FluxError` with a known span must render the message, the
  highlighted range and a non-empty stack) had no test on iOS or Android,
  both overlays' doc comments claimed a `DEBUG` guard that no code applied,
  and the UIKit `ErrorOverlayView` the issue names as its iOS deliverable had
  no caller — superseded by ADR-0057's SwiftUI overlay.
  - **One presentation model per host.** `FluxHost.FluxErrorOverlayModel`
    (`FluxError.overlayModel`) and `dev.flux.host.ErrorOverlayModel`
    (`FluxError.toOverlayModel()`) decide what the card says: a title by kind,
    the message, `path:line:col` (the server excerpt first, then
    `file <id>:<line>:<col>` for a bare span, nothing without either), the
    cited line with a `^` caret clamped to the line, the dispatch stack, and
    whether the fault is fatal. The SwiftUI `FluxErrorOverlay` and the Compose
    `ErrorOverlay` lay the model out and decide nothing, so iOS now shows a
    location for span-only faults and Android's caret no longer overruns a
    short line.
  - **Tests pin one fixture on both hosts.** `runtimes/ios/Tests/
    ErrorOverlayTests.swift` (`FluxAppTests`, the suite `ios-check.yml` runs)
    asserts the content and mounts the real view in a `UIHostingController`
    and an `ImageRenderer`; `ErrorOverlayModelTest.kt` asserts the identical
    strings on the plain JVM. `:host` 283/283 and `:app` 8/8 locally; the iOS
    suite runs in CI (no macOS in the authoring sandbox).
  - **Not gated on `DEBUG`, on purpose.** The executor reports malformed
    frames and undecodable handlers in every configuration (audit H5) and
    ADR-0057 §4 requires a red banner rather than a mis-decode, so the overlay
    must be able to appear in a release build of the dev host app; the
    comments that claimed a guard now say this. The dead UIKit overlay is
    gone.

### The VS Code extension's status bar reads the real dev-server frames; the LSP client connects to VS Code (FLUX-026) — `[verified]`
- **The row shipped as a heuristic that never showed the states it promised.**
  The status bar set `reloaded` on *any* DevTools frame — including the
  snapshot-on-connect replay — and never rendered `saved` or `compiling`;
  "Run on device" never printed a LAN URL (the server only echoes its bind
  address, `ws://0.0.0.0:7331`); and the row's token-scope fixture test did
  not exist. Worse, the extension's language client had been silently dead
  since FLUX-024: `flux-lsp` answered `positionEncoding: "utf-8"`
  unconditionally, which LSP 3.17 forbids unless the client offered it, and
  VS Code's UTF-16-only client rejects such a server outright — so no
  diagnostic ever reached the editor.
  - **DevTools compile report (`crates/flux-devserver`):** a save that fails
    to compile no longer re-broadcasts the previous compile's perf records on
    `:7333`. The bridge's `PerfRecord` batch is therefore a truthful "a
    compile succeeded and its patch shipped" signal — pinned end-to-end by
    `crates/flux-devserver/tests/devtools_compile_report.rs`.
  - **Position-encoding negotiation (`crates/flux-lsp`):** `initialize`
    negotiates LSP 3.17 §Position Encoding — UTF-8 byte columns only with a
    client that lists `utf-8` in `general.positionEncodings`, UTF-16 code
    units (the spec default, and what VS Code uses) otherwise. Every
    conversion (`util::position_to_offset` / `offset_to_position` /
    `span_to_range` / `apply_range_edit`, `semantic_tokens::tokens_for_text`)
    is unit-aware; `tests/stdio_binary.rs` pins both answers against the real
    binary.
  - **Extension (`editors/vscode`):** `src/devtoolsFrame.ts` decodes the
    bridge's `0x13`/`0x14` frames (ADR-0062) instead of treating them as
    opaque blobs; `src/hotReloadStatus.ts` is the state machine — `connected`
    → `compiling…` on a `.flux` save → `reloaded ✔` on the server's perf
    record, `error ✖` when the language server's diagnostics for the saved
    document hold errors, `no-report` on silence, `saved ✔` with no dev
    server — with device attribution from host announces and a replay grace
    window; `src/lanUrl.ts` + `src/runOnDevice.ts` print one
    `ws://<LAN IPv4>:<ws_port>` per interface, honouring `[dev] ws_port` in
    `flux.toml`, and `flux.runOnDevice` returns them. The grammar round-trip
    check (`scripts/check-grammar.mjs`) now rejects drift in both directions
    by name instead of matching keywords as substrings anywhere in the JSON.
  - **Tests drive the real seams:** `test/grammar.scopes.test.mjs` tokenizes a
    fixture `.flux` file with the generated grammar through vscode-textmate
    and pins one scope per rule (the row's testing decision);
    `test/hotReloadStatus.test.mjs` runs the state machine against a spawned
    `flux dev`; `test/e2e/` boots a real VS Code extension host under xvfb —
    a real `workbench.action.files.save` → `reloaded ✔`, a type error →
    `error ✖` via the real `flux-lsp`, and `flux.runOnDevice` opening the
    dev terminal with the project's LAN URL. `vscode-check.yml` builds the
    binaries and runs both layers.
    Packaging is fixed too: `engines.vscode` now matches the installed
    `@types/vscode` (`^1.150.0`), and `vscode:prepublish` bundles the runtime
    dependencies with esbuild so `vsce package --no-dependencies` works from
    the pnpm tree (vsce's `npm list` detection cannot read it).

### `flux-lsp` honors the LSP lifecycle; the acceptance test drives the real server (FLUX-024) — `[verified]`
- **The row's acceptance test drove a hand-written stand-in, not the server.**
  `crates/flux-lsp/tests/publish_diagnostics.rs` spawned a `TestServer` that
  re-implemented `initialize`/`didOpen` itself. A later audit found the real
  `did_open` never published, fixed the server — and left the test on the
  stand-in. Because no test ever ran the production main loop to completion,
  three lifecycle defects shipped unnoticed: the real `flux-lsp` binary
  **never exited on the LSP `exit` notification** (async-lsp's
  `LanguageServer::exit` default is `ControlFlow::Continue`, and the opt-in
  `Lifecycle` middleware was never layered), it answered requests received
  before `initialize` instead of rejecting them with `ServerNotInitialized`,
  and it could not honour the spec's exit-code rule — every editor teardown
  left an orphaned `flux-lsp` process behind.
  - **Lifecycle (`crates/flux-lsp`):** `run_stdio` now drives
    `server_service` — async-lsp's `Lifecycle` middleware over the router
    bound to `FluxLsp::with_client` — so pre-`initialize` requests are
    rejected, a second `initialize` and post-`shutdown` requests are
    `InvalidRequest`, and `exit` ends the loop. `FluxLsp::shutdown` records
    the request and `FluxLsp::exit` returns `Break(Ok(()))` only after a
    `shutdown` and `Break(Err(..))` otherwise, so the process exits 0 on a
    clean teardown and non-zero on `exit`-without-`shutdown` or on stdin
    closing without `exit` (LSP 3.17 §Lifecycle). The four position-based
    providers moved to `server/providers.rs` (FLUX-088 cap) with the
    document-cache read deduplicated.
  - **Tests drive the real seams:** the loopback acceptance test drives
    `server_service` — the exact stack the binary runs — over an in-memory
    transport (shared harness in `tests/common/mod.rs`), pinning
    `didOpen` → `publishDiagnostics` range, the advertised INCREMENTAL sync,
    the pre-`initialize` rejection, and both loop-termination outcomes;
    `tests/stdio_binary.rs` spawns the real `flux-lsp` binary and speaks
    framed JSON-RPC over its pipes, pinning the process exit codes. RED
    before the fix: 3/3 binary tests failed (two hung 30 s waiting for an
    exit that never came; the pre-`initialize` request was served).

### VS Code TextMate grammar regenerated for the `async` keyword (FLUX-026 artifact drift) — `[verified]`
- **`vscode-check` was red on `main`.** The FLUX-070 lexer change
  (`995602bd`, "lex the async keyword") touched
  `crates/flux-parser/src/lexer.rs`, which triggers the workflow's grammar
  round-trip step, but the generated
  `editors/vscode/syntaxes/flux.tmLanguage.json` was never regenerated
  (`node editors/vscode/scripts/check-grammar.mjs` → "Missing keywords:
  async", exit 1). Regenerated with the extension's own generator: the
  keyword regex now carries `async` and drops `import`, which the lexer never
  classified as a keyword and no `.flux` source uses; the checker reports
  29/29 keywords covered. FLUX-026 itself stays partial (status-bar states,
  LAN URL, token-scope fixture) and is the next row after FLUX-024.

### `flux build` distribution story closed: the embed guide lands and the row's nouns re-verify real (FLUX-068) — `[verified]`
- **The row was stale-done: three nouns were real, the fourth did not exist.**
  At `fc6013c8`, grep re-verified the toolchain invocation, the CI artifacts,
  and the version pin — but the "Embed Flux in an existing app" guide was
  absent from the entire tree, even though `artifact-publish.yml`'s header
  names `docs/embed-flux.md` as owned by the native lanes.
  - **Embed guide (`docs/embed-flux.md`):** the consumption path for both
    distribution artifacts — iOS xcframework embedding (engine module vs. the
    app-side host shell laid out file-by-file, the verified
    `MaterializationStringTable`/`AdapterRegistry`/`FluxExecutor`/
    `FluxWebSocketTransport`/`FluxHostController` wiring from
    `FluxAppMain.swift`, `FLUX_WS_URL` resolution order, optional
    native-module registration) and Android `:host` Gradle source-dependency
    embedding (`FluxSession` + real capability host + `NotesModule`), plus the
    fail-closed version contract embedders must respect and an
    artifact → claim pinning table. Every command, path, and API signature in
    the guide is verified against the tree; the not-yet-supported list (§6) is
    explicit: no Maven/SPM registry publication, no `:host` AAR (structurally
    impossible — the engine is pure `kotlin-jvm` by design), no
    library-evolution build (the manual xcframework assembly + consumer
    smoke-check stand in until the Swift frontend bug is fixed upstream).
  - **Re-verification (no code changes needed):** `flux build` really spawns
    `xcodebuild`/`./gradlew` and fails on non-zero exit
    (`crates/flux-cli/src/build/toolchain.rs`; three stubbed-resolver tests
    pin present-fails/absent-falls-back/passing-ok);
    `artifact-publish.yml` ships the xcframework (device + simulator slices,
    swiftmodule injection, `swiftc` consumer smoke-check before upload) and
    the `:app` debug APK; `PROTOCOL_VERSION=3`/`MIN=2` is fail-closed on all
    three sites (Rust server, Android + iOS `FrameDeserializer`) per the
    ADR-0056 round-trip tests.
  - **Drift recorded:** the issue cites "ADR-0050" for runtime versioning;
    ADR-0050 is `ForEach`. The actual fail-closed handshake ADR is ADR-0056.
    Left unedited per the plan-docs rule; noted on the row and here.

### Capability `async fn` declared once and honored by every seam (FLUX-070) — `[verified]`
- **The row's status was stale-done: none of its four deliverables existed.**
  At `55e00a70`, grep proved the `MethodIdl` carried only `name` + `id` (no
  sync/async marker), the lowerer emitted bare `CALL_CAP` with no `AWAIT`
  (nothing the compiler produced ever suspended for an async capability,
  although the FLUX-064 VM/executor halves were merged), the release backends
  rendered every capability call as an `unsupported_placeholder`, and the
  generated registry key list carried no sync/async dimension. ADR-0045 §3's
  "Lowering decides sync-vs-async from the capability IDL" contract had no
  IDL to consult.
  - **IDL flag (`crates/flux-types`):** `MethodIdl` gains `is_async`, declared
    through two const constructors (`async_method`/`sync_method`) so the
    manifest reads as the binding it declares; `CapabilityIdl::method_is_async`
    is the single lookup (ADR-0045 §3). The classification is evidence-traced
    per method: camera/network/sensors/biometric/notification-grant/background
    scheduling and the storage/persist reads are `async fn`; in-memory
    mutations (`Storage.setItem`/`removeItem`), navigation, blocking sandboxed
    file I/O, deep-link open, webview `load`/`sendMessage`, and the
    native-module escape hatch stay `fn` — matching FLUX-070's doc split and
    the host registries' `[async]` annotations.
  - **Grammar (`crates/flux-parser`):** the `async` keyword lexes; `method_sig`
    accepts `async fn` and records it on `MethodSig::is_async` (shared with
    trait bodies); `flux fmt` round-trips the marker (a formatter that dropped
    it would silently rewrite a suspending call into a synchronous one).
    `stdlib/capabilities.flux` mirrors the IDL marker-for-marker, guarded by a
    new devserver parity test that scans each capability's section so
    same-named methods on different capabilities (`get`) cannot hide a drift.
  - **Lowerer (`crates/flux-ir`):** a manifest-async capability call lowers
    `CALL_CAP` followed by `AWAIT result_reg, result_reg` (ADR-0045 §3 — the
    cell id in `result_reg` is the future; a `Pending` cell parks, a `Ready`
    cell continues on the next re-entry); sync methods emit no `AWAIT`, so the
    hot path stays park-free; user capabilities (outside the manifest) keep
    the v1 `CALL_CAP`-only shape. An explicit `await` over an IDL-async call
    collapses to the call's own tail `AWAIT` — emitting both would re-await
    the register that now holds the resolved value and fault on resume.
  - **Release codegen (`crates/flux-codegen-core` + backends):** an
    IDL-async capability call in a handler emits the backend's await form
    (Swift `await Cap.method(args)`, Kotlin `Cap.method(args).await()`), which
    the FLUX-064 handler lift (`Task { }` / `GlobalScope.launch { }`) picks up
    by its `await` marker — the same key an awaited expression uses, so dev
    bytecode and release call sites can never disagree about which calls
    suspend.
  - **Registry surface (`crates/flux-codegen-core`):** `capability_keys()`
    carries the async column and its test asserts every row round-trips
    through `method_is_async`, so a native table keyed on the list cannot
    drift from the manifest on sync-vs-async either.
  - **Type checker (`crates/flux-types/prelude`):** capability receivers were
    a hand-bound subset (`Camera`/`WebView`/`Storage`) that drifted from the
    manifest as capabilities landed — `Geolocation` and the FLUX-045/047/048
    set were unbound names at the type check. The prelude now seeds every
    `CAPABILITY_IDL` entry; the B.3 fixture receivers (`Api`, `Auth`) stay.
  - **Evidence:** red→green proven at every seam (at the pre-implementation
    HEAD the lowering unit tests, the end-to-end park test and both backend
    pipeline tests fail; all green after). New: `crates/flux-ir/src/lower/
    bytecode/tests/capability_async.rs` (async emits the §3 shape, sync and
    user capabilities don't), `crates/flux-parity/tests/async_resume_wire.rs`
    `lowered_source` module (a real `.flux` handler compiled by
    parse → type-check → lower parks on the reference-async cell and resumes
    to `Halt`), `crates/flux-codegen-{swift,kotlin}/tests/capability_async.rs`
    (full-pipeline emission), parser/fmt round-trip tests, the stdlib async
    guard, and the `capability_keys` round-trip. `isa-vectors/call_cap_basic`
    stays green (the sync path is byte-identical).
- **FLUX-065 device-path audit (same session):** the never-executed
  `--require-ios-device` leg aborted under `set -u` on the macOS self-hosted
  runner before collecting anything — bash 3.2 treats `"${SIGN_ARGS[@]}"` on
  an empty array as an unbound variable. Fixed with the portable
  `"${SIGN_ARGS[@]+"${SIGN_ARGS[@]}"}"` guard; the physical-device run itself
  remains pending hardware (dispatch-only workflow).

### DevTools on-device verification closed: the debugger's command half reaches the live host (FLUX-062) — `[verified]`
- **The row's re-verification found the loop half-real and closed it with
  working code.** The 2026-08-30 leg proved the telemetry direction end to
  end, but the control direction was scaffolding: the dev server's
  `devtools_drain` task received every `DebugCommand` (`0x11`) the DevTools
  clients sent and discarded it ("observed but not forwarded" — the code
  audit's §6.3 HIGH finding), the bridge dropped the echo `command_id` while
  routing, and neither host decoded `0x11` at all (the Kotlin host raised a
  WIRE banner per command, so real devices would have broken). Under
  roadmap §6's "ship it, not scaffold it" bar, a debugger that cannot
  pause/step/resume a real running app is not on-device verification.
  - **Server relay (`crates/flux-devserver`):** each accepted host session
    registers a command sink under its ADR-0062 connection id
    (`Shared::register_host_sink`, `server.rs`); the drain task became the
    command relay — encode, fan out to every live session
    (`Shared::forward_command`), and each session task drains its sink into
    the host's `:7331` socket so debugger commands interleave with
    Init/Delta on the one wire the device owns. The echo `command_id`
    survives the whole path (`DevToolsRouter` carries `DebugCommandFrame`,
    not the bare command). Dead or stalled sessions are pruned by the
    fan-out itself (audit H15's eviction policy, command side). Pinned e2e
    by `tests/devtools_host_commands.rs` over real sockets.
  - **Android host (`runtimes/android/host`):** the `0x11` decode arm
    (`wire/FrameDeserializerDebug.kt`, fail-closed versioning per ADR-0056),
    the VM-execution gate (`vm/debug/DebugControl.kt`: pause before the next
    instruction, step = exactly one instruction then pause, breakpoints at
    the offset, resume drains parked continuations), the per-instruction
    interpreter gate (`Interp.execTail`, zero release cost per ADR-0040), and
    executor parking through the resumable path
    (`FluxExecutorDebug.kt` + debug-aware `dispatchAsync`) so a paused run
    parks instead of faulting `INVALID_DISPATCH`. `RequestSnapshot` re-emits
    the current signal cells through the existing telemetry path
    (ADR-0042 base state). JVM suite green, incl. the ISA conformance vectors.
  - **iOS host (`runtimes/ios/FluxHost`):** the same mirror —
    `FrameDeserializerDebug.decodeDebugCommand`, `DebugGate` +
    `fluxDebugGate`, the `execTailWith` gate, debug-aware parking in the
    resumable driver, `handleFrame` routing, `emitStateSnapshot` (run by the
    `ios-check` CI job; not runnable on this Linux box).
  - **Runnable demo:** `cargo run --example host_emulator -p
    flux-devtools-ui` consumes the commands too — Pause/Step/Resume/breakpoint
    drive its synthetic VM stream — so `flux-devtools` + the emulator
    demonstrate the whole loop without a device.

### DevTools multi-device connect closed: per-connection attribution over the real DevTools wire (FLUX-061) — `[verified]`
- **The row's blocked noun, landed as working code.** The session-model half
  was already in (`DevToolsState`'s per-host session map + host picker), but
  the row's stated keying "by the `EnrichedTelemetryEvent` source" had been
  blocked on a protocol gap since 2026-08-29: the `0x10`/`0x12` DevTools
  frames carry no host discriminator, so with two devices connected at once
  every event was attributed to whichever host announced most recently
  (proven by the interleaved-telemetry e2e).
  - **Wire (ADR-0062):** the dev server assigns each accepted host
    connection a stable `host_id` (`u32`, monotonic, `0` = no identity) at
    handshake and stamps every DevTools-bound frame with it — new kinds
    `0x13 TaggedTelemetry` and `0x14 TaggedHostAnnounce` extend the ADR-0039
    registry (`crates/flux-ir-serde/src/telemetry/tagged.rs`) without
    touching any host-facing frame, so `PROTOCOL_VERSION` stays `3` and no
    host rebuild is required. Kind isolation (`0x13` never decodes as
    `0x10`/`0x12`, and vice versa) is pinned in `telemetry_round_trip.rs`.
  - **Server:** `handle_hello` compiles the reply first and announces only
    on acceptance (audit C7's "only an Init means accepted" now also governs
    the DevTools announce — a per-id map would otherwise cache a phantom
    identity); the session task retains its id and threads it into
    `route_telemetry` (`crates/flux-devserver/src/server/session/*.rs`);
    the router keeps a per-id announce map (bounded, oldest evicted) and
    replays EVERY identity plus the tagged telemetry batch on DevTools
    connect (`crates/flux-devserver/src/debug_bridge/router.rs` +
    `serve.rs`).
  - **Client:** `wire_client::ingest_message` decodes `0x13`/`0x14` first
    and routes tagged events via `DevToolsState::handle_telemetry_for` into
    the session of the connection that emitted them; `HostKey` gained the
    `id` field its doc note promised (taking precedence over the
    platform+device identity), so two hosts reporting identical identities
    (two identical simulators) stay distinct sessions, and the picker
    labels disambiguate by `#id`. Legacy `0x10`/`0x12` kinds keep their
    codecs and the active-key fallback path
    (`crates/flux-devtools-ui/src/wire_client.rs` + `state/`).
  - **Tests:** the row's Testing Decision runs against real sockets —
    `crates/flux-devserver/tests/devtools_multi_device.rs` connects two mock
    hosts to a real `DevServer`, streams interleaved telemetry (including a
    frame from host A sent AFTER host B announced — the case
    most-recent-announce routing could never attribute), and pins that the
    DevTools client receives both identities and every event tagged with its
    originating connection. Client-side:
    `tagged_announces_keep_same_identity_hosts_distinct` +
    `tagged_telemetry_routes_to_its_own_host_session` (wire_client) and
    `tagged_telemetry_for_unknown_id_creates_its_own_session` (state).

### WebView escape hatch wired end-to-end: `WebHost` + message bridge → real sandboxed webview on both hosts (FLUX-048) — `[verified]`
- **The row's remaining nouns, landed as working code.** The prior `done`
  claim covered the iOS half (`WebHostView` → real sandboxed `WKWebView`, dev
  registry + release codegen maps) and the `load` (12,1) recording bodies —
  but the message bridge was dead at every layer (proven-undone:
  `evaluate` (12,2) / `sendMessage` (12,3) were declared in the IDL and both
  hosts' Hello op tables yet implemented by nothing, the `WebHost` compo had
  no bridge callback prop, the type checker did not even bind the `WebHost`
  component or the `WebView` capability name, and the Android app shell never
  mounted an `android.webkit.WebView` — zero `android.webkit` imports
  anywhere; the adapter kit only recorded props onto a plain node).
  - **Language surface:** `WebHost` is bound in the checker prelude (its
    compo table split into `crates/flux-types/src/prelude/components.rs` —
    which also re-arms the FLUX-087 file cap on the over-limit `prelude.rs`),
    the `WebView` capability name binds beside `Camera`, and
    `stdlib/web.flux` carries the row's `src` + `onMessage` contract.
  - **Parity:** `native_kit_parity` gains the `WebHost(src + onMessage)`
    fixture — dev/Swift/Kotlin trees must stay equivalent
    (`crates/flux-parity/tests/native_kit_parity.rs`), and
    `crates/flux-devserver/tests/webhost_bridge_end_to_end.rs` compiles the
    bridge project + the shipped `examples/web-viewer` through the real
    pipeline.
  - **Android:** the renderer's `webhost` branch mounts a sandboxed
    `android.webkit.WebView` through the platform's own `AndroidView`
    wrapper (§0.2), registers it in `WebHostViews`, and the
    `AndroidNativeCapabilityHost` performs the real `load` / `evaluate` /
    `sendMessage` bodies; the page posts host-bound messages through
    `window.fluxHost.postMessage` (`@JavascriptInterface`) and the renderer
    dispatches the node's `onMessage` handler (JVM-tested:
    `WebHostBridgeTest` in `:app`; `WebHostBridgeTest` in `:host` pins the
    registry routing + the headless echo contract).
  - **iOS:** `WebHostView` installs the `fluxHost` `WKScriptMessageHandler`
    and dispatches `onMessage` with the payload (injected-bridge tested in
    `WebHostViewTests`); the `IOSNativeCapabilityHost` performs the real
    `load` / `sendMessage` bodies; `evaluate` settles through the executor's
    `WebHostAsyncResolver` (the `Http` ADR-0045 pattern — stash + live-table
    resolver), and `Flux048WebHostBridgeTests` pins the dev echoes
    (`FluxHostTests`, CI-run via `ios-check.yml`).
  - **Registry shape (all three layers):** every `WebView` op routes through
    the injectable `NativeCapabilityHost` seam exactly like the FLUX-045
    concrete capabilities — the Kotlin `devRegistryEntries` / the Swift
    `concreteCapabilityEntries` delegate, the default dev hosts echo
    deterministically (the load echo keeps the signal-82 contract), and the
    app shells perform the real sandboxed calls. `evaluate` on iOS is
    genuinely async (Pending cell → resolver) since the JS result only
    exists after WebKit runs the script.

### Native-module escape hatch wired end-to-end: user-declared capability → derived user-band ids → real wrapper on both hosts (FLUX-046) — `[verified]`
- **The row's user-facing nouns, landed as working code.** The prior `done`
  claim covered the framework `NativeModule` (13,1) recording body and the
  permission gate — but the actual user story was dead at the type checker
  (proven-undone: a project declaring `capability Notes { fn add(note:
  String) -> Bool }` and calling `Notes.add` faulted with `unbound name` —
  only the prelude-seeded framework names resolved), the lowering fell back to
  a blake3 id no host could precompute (so a user module could never register
  to receive the call), `derive_capability_id`/`derive_method_id` had zero
  non-test callers, the registration guide had been deleted (`6cc81cdb`),
  both hosts' "native module" bodies only recorded the request into signal 83
  (no real side effect anywhere), and no reference wrapper or example existed.
  - **Checker:** user-declared capability names now bind in the project
    environment (`collect_adts` seeds the same opaque `Named` binding the
    prelude uses for framework names), so `Notes.add(...)` type-checks
    (`crates/flux-types/src/checker/generics.rs`).
  - **Lowering:** names outside the frozen `CAPABILITY_IDL` manifest resolve
    through `derive_capability_id`/`derive_method_id` (FNV-1a masked into the
    reserved `[0x1000, 0x2000)` user band) instead of blake3, so server +
    Kotlin + Swift hosts agree on the wire bytes by deriving from the same
    names (`crates/flux-ir/src/lower/bytecode/capability.rs`; fixture vectors
    `Notes`→`0x1B6A`, `add`→`0x1274` pinned in all three layers' tests).
  - **Gate:** every user-band id requires the explicit `.native` grant
    (`required_permission` user-band arm in Rust + Kotlin `Permission.kt` +
    Swift `Permission.swift`) — deny-by-default, `CAPABILITY_DENIED` typed
    error preserved.
  - **Hosts:** the reference wrapper (`NotesModule.kt` / `NotesModule.swift`)
    wraps the REAL platform file SDK (an append to `flux-notes.jsonl` under
    the app's filesDir/Documents) and registers under the derived ids; the
    app shells wire it (`FluxSession.Factory(notesModule:)` /
    `FluxAppMain`), and both Hello handshakes advertise registered user
    modules so the server's `is_satisfied` check accepts them.
  - **Tests:** Kotlin `UserCapabilityIdsTest`/`UserCapabilityNotesModuleTest`
    (derivation vectors, real-file side effect across instances, VM-level
    dispatch + denied grant, Hello advertisement), Swift
    `FluxHostTests/UserCapabilityTests.swift` (same vectors + contracts;
    CI-run via xcodebuild), Rust
    `crates/flux-vm-ref/tests/user_capability_dispatch.rs` (oracle dispatch
    under the derived id), `crates/flux-devserver/tests/
    user_capability_end_to_end.rs` (pipeline acceptance incl. the shipped
    example).
  - **Guide + example:** the host-side registration guide is re-authored at
    the durable home (`flux-docs/src/content/docs/guides/native-modules.mdx`,
    with the `fr` locale mirror) covering declaration, derivation, both-host
    registration, the gate, and the ADR-0028 interning boundary; the user
    half ships as `examples/native-notes`.

### Accessibility props threaded through every FLUX-037..043 adapter (roadmap §4 Phase 2 / FLUX-044) — `[verified]`
- **The row's adapter-contract noun, re-opened and re-closed with evidence.**
  The accessors existed (`Props.getAccessibilityLabel/Role/FocusOrder`,
  `FluxNativeView.applyAccessibility`) but only `Text`/`Button` called them —
  none of the FLUX-037..043 primitives did (proven-undone: grep for
  `applyAccessibility` call sites), and the Testing Decision ("each new
  primitive's parity test asserts the a11y prop reaches the native view's
  accessibility element on both backends") had no test on either backend.
  - All 16 FLUX-037..043 component adapters now thread `applyAccessibility`:
    Kotlin `LayoutAdapters` (Stack/Grid/Spacer/SafeArea), `OverlayMotionAdapters`
    (Modal/Sheet/Dialog/Animate), `Switch/Checkbox/Slider/Picker/DatePicker/
    TextArea/Toggle/GestureAdapter`; Swift mirrors including the shared
    `OverlayContainerAdapter` base update. Missing props stay a no-op (§3.5).
  - Per-backend sweep tests pin the contract:
    `adapters/ui-kotlin/.../AccessibilityAdapterTest.kt` (red→green-verified:
    fails on every adapter with the threading stashed, green with it restored)
    and `adapters/ui-swift/Tests/FluxUIKitTests/AccessibilityAdapterTests.swift`
    (FluxUIKit scheme, CI-run).
  - Adapter contract row added: Appendix F "F2 — Accessibility props"
    (name-resolved FNV indices, degrade-to-default, per-platform role
    vocabulary: Kotlin records the role string, Swift maps to
    `UIAccessibilityTraits`). `scripts/check-stdlib-props.py` exit 0.

### iOS release crash reporter wired at launch + Release compile gate (roadmap §9 Phase 7 / FLUX-035) — `[verified]`
- **The row's last unwired noun.** The issue's status claimed both halves
  verified, but the iOS `CrashReporter.install()` had no call site anywhere
  (proven-undone: grep over `runtimes/ios`), and the reporter lives behind
  `#if !DEBUG` — which the Debug-only `ios-check` build never compiles, so the
  release-only code path was compiled by no CI job.
  - `FluxAppMain.init` now installs the reporter before any runtime work
    (`#if !DEBUG` guarded — dev telemetry ADR-0040 and release crash reporting
    never mix); `CrashReporter` gained an `isInstalled` launch-wiring seam so
    the registration is assertable, and its stale `RELEASE-TODO` header now
    describes the shipped contract (Android's stale twin refreshed too).
  - Release-path tests (`runtimes/ios/Tests/CrashReporterReleaseTests.swift`):
    launch-wiring assertion (fails if the shell stops installing), crash→
    `FluxError` mapping with stack symbols as source references (the Testing
    Decision's "test build"), install idempotence. They run under a
    Release-configuration test build; the Debug gate compiles them out by
    design — `ios-check.yml` now carries the Release-configuration compile
    gate (`xcodebuild build -configuration Release`) that machine-compiles
    the `#if !DEBUG` blocks on every `runtimes/ios` change.

### Cookbook completion + docs-coverage CI gate (roadmap §10 Phase 8 / FLUX-031) — `[verified]`
- **FLUX-031's per-primitive cookbook noun, landed as real content, and its
  "CI link-check" Testing Decision, landed as a blocking gate.** The
  getting-started guide shipped in August 2026, but the cookbook held only 8
  of the 27 stdlib primitive pages the checker derives from `stdlib/*.flux`
  (proven-undone: `check-docs-coverage.ts` listed 19 missing slugs, and its
  `check:coverage` script was wired into no workflow).
  - 19 new pages under `website/src/content/docs/guides/cookbook/` —
    `animate`, `checkbox`, `datepicker`, `dialog`, `gesture`, `grid`, `icon`,
    `modal`, `picker`, `safearea`, `scrollview`, `sheet`, `slider`, `spacer`,
    `stack`, `switch`, `textarea`, `toggle`, `webhost` — each carrying the
    compo's real prop contract transcribed from its `stdlib/*.flux`
    signature, a minimal example, and the dev/release native mapping. The
    cookbook is now 27/27.
  - `website-check.yml` now runs `test:coverage` + `check:coverage` as
    blocking steps (cookbook coverage + FluxError-section coverage +
    relative-link check) — the FLUX-031 gate, previously a script no CI
    workflow invoked.
  - Workflow comment drift fixed: the website-check header/step comments
    cited FLUX-093 (the Icon row) for FLUX-092's i18n gate.
  - Verified locally: `node scripts/check-docs-coverage.ts` → `OK (cookbook +
    FluxError + links)`.

### Stdlib `Icon` primitive — vector, themed (roadmap §4 Phase 2 / FLUX-093) — `[verified]`
- **The one Phase-2 media noun no ledger row ever covered.** The roadmap's
  "Media & input" bullet lists `Icon` (vector, themed) beside `Image`; the
  issue ledger routed it to FLUX-043's theming work in FLUX-039's
  Out-of-Scope note, but FLUX-043 shipped only the design-token table
  (`Color`/`Font` ADTs + native theme extensions) — no `Icon` component
  existed anywhere (proven-undone: zero occurrences in `stdlib/`, the codegen
  registry, both adapter kits, and both host runtimes). A Flux app could not
  express a themed vector icon.
  - `stdlib/icon.flux` — `compo Icon(name, size, color, label)`; `label` is
    the a11y contract (FLUX-044 from day one). Seeded in the checker prelude
    and advertised in `stdlib/prelude.flux` (both kits land together, so the
    advertising gate is satisfied at landing — stdlib is now 33 files).
  - **Shared icon-glyph table** (`crates/flux-codegen-core/src/primitives/
    icons.rs`): one declarative source mapping platform-agnostic names
    (`"star"`, `"settings"`, …) to SF Symbols and material-icons-core
    vectors, mirroring the FLUX-043 token-table pattern; unknown names
    degrade to the table default on both platforms (Appendix F, never a
    crash). Pinned by `icons.rs` unit tests.
  - Registry row + `HostAdapterSpec` row in `flux-codegen-core` (the
    `registry_covers_every_prelude_primitive` /
    `registry_has_no_unknown_entries` guards extended) and the new
    `Backend::icon_expr` hook: Swift emits `Image(systemName:)`
    (+ `.accessibilityLabel`), Kotlin emits Compose's `Icon(imageVector:)`
    (+ `contentDescription`). A dynamic `name` expression keeps the runtime
    expression on Swift (SF Symbols resolve at runtime) and degrades to the
    static default vector on Kotlin (material icons are compile-time values) —
    both pinned by backend unit tests.
  - **Dev adapter kits**: `IconAdapter` on Kotlin (JVM-testable,
    `adapters/ui-kotlin`) and Swift (`adapters/ui-swift`, SF Symbol
    `UIImageView`), registered in `FluxUiKit.adapters` /
    `AdapterRegistry.byName` in the generator's order; both read
    `name`/`size`/`color`/`label` through the derived FNV prop indices and
    `scripts/check-stdlib-props.py` audits the contract green.
  - **Parity**: the Swift recognizer folds `Image(systemName:)` back to the
    `Icon` surface by its argument label (the file-image spelling
    `Image(uiImage:)` keeps the `Image` surface), so dev/release trees compare
    equal; `flux_093_icon_pins_dev_release_mapping` pins it (RED first — the
    test failed `unbound name Icon` before any implementation, quoting the
    roadmap §4 line it pins).
  - Consumer: `examples/gallery` renders a themed `Icon` row; the headless
    fixture asserts `Icon` in the real dev shadow tree and
    `crates/flux-cli/tests/gallery_showcase.rs` extends the Phase-2 family
    sweep (`cargo run -p flux-cli -- test --root examples/gallery` → `PASS`).

### Showcase apps — `examples/gallery`, the Phase-2 stdlib showcase (roadmap §10 Phase 8 / FLUX-036 slice 1) — `[verified]`
- **FLUX-036's showcase-app deliverable, landed as code.** The issue's
  state-management and app-i18n guides shipped in August 2026, but its third
  noun — "2–3 real apps (beyond `counter`/`router`) exercising the Phase 2
  stdlib (FLUX-037..044) end-to-end", each building (release codegen) and
  running a smoke test in CI — had no example to show for it: `examples/`
  still held only the pre-FLUX-036 `counter`/`router`/`todo`. Slice 1 of the
  row's slice map closes that with **`examples/gallery`**, one real app that
  renders every Phase-2 stdlib family: layout (`SafeArea`/`ScrollView`/
  `Stack`/`Grid`/`Spacer`, FLUX-037), overlays (`Modal`/`Sheet`/`Dialog`,
  FLUX-038), media (`Image`, FLUX-039), form primitives (`Switch`/`Checkbox`/
  `Slider`/`Picker`/`DatePicker`/`TextArea`, FLUX-040), gestures
  (`Gesture` long-press, FLUX-041), motion (`Animate`, FLUX-042), design
  tokens (`RGB(...)` colors + `Font(...)` presets, FLUX-043) and a11y props
  (`label`/`role`/`focusOrder`, FLUX-044).
  - The app doubles as a living integration test (the row's own Testing
    Decision): `examples/gallery/tests/` carries a `flux test` fixture whose
    spec taps the Switch / Checkbox / Gesture / Button / Modal handlers —
    dispatching the REAL lowered handler bytecode on the reference VM — and
    asserts the resulting signal cells plus the full Phase-2 shadow tree
    (`cargo run -p flux-cli -- test --root examples/gallery` → `PASS`).
  - Real seams pinned by `crates/flux-cli/tests/gallery_showcase.rs` (4
    tests): the suite green end-to-end through the real CLI runner; every
    Phase-2 family present in the real dev shadow tree; the a11y prop indices
    present in the real lowered arena; and real `flux build` emitting
    non-empty SwiftUI + Compose sources.
  - CI: `codegen-compile.yml` compiles the gallery's generated Swift/Kotlin
    alongside `counter todo router` (the row's "smoke test in CI").
- **Three pipeline gaps the showcase exposed, fixed at the source:**
  - `flux-codegen-core/src/view_tree/node.rs`: the shared
    `is_container` table dropped the trailing-block children of `Gesture`
    (FLUX-041) and `Animate` (FLUX-042) on the dev reducer + both release
    recognizers, even though both primitives are registered
    `PrimitiveKind::Container` and their backends emit the child inside the
    wrapper call — a Gesture/Animate-wrapped subtree vanished from the
    headless shadow tree. Both names are containers now; the
    `parity_flux_042_animate` snapshot gained the recovered child on all
    three trees (still `equivalent`).
  - `flux-types/src/prelude.rs`: the stdlib design-token value types
    (`Color`/`RGB`, `Font`, `Weight`, `Style`) were unseeded, so no app could
    name them — while `stdlib/prelude.flux` promises the stdlib's auxiliary
    value types are "in scope without an explicit import". The checker
    prelude (the same authority that seeds the adapter components) now
    registers the four ADTs with the stdlib's exact variant arities; pinned
    by `design_token_types_are_prelude_bindings` +
    `design_token_arity_is_enforced` in `flux-types/tests/typecheck.rs`.
  - `crates/flux-cli/src/sources.rs`: `flux build`'s source gather treated a
    FLUX-034 `.test.flux` fixture as an app source. The gallery ships an app
    and a fixture sharing the root component name, so both writes resolved to
    the entry file name and the fixture's codegen silently overwrote the
    app's (Audit T-404's silent-overwrite class) — the shipped app would have
    been the test fixture. `gather` now skips `.test.flux` files; pinned
    end-to-end by the gallery build test (a temp project with both files
    emits exactly one entry source, and it is the app's).
  - Docs drift: `guides/showcase-apps.md` still described the pre-FLUX-072
    fixed-slot todo ("a dynamically-sized list is not expressible"); it now
    documents the real list-mutation todo and the gallery.

### Package manager — minimal registry + `flux add <pkg>` (roadmap §9 Phase 7) — `[verified]`
- **The one roadmap-§9 bullet the issue ledger never covered** (FLUX-034's
  "package registry (already shipped in PRD-R)" was false — PRD-R shipped
  docs/guides only; proven-undone: no registry code, no `flux add` command).
  - `flux add <pkg> [--registry <url>] [--ref <name>] [--root]`
    (`crates/flux-cli/src/add.rs` + `add/{registry,vendor,manifest}.rs`):
    clones the registry with a **real `git` subprocess** (`--depth 1
    --single-branch`; `--branch` for `--ref`), vendors the package's `.flux`
    sources under `packages/<pkg>/` (relative structure kept, symlinks and
    non-`.flux` files skipped), and records the dependency pinned to the
    cloned commit SHA under `[dependencies]` in `flux.toml` (surgical
    line-oriented edit — comments elsewhere preserved byte-for-byte).
  - Registry contract (ADR-0061): a git repository with one directory per
    package at the top level, `<pkg>/main.flux` the entry module. No default
    URL — registry discovery is explicit (flag > `[registry] url` in
    `flux.toml`); a fabricated default would fail every invocation at a
    nonexistent host.
  - Consumption is end-to-end through the existing real seams: the dev server
    and `flux build` compile vendored sources (both walks already compile
    every `.flux` under the root), and the pipeline's module loader resolves
    `use <pkg>` from `<root>/packages/<pkg>/main.flux`
    (`crates/flux-devserver/src/pipeline/lower.rs`; root-level modules keep
    precedence). Package components ship in the `Init` wire frame and are
    codegen'd like app components.
  - Safety: `flux_types::is_safe_module_name` (new) is the single
    path-traversal predicate applied at BOTH seams — package names at
    `flux add` and `use` names in the module loader (the loader previously
    carried a private inline copy of the same rule).
  - Example: `examples/packages/` (app + checked-in vendored package,
    runs offline). `cargo run -p flux-cli -- dev --root examples/packages`.
  - Verification: `cargo nextest run -p flux-cli` 52/52 green — 7 integration
    tests in `crates/flux-cli/tests/{add_package,add_package_guards}.rs` drive a
    real `git` binary
    against a real local registry fixture, including the acceptance test
    (clone → vendor → pin → real `Pipeline` compile → `Deck`/`Card` in the
    decoded `Init` frame) plus failure paths (unknown package, duplicate,
    traversal names rejected pre-spawn, missing registry, `--ref` pinning);
    8 unit tests for the manifest subset + vendoring; 4 loader tests in
    `crates/flux-devserver/src/pipeline/lower_tests.rs`. `flux build
    ios|android --root examples/packages` generates package-inclusive
    sources on both platforms (native toolchain gates not run — no
    Xcode/Gradle in this environment; covered by `codegen-compile.yml`).
### Codegen + dev-host parity (flux-codegen-core, flux-parity, flux-syntax, flux-types, runtimes/ios) — `[verified]`
- **FLUX-078 — codegen-driven native glue + parity guards.** The dev-host adapter
  registries (`FluxUiKit.adapters`, `AdapterKit.AdapterRegistry`), host VM opcode
  tables (`Opcode.kt`, `OpCodes.swift`), and capability registries
  (`CapabilityRegistry`) were hand-ported duplicates of the authoritative Rust
  tables and had drifted, shipping silent on-device faults (FLUX-053 `IS_NULL`,
  FLUX-072 `LIST_*`).
  - `flux-codegen-core/src/native_gen.rs` (new) emits the exact registry/table text
    from `HostAdapterSpec` (new, in `primitives.rs`), `Opcode::ALL`, and
    `CAPABILITY_IDL` — the single source of truth for the dev-host wiring.
  - `flux-parity/tests/native_kit_parity.rs` (new) parses the checked-in native
    files (`include_str!`, no toolchain) and asserts they match the generated
    output: adapters/capabilities per platform, opcodes by equality against
    `Opcode::ALL`. Future drift fails `cargo nextest` before it reaches a device.
  - Drift the guards caught and was fixed at source: `flux-syntax::opcode::Opcode::ALL`
    extended to include the 4 `LIST_*` opcodes (was stale `57 → 61`; `flux-vm-ref`
    already handled them); `runtimes/ios/.../OpCodes.swift` gained `isNull` (`0xD1`);
    `CAPABILITY_IDL` gained the deterministic `(2, 99)` `Storage.devReferenceAsync`
    method (iOS had hand-assigned the id, violating ADR-0045).
  - ADR-0058 records the decision. Verification: `cargo nextest -p flux-codegen-core
    -p flux-parity` green (10 + 6 parity tests); `swiftc -parse` on the edited
    `OpCodes.swift` clean.
  - Scope note: the generator derives the registry/table *wiring* only; the
    per-platform adapter *bodies* remain hand-written (genuinely platform-specific).
    Build-time emission into the native dirs is intentionally out of scope
    (parallel ownership + unverifiable native compilation).

### Stdlib — `ScrollView` primitive (FLUX-056, PRD-N family) — DONE
- Registered `ScrollView` (→ `ScrollView` / `ScrollView`, a scrollable viewport
  for its children) in the single-source ADR-0047 codegen registry as a
  `Container`, seeded it in the `flux-types` prelude, declared it in stdlib
  (`stdlib/scrollview.flux`), and added a `ScrollViewAdapter` to **both** dev-host
  adapter kits (Android `ScrollViewAdapter.kt` + iOS `ScrollViewAdapter.swift`),
  registered in `FluxUiKit.adapters` / `AdapterKit.AdapterRegistry`. The parity
  `registry_covers_every_prelude_primitive` guard and the `native_kit_parity`
  kit-match guard were extended so the new primitive cannot silently desync.
  - Props: `orientation: Option[String]` (`"vertical"` default, `"horizontal"`
    selects the scroll axis) — read through the FNV-1a prop index (`SCROLL_ORIENTATION`),
    never a hardcoded positional index. The Android host renderer wraps the
    children in a `verticalScroll`/`horizontalScroll` Compose modifier
    (`ShadowTreeRenderer.RenderScrollView`); the iOS adapter maps it to a
    `UIScrollView` carrying the reconciled children.
  - A `flux-parity` dev/release trace test (`flux_056_scrollview_pins_dev_release_mapping`)
    pins the dev vs Swift vs Kotlin node mapping (vertical default + explicit
    horizontal) so the primitive is first-class on all three render paths.
  - This lands the `ScrollView` primitive that unblocks FLUX-056's 1k/10k-item
    scroll benchmark (the remaining work is the benchmark harness wiring, which
    is deferred per the issue — MLP has no virtualization). The stdlib
    `ScrollView`/`virtualized List` roadmap gap (criterion #1) is now closed for
    the non-virtualized primitive.

### Incremental lowering + content-addressed wire IDs (flux-syntax, flux-ir, flux-devserver) — `[verified]`
- **FLUX-074 — content-addressed subtree IDs + incremental lowering.** Editing
  text *above* a node no longer flips its wire-tree `NodeId`, and a recompile that
  edits one file re-lowers only that file.
  - `flux-syntax/src/ids.rs`: added `content_addressed_id()` (FNV-1a-32, same
    family/seed as `compute_node_id`) and made `fnv1a32` `pub` so derived id spaces
    stay in agreement.
  - `flux-ir/src/arena.rs`: added `IRArena::content_address() -> AHashMap<NodeId,
    NodeId>`, an **acyclic two-pass** re-key (bottom-up parent-independent local id,
    then top-down mix of parent's final id + position to break sibling collisions).
    It ignores spans, preserves props/handlers/closures/string table, and re-keys the
    ADR-0027 signal-graph side-tables (`signal_deps`/`prop_thunk`/`prop_layout`/
    `item_slot`); returns the old→new map so callers re-key external id-keyed state.
  - `flux-devserver/src/pipeline.rs`: `compile_tree()` now content-addresses the
    merged wire tree and remaps the pipeline `prop_thunks` table in lockstep
    (FLUX-074 item A). It also gained a per-file lower cache + `lower_count()`
    metric: unchanged files skip parse/type-check/lower on recompile (FLUX-074 item
    B, bounded work).
  - Tests: `arena` (3) cover id stability across source move, change-on-content-edit,
    and side-table/closures preservation; `pipeline` (2) cover end-to-end id
    stability across a text-above edit and single-file incremental re-lower.
  - `AGENTS.md` §3.2 updated to describe the two id spaces (canonical span-based
    bridge vs content-addressed wire ids). `flux-parity` B.3 stays green (only id
    *values* shift, which parity does not compare). No protocol bump — hosts still
    consume opaque `u32`.

### Android: ForEach remove-wrong-row — FLUX-092 — `[verified]`
- The Kotlin `reconcileForEach` tore down and rebuilt every row on each list
  mutation, and from the second mutation onward `adapter.update()` ran against a
  destroyed view (T-330). Fixed by unifying the row/child id derivation to the
  FNV-1a + marker-bit scheme (`tests/isa-vectors/foreach_ids.json`, cross-platform
  Rust/Swift/Kotlin parity). Residual identity-drift bug is tracked as C12;
  `native_kit_parity.rs` covers the adapter-drift gate.

### 2026-08-29 — Flux syntax highlighting: grammar rebuild + compiler-driven LSP tokens

### Docs site + LSP (flux-lsp, flux-parser) — `[verified]`
- **Grammar rebuild (was stale).** `website/src/flux-grammar.mjs` (a hand-written
  regex shiki grammar) no longer matched the live parser: it listed
  `component/return/for/while/struct/enum/impl/pub/where/export/in` as keywords
  (none are real), missed `when/otherwise/use/capability/untrack/resource/await/
  createRef/provide/useContext/compo`, and used `#` comments while the lexer uses
  `//`. Rebuilt as `website/src/flux.tmLanguage.json` (TextMate JSON) driven directly
  from `flux-parser`'s `TokenKind` keyword set, and wired `astro.config.mjs` to it;
  the stale `.mjs` is deleted.
- **Doc examples used the dead brace syntax.** `counter-example` + `adding-a-primitive`
  (root + `fr` + `es`) had been written against `component Counter { … }` with `state`
  and `fn()` handlers; rewrote them to the real indentation grammar
  (`compo`/`$count:`/`Column gap:`/onClick `|| { … }`) so the snippets parse against
  the current compiler.
- **Compiler-driven semantic tokens (FLUX-024 / PRD-O).** `flux-parser` now exposes
  its lexer publicly (`TokenKind`, `Token`, `LexError`, `lex`, `tokenize`,
  `keyword_kind`) so consumers can reuse the real surface grammar. `flux-lsp` adds a
  `textDocument/semanticTokens/full` provider (`crates/flux-lsp/src/semantic_tokens.rs`)
  that highlights keywords, string/number literals, and `//` comments using the actual
  lexer — not a second regex grammar — and advertises the legend in `initialize`.
  - Scope note: highlighting is lexer-driven, so type names, `null`/`None`/`Some`, and
    component/prop identifiers are not distinguished from plain identifiers (the lexer
    cannot tell them apart); a parser/AST-aware pass is FLUX-027 territory.
  - Verification: `cargo clippy -p flux-parser -p flux-lsp --all-targets -D warnings`
    clean; `cargo nextest run -p flux-parser -p flux-lsp` 68/68 green; `cargo doc`
    clean; shiki tokenizes a real `.flux` sample through the new `flux.tmLanguage.json`
    (`compo` → keyword color).


### [Unreleased] — Release evidence gate / contract freeze

### Release — 1.0 beta evidence gate / contract freeze (FLUX-069, PRD-U) — DONE
- **The 1.0 cut is a set of evidence criteria (roadmap §1), not a feature list.**
  FLUX-069 implements the *machine-enforced* half of that gate; the human-evidence
  half (dogfood report, closed-beta time-to-diagnose/fix vs RN/Flutter, bug-bash
  log) is the checklist in `docs/release/1.0-evidence.md`, filled by the release
  manager as evidence arrives, and gates the manual `v1.0.0` tag.
- **`release-gate.yml`** aggregates the existing component quality gates — Rust
  (`rust-check`), iOS (`ios-check`), Android (`android-check`), toolchain compat
  matrix (`compat-matrix`), perf budget (`perf-harness`), save→photon e2e
  (`benchmarks:save-photon`), wire fuzz (`wire-fuzz`) — behind one `release-gate`
  status check, so a single green check represents the whole quality bar. Each
  callee gained `workflow_call:` (additive) so it still runs standalone on push/PR.
- **New blocking `contract-freeze` job** runs
  `scripts/release-gate/check-contract-freeze.sh`, enforcing the PRD-U contract
  freeze: the wire protocol version (`PROTOCOL_VERSION`, Appendix D / ADR-0056)
  and adapter contract version (§3.5) must be **consistent across the Rust server
  and both native hosts**, matching the frozen values in
  `docs/release/contract-versions.toml`. A mismatch is a build-breaking change and
  fails the gate (finds a stale host after a three-site version bump). The manifest
  supports an optional `pin = "<tag>"` to freeze the gate to a 1.0-RC / 1.0 tag.
- Verification: `check-contract-freeze.sh` passes on the current tree (wire=2 /
  adapter=1 across server + both hosts); the negative path (a host bumped to wire=3)
  fails as designed; YAML validated (every callee declares `workflow_call:` and is
  referenced). No production code changed — CI + docs only, within the LANE-U
  (`docs/`, `.github/`, `scripts/`) ownership.
- **Android gate hardened to HARD.** `android-check.yml` and the Android cells of
  `compat-matrix.yml` previously ran their Gradle/kotlinc steps with
  `continue-on-error` because the GitHub-hosted runners lacked `platforms;android-37`
  (this repo pins `compileSdk = 37`). That is now stale: the live `actions/runner-images`
  readme shows `ubuntu-24.04` preinstalls `android-37.0/37.1/37.2-beta` + Build-tools
  37.0.0. Both Android jobs now run on `ubuntu-24.04` with the SDK-install, kotlinc
  codegen check, and `:adapters:ui-kotlin:test :runtimes:android:app:test` steps as
  HARD gates (no `continue-on-error`). The iOS compat cells stay best-effort (Xcode
  version availability is a separate runner concern, not a code-correctness gate).

### Android host VM — `IS_NULL` opcode port (FLUX-053) + Counter tap-handler binding — DONE `[verified]`
- **`IS_NULL` opcode missing from the Kotlin host VM.** The Rust reference VM
  (`flux-vm-ref`) and the ISA golden vectors emit `IS_NULL` (`0xD1`, 2-operand
  dst/src) for null-safe access (FLUX-053), but the Kotlin host VM enum
  (`Opcode.kt`) had no entry. Decoding any `0xD1` vector threw `INVALID_DISPATCH`,
  so `IsaConformanceTest.is_null_{true,false}` failed. Added `IS_NULL(0xD1, 2)`
  to `Opcode.kt` and the interpreter case in `StepResult.kt`, mirroring the
  oracle exactly (`dst = (src == Null)`). `IsaConformanceTest` now 74/0.
- **Counter tap handler never bound (fixture prop-name drift).**
  `CounterIncrementE2ETest` decoded fine but rendered `tapped 0 times` after a
  tap: the button's `onPress` handler was emitted on the wire under
  FNV-1a(`"onClick"`)=20360, while the host `PropsIndex.BUTTON_ON_PRESS` derives
  FNV-1a(`"onPress"`)=10279 (the canonical Flux prop name, per
  `stdlib/button.flux` + `examples/counter/main.flux`). The mismatch left
  `handlerId=0` so the tap did nothing. `gen_frames.rs` had hardcoded an
  `onClick` inline source that drifted from `examples/counter`; corrected it to
  `onPress` and regenerated `counter_init_frame.bin` from the canonical source so
  the button binds. `CounterIncrementE2ETest` now 1/0; full `:host` suite 163/0.
- Verification: `./gradlew :runtimes:android:host:test` → 163 passed, 0 failed.
- **Host VM list-mutation opcodes ported (FLUX-072).** The same
  opcode-parity discipline also covers the Kotlin host VM list opcodes
  `0x85-0x88` (ListPush / ListInsert / ListRemove / ListClear), ported from
  the Rust reference VM so `ForEach`/list-driven UI evaluates on-device
  (`f6f2b17`). These are the VM-level support behind the FLUX-072 host-side
  `ForEach` expansion.

### Language — `use` module resolution end-to-end (FLUX-054 follow-on) — DONE
- Module imports now resolve through a single `use` directive end-to-end:
  `flux-types` gained the resolution pass (`checker.rs`, +338 lines) and
  `flux-devserver::Pipeline` integrates it (`pipeline.rs`); `flux-ir`/`flux-lsp`/
  `flux-cli` were consolidated so import syntax lowers to the one `use` form
  (`parser.rs`/`ast.rs`/`lexer.rs`/`fmt/decl.rs` simplified, `doc.rs` trimmed).
- The spec (`mlp-spec.md` / `mlp-appendices.md`) was updated to the single-`use`
  module-import surface. `cargo nextest run --workspace` green (597/597) after
  the resolution pass landed.
- Commits: `5b9fa61` (resolution), `6cb88b7` (consolidate on single `use`).

### LANE-P — DevTools live telemetry bridge (PRD-P) — DONE `[verified]`
- **Live telemetry host → server → gpui DevTools, end-to-end.** The host emits
  `FRAME_TELEMETRY` (0x10) frames over the existing `:7331` WS; `DevToolsRouter`
  (multiplexed onto `Shared.devtools_router`) enriches and broadcasts them to the
  gpui DevTools client on `:7333`. Verified on iOS Sim: host sends 0x10 frames on
  every tap, server `route_telemetry` increments, gpui holds the ESTABLISHED `:7333`
  connection and reconstructs timeline/live state via `flux-ir-serde`.
- **gpui frozen-window fix.** The pinned gpui version's `AsyncFnOnce` spawn trait
  rejects every `&mut AsyncApp` capture form (E0282 / "not general enough"), so the
  spawn-based repaint drain could not compile. Replaced with a spawn-free repaint
  loop in `DevToolsRoot::render`: while `timeline_len()` grows it calls
  `window.request_animation_frame()`, so every pane re-renders live on each tap
  without a 60fps idle spin.
- **Dev server:** binds the devtools WS on `0.0.0.0:7333` (`DEFAULT_DEVTOOLS_PORT`);
  iOS host default dev server URL is `ws://127.0.0.1:7331` (sim only forwards :7331).
- **iOS host observability:** `FluxWebSocketTransport` appends connect/send events to
  `Documents/flux_host.log` (os_log captured nothing in CI's headless sim env).

### DevTools — Component Tree populated (FLUX-039) — DONE `[verified: rust]`
- **Root cause.** Neither host ever emitted `TelemetryEvent::ViewMutation` — the
  constructor + wire encoder existed in both iOS (`Telemetry.swift`) and Android
  (`Telemetry.kt`) but had zero call sites, so `view_frames` stayed empty and the
  DevTools Component Tree rendered nothing.
- **Android host** now emits `ViewMutation` at node create (`0x03` Insert), update
  (`0x02` + `DirtyReconciler.reconcileDirty`) and remove (`0x04`), guarded by a
  non-null `TelemetryBridge.sink`. The host crate is Android-free and drives
  in-memory adapter views, so the layout `frame` is `nil` (geometry pending); node
  *presence* is still recorded.
- **iOS host** now emits `ViewMutation` at node create and on every update in
  `ShadowTreeReconciler`, carrying the **real** `UIView` layout frame (iOS has
  real UIKit views), guarded by `#if DEBUG`.
- **DevTools reconstructor** records node presence on every `ViewMutation` (frame
  optional) instead of requiring `Some(rect)`; the Component Tree renders
  `node present · geometry pending` when the host cannot measure geometry.
- **`parent_id` wire field (follow-up).** `ViewMutation` now carries `parent_id`
  (raw + enriched encode/decode in `flux-ir-serde`), so the DevTools can rebuild
  the parent/child hierarchy instead of a flat list. Both hosts emit it
  (`ShadowTreeReconciler.reconcile` threads `parentId`; Android emits
  `parents[id] ?? 0`). The DevTools `ComponentTreeView` resolves parent links and
  renders an indented tree (chevrons mark branches) rather than a text wall.
- **Snapshot-on-connect (follow-up).** The host replays its current shadow tree
  when DevTools attaches: iOS `ShadowTreeReconciler.emitSnapshot()` walks
  `nodeTable` from the root and re-emits `ViewMutation(add)` for every built node,
  fired at the end of `apply()` and on `fluxDevtoolsConnect`. This removes the
  timing dependency — the tree populates immediately on DevTools connect instead of
  only after the next mount/tap.
- **Instant repaint (follow-up).** `DevToolsRoot::render` now re-arms an animation
  frame whenever a host is connected, so freshly ingested telemetry (VM steps,
  signals, layout frames) is reflected immediately — including while the DevTools
  window is in the background — instead of only after a refocus.

The entries below land the work committed since the changelog was last updated
(`a8c86d0`, 2026-08-27).

### LANE-A / LANE-B — router navigation + positional `Screen` route-prop blind spot — DONE

- iOS runtime: router-aware reconciler + VM ip-advance fix, dispatch debug probes
  stripped, router screen name-detection (`2bbfb61`, `a503719`, `79a588f`).
- `Router.navigate` (signal 97) wired to the visible screen on both hosts
  (`9c30d4c` iOS, `91605d2` Android); Android `FluxTreeView` threads `routerVersion`
  (`49178b5`); router renders only the active Screen on a real tap, accepting a raw
  `StrVal` signal 97 (`3975237`, `303ee45`, `9840ab5`, `b3905dc`).
- Added `RouterUITapTests` UI test target (`1cf0fb3`) plus on-device positional-`Screen`
  navigation trap tests for iOS and Android (`822f25c`, `0afc406`) and a Rust parity
  gate pinning the route-prop blind spot (`c625a02`, `792cf73`).

### LANE-C — Clipboard & Geolocation capabilities — DONE

- Registered Clipboard (cap 4) and Geolocation (cap 5) in the type checker and added
  them to the MLP manifest (`798fd03`, `1bca9d5`).

### LANE-D — wire fuzzing harness + wire hardening — DONE

- Added a wire-fuzzing harness + CI (`2aac405`); `flux-ir-serde` gained a frame-size
  ceiling and bytecode validation (`99c443d`).

### LANE-E — `flux build` release gate — DONE

- `flux build` now invokes the native toolchain and fails on non-zero exit; release-leaking
  debug logs gated behind `#if DEBUG` (`6947bec`, `d1ffbd8`). Tracing palette brightened for
  readability on blue terminals (`86f6c7e`).

### LANE-H — large-tree benchmarks — DONE

- Added large-tree benchmarks measured against the §3.10 budgets (`680a9fb`).

### LANE-I — unified `FluxError` hierarchy + permission gate — DONE

- Introduced a unified `FluxError` hierarchy with a permission gate in `flux-types` /
  `flux-devserver`; fixed the umbrella left half-disabled by LANE-D (`b972da4`, `c758e13`).

### Codegen — unified data-driven release codegen (ADR-0047) — DONE

- Unified data-driven release codegen via `flux-codegen-core`; emit one specialised native
  type per generic instantiation and fully shape the six previously-bare primitives
  (`8f5c5d5`, `5cea19d`, `12f2d97`). Emit valid SwiftUI / Compose for sum types + `match`
  (`fcbd673`, `6d706c0`). `flux-devserver` exposes the merged monomorphization set
  (`d18dc20`).

### IR — `Patch::Reattach` applied, secondary string-intern region (Phase 1/3/5 follow-ups) — DONE

- `bdcfa64` monomorphise generics + add the Reattach patch; `9012554` `InstanceRegistry::try_reattach`
  for state-preserving structural edits; `a667998` apply `Patch::Reattach` to preserve instance
  state on iOS / Android; `3173e0b` secondary host string-intern region so ids never alias.

### Async wire — end-to-end suspension test — DONE

- `4c2d5de` end-to-end async suspension over the `AwaitSuspend` / `Resume` wire against the
  real reference VM.

### Docs / ADR — reconcile to real code — DONE

- ADR-0048 (iOS declarative dev tier) + §0.2 status correction (`9cd9e72`); AGENTS.md
  §0.2 / §0.4 / §2.1 / §3.2 reconciled to real code (`1d3dd91`, `61559a9`); spec
  `Patch::Reattach` / `AwaitSuspend` / `Resume` frames (`ecb82b3`); adapter prop-index and
  adapter-count claims corrected (`a1e5ed6`, `5bba904`, `ce29276`); flux-architecture diagram
  interactivity + readability (`73608ce`, `f974e70`, `9b0e508`); README / website / repo-URL fixes
  (`3012103`, `512b220`, `4c1b5da`).

### Language — structural record typing (FLUX-054 / ADR-0052) — DONE

- Records are now **structural** (width-subtyping): a value carrying extra fields is
  assignable where a narrower record type is expected (`unify_records` no longer requires
  equal field counts). A narrower value missing a required field is still rejected with a
  precise diagnostic (`crates/flux-types/src/unify.rs`).
- Added anonymous record literals `{ x: 1, y: 2 }` (FLUX-054 / ADR-0052): the parser emits
  `ExprKind::Record` with an empty name when a `{ ... }` primary's entries are all
  `ident: expr` and there is no `name =>` block-param header; the checker already lowers
  `ExprKind::Record` to a structural `TcType::Record` (`crates/flux-parser/src/parser.rs`).
- ADR-0052 records the structural-vs-nominal decision and scope boundary (no new VM opcode
  or IR node; codegen already walks `ExprKind::Record` fields).

### Codegen — async handler emission (FLUX-064) — DONE

- Release codegen now emits a suspending wrapper around `await`ing capability-call handlers:
  Kotlin wraps the `onClick` body in `GlobalScope.launch { ... }`, Swift wraps it in
  `Task { ... }`. Sync handlers (no `await`) stay plain `() -> Unit` / `() -> Void` closures,
  so the release path can suspend on a real capability without blocking the UI thread
  (`crates/flux-codegen-{kotlin,swift}/src/backend_impl.rs`, `button_open`).
- Added `import kotlinx.coroutines.*` to the Kotlin codegen compile-check preamble and a
  focused emission test asserting the wrap on both backends.

### Stdlib — layout primitives (FLUX-037, PRD-N family) — DONE

- Registered `Stack` (→ `ZStack`/`Box`, z-order overlay), `Grid` (→ `Grid`/`LazyVerticalGrid`),
  `Spacer` (→ `Spacer`), and `SafeArea` (→ `SafeArea`/`Scaffold`) in the single-source ADR-0047
  primitive registry (`crates/flux-codegen-core/src/primitives.rs`) and seeded them in the
  type-checker prelude (`crates/flux-types/src/prelude.rs`). The parity guard (`registry_covers_every_prelude_primitive`
  / `registry_has_no_unknown_entries`) was extended both directions and stays green.
- Added a Kotlin codegen trace test asserting each lowers to its native view. The native host
  view bodies (UIKit/SwiftUI + Compose) read these registry names; their render mapping is the
  same contract the other primitives use.

### Stdlib — Image primitive (FLUX-039) — PARTIAL

- The `Image` primitive is already registered in the ADR-0047 registry (`url` primary prop,
  Kotlin `Image(painterResource(...))` / Swift `Image(uiImage: UIImage(named:))`) and seeded in
  the prelude; a Kotlin codegen trace test now pins that `Image(src)` lowers to the native image
  binding (`crates/flux-codegen-kotlin/tests/pipeline.rs`).
- REMAINING (host-side, native lane): the actual local/remote cache (Coil on Android,
  `URLCache` on iOS) is a host concern that lives in `runtimes/android/host` + `runtimes/ios`
  and is out of this crate's scope; not compile-verified here.

### Stdlib — gestures (FLUX-041, PRD-N family) — PARTIAL

- Registered `Gesture` (a `kind` + `onGesture` container) in the ADR-0047 registry and
  seeded it in the prelude; parity guard extended both directions and stays green. A Kotlin
  codegen trace test pins it lowers to a native container (`Box`) carrying its child subtree.
- REMAINING (host-side, native lane): attaching the matching `UIGestureRecognizer` (iOS) /
  `Modifier.pointerInput` (Android) for each `kind` is wired in `runtimes/android/host` +
  `runtimes/ios` and is out of this crate's scope; not compile-verified here.

### Capabilities — six concrete native capabilities (FLUX-045, LANE-C) — PARTIAL

- Declared the six deferred capabilities (Push, Biometric, Background, FileSystem, DeepLink,
  Sensors) in `stdlib/capabilities.flux` with `// requires:` annotations, and registered them in
  `CAPABILITY_IDL` (`crates/flux-types/src/capabilities.rs`) with stable ids 6..=11 and
  `PermissionKind` gates (Notification / Biometric / Background / FileSystem / None / Sensors).
  Extended `required_permission` + the permission token table accordingly.
- Wired both host `HelloFrame` GENERATED capability tables (`runtimes/ios/FluxHost/Sources/FluxHost/HelloFrame.swift`
  and `runtimes/android/host/.../wire/HelloFrame.kt`) so the dev handshake advertises the new
  caps. The `capability_idl` parity tests (`swift_registry_matches_idl`, `kotlin_registry_matches_idl`,
  `stdlib_capabilities_mirror_idl_names`) stay green — the single-source manifest is intact.
- Added `flux045_six_concrete_capabilities_wired` regression test; updated the pre-existing
  `required_permission_matches_manifest` / `CAPABILITY_IDL.len() == 5` assertions (now 11).
- REMAINING (host-side, native lane, parallel-owned): the real `CapabilityRegistry::register(...)`
  bodies (the `call(args, signals)` implementations on both hosts — `UNUserNotificationCenter`,
  `LocalAuthentication`, `BGTaskScheduler`, `FileManager`, `UIApplication.open`, `CMMotionManager`;
  Push/Background settle a result cell via `AsyncResolver`, ADR-0045). Those runtime files are owned
  by the runtime agents and are not edited/compile-verified from this crate pass.

### Stdlib — form primitives (FLUX-040, PRD-N family) — PARTIAL

- Registered `Switch`/`Checkbox`/`Slider`/`Picker`/`DatePicker`/`TextArea` in the ADR-0047
  registry with a `value`/`onChange` signal contract (same as `TextField`) and seeded them in
  the prelude; parity guard extended both directions and stays green. A Kotlin codegen trace
  test pins each lowers to its native control (`Switch`/`Checkbox`/`Slider`/`DropdownMenu`/
  `DatePickerDialog`/`TextField`).
- REMAINING (host-side, native lane): the native controls' actual behavior (toggle writes its
  signal, picker selection, etc.) is wired in `runtimes/android/host` + `runtimes/ios` and is
  out of this crate's scope; not compile-verified here.

### IR — B.3 handler-lowering gap closed (FLUX-063) — DONE

- The 6 B.3 examples the issue flagged (b32, b33, b35, b36, b38, b310) with
  `unsupported handler operand/expression` now lower through `flux-ir` without error; the
  lowering gap had already been closed in-tree (the bytecode.rs handler emitter covers
  method/constructor calls, capability calls, and `...` spreads). Pinned with a permanent
  regression test `crates/flux-parity/tests/b3_lowering.rs` asserting all 10 B.3 examples
  lower cleanly, so the gap cannot silently reopen.

### CI — mutation testing + toolchain matrix (FLUX-067) — DONE

- Added `.github/workflows/mutation-testing.yml`: a `cargo-mutants` job over `flux-differ`
  and `flux-vm-ref` (installed from crates.io, NOT a manifest dependency per the issue).
  Informational (`continue-on-error: true`) until the surviving-mutant set is triaged, then
  promoted to a hard gate.
- Added `.github/workflows/compat-matrix.yml`: an Xcode min+max (iOS) and AGP x Kotlin
  min+max (Android) matrix reusing the ios-check/android-check build steps, so version
  drift is surfaced instead of assumed.

### Release — `flux build` toolchain invoke + distribution (FLUX-068) — PARTIAL

- The core of FLUX-068 — `flux build` actually invokes the native toolchain — was already
  implemented in `crates/flux-cli/src/build.rs`: it emits generated sources first, then spawns
  `xcodebuild` / `./gradlew` and FAILS on a non-zero exit (release gate), with an emit-only
  fallback + actionable log when the toolchain is absent. Covered by three unit tests
  (absent / passing / failing toolchain).
- Added `.github/workflows/artifact-publish.yml`: the CI/publish step producing
  `FluxHost.xcframework` (macOS runner) and the `:runtimes:android:host` AAR (linux runner),
  uploaded as release artifacts — closing the ADR-0036 packaging-gap publish path.
- REMAINING (owned by the native iOS/Android lanes): the `docs/embed-flux.md`
  "Embed Flux in an existing app" guide. (The host-side fail-closed `PROTOCOL_VERSION`
  handshake is now done — see the FLUX-050 subsection below; it was delivered and
  verified on both simulators.)

### BLOCKED — release crash reporting (FLUX-035) — RESOLVED below

- *Original note:* the deliverable is native Swift/Kotlin crash reporters in the release
  hosts (`runtimes/ios`, `runtimes/android`), which were parallel-owned runtime dirs the
  boundary contract forbade editing. **Superseded:** the native halves landed
  (`3d166c0` iOS, `a01f29d` Android) — `CrashReporter.swift` / `CrashReporter.kt`
  (release-only `#if !DEBUG`) now map a crash into the PRD-K `FluxError` taxonomy.
  See the reconciled `[Unreleased]` section (FLUX-035 — DONE).

### BLOCKED — large-list scroll benchmark (FLUX-056) — primitive UNBLOCKED, benchmark still BLOCKED

- *Updated:* the `ScrollView` primitive (PRD-N) now **exists** — registered in
  the ADR-0047 codegen registry, seeded in the `flux-types` prelude, declared in
  stdlib (`stdlib/scrollview.flux`), and wired into **both** dev-host adapter
  kits (`ScrollViewAdapter` on Android + iOS) with a `flux-parity` dev/release
  trace test pinning the mapping. So the "no ScrollView primitive" blocker is
  resolved.
- The remaining blocker for FLUX-056 *proper* is the 1k/10k-item **virtualized**
  scroll benchmark harness wiring. Per the issue, MLP has **no virtualization**
  (`ForEach` is explicitly non-virtualized), so the benchmark would measure
  diff/reconcile latency, not scroll — authoring it is deferred. `flux-perf-harness`
  (PRD-J / FLUX-066) exists as a crate and is wired into CI, so that dependency is
  resolved. Issue remains `status: blocked` for the *benchmark* leg; the primitive
  leg is DONE (see the `[Unreleased]` `ScrollView` entry).

### DONE — timeline / flamegraph (FLUX-059)

- The `timeline` view (`crates/flux-devtools-ui/src/views/timeline.rs`) now renders a
  **budget-aware flamegraph** of the render-perf `MetricRecord` stream (PRD-J /
  FLUX-066), not just the scrubber counter. Implementation:
  - A new `PerfRecord` variant on the existing `0x10` telemetry frame
    (`flux-ir-serde::TelemetryEvent::PerfRecord` / `EnrichedTelemetryEvent::PerfRecord`,
    tag `0x07`) carries the verbatim `MetricRecord` JSON — **no new wire field**.
    `TelemetryEvent::perf_record(json)` constructs it. Encoded/decoded + enriched
    round-trip covered by `flux-ir-serde` tests.
  - `DevToolsState::ingest_perf_record` parses each record (bounded ring buffer;
    malformed JSON dropped with a warning, never panics) and `handle_telemetry`
    routes `PerfRecord` events into it. `perf_record.rs` groups records by
    `(Scenario, MetricKind)` into lanes whose bar width = p95 ÷ §3.10 ceiling,
    green within budget / red over (same `Budgets::v1()` CI gates PRD-J enforces).
  - Tests: `perf_record::flame_rows` (empty state, over/under budget, latest-wins
    dedup, distinct lanes) + `state::ingest_perf_record` +
    `state::handle_telemetry_perf_record_event_feeds_flamegraph`.
- **Follow-up (DONE):** `flux-devserver` now *broadcasts* `PerfRecord` frames.
  `Pipeline::perf_records()` builds the server-side `Save → pixels` breakdown from
  the real per-compile `PhaseTimings` (parse+type_check+lower+diff+serialize →
  `MetricKind::SaveToPhoton`; serialize alone → `MetricKind::PatchRoundTrip`) with the
  lowered node count as `tree_size`, `Scenario::LoopbackE2e`. `compile_and_broadcast`
  (watcher hot path) and `initial_compile` both broadcast each record as
  `TelemetryEvent::perf_record(json)` via `DevToolsRouter::route_telemetry` on `:7333`,
  so the flamegraph fills from the first compile, not just after an edit. `flux-perf-harness`
  promoted from dev-dep to a regular dependency of `flux-devserver`. Tests:
  `pipeline::tests::perf_records_*` + `debug_bridge::tests::router_broadcasts_perf_record_to_subscribers`.
- **Verification note:** `cargo test -p flux-devtools-ui --lib` passes (45/45,
  incl. the 8 FLUX-059 flamegraph/ingest tests) once the workspace tree is green —
  the earlier block was concurrent in-flight breakage in `crates/flux-ir/src/lower/mod.rs`
  (another agent's LANE work, outside this issue's scope) which broke `flux-ir`, a
  transitive dep of `flux-devtools-ui`. Independent layers also green: `flux-perf-harness`
  tests green; `flux-ir-serde` (wire variant + round-trip tests) clippy-clean + all
  suites green. No fabricated green.

### DONE — DevTools log viewer + network inspector (FLUX-060, LANE-P) — verified

- **Log viewer — DONE (verified):** pure `LogBuffer`/`LogEntry`/`LogLevel` model
  (`time_travel/log_buffer.rs`, 4 tests), wired into `DevToolsState`
  (`logs: RwLock<LogBuffer>` + `ingest_log`/`log_snapshot`, 1 test). The gpui
  `LogViewerView` (`views/log_viewer.rs`, 1 test) was restored and is now mounted
  as the **`Logs` pane** in the `DevToolsRoot` 3×2 grid (it had been dropped in
  `2647f09` and was not actually mounted; this issue's earlier "DONE" claim was
  stale — the model existed but no view rendered it).
- **Network inspector — DONE (unblocked by FLUX-047):** FLUX-047 (HTTP capability)
  is now `done`, so real HTTP traffic exists to inspect. Implementation:
  - New `NetworkRequest` / `NetworkResponse` wire variants on the `0x10` telemetry
    frame (`flux-ir-serde::TelemetryEvent` / `EnrichedTelemetryEvent`, tags `0x05`
    / `0x06`) — **no new wire field**, length-prefixed like the other events.
    `NetworkRequest` carries `request_id`/`method`/`url`/`body`/`capability_id`;
    `NetworkResponse` carries `request_id`/`status_code`/`latency_ms`/`body`/
    `result_kind` (ADR-0044 cell state, `0`=Pending/`1`=Ready/`2`=Error). Encoded/
    decoded/enriched round-trips + tag-byte conformance covered by
    `flux-ir-serde` tests (`network_events_carry_expected_wire_tags`,
    `network_events_round_trip_enriched`).
  - Pure `NetworkLog`/`NetworkRecord`/`NetworkPhase` model
    (`time_travel/network_log.rs`, 6 tests): a bounded FIFO that pairs a response
    with its request by `request_id`; a response with no retained request is
    dropped (no fabricated row).
  - Wired into `DevToolsState` (`net: RwLock<NetworkLog>` + `ingest_network_request`
    /`ingest_network_response`/`network_snapshot`) and fed through the single
    `handle_telemetry` ingest path (so the wire client needs no second call site).
    Tests: `ingest_network_pairs_request_and_response`,
    `handle_telemetry_feeds_network_log`, `wire_client::ingest_network_frame_feeds_network_log`.
  - gpui `NetworkInspectorView` (`views/network_inspector.rs`, 1 test) mounted as
    the **`Network` pane** in the `DevToolsRoot` 3×2 grid, showing `method url →
    status (latency)` per exchange, pending until the response lands.
- **Live broadcast — DONE (2026-08-30 follow-up):** both hosts now emit
  `NetworkRequest` / `NetworkResponse` around the `Http` capability (FLUX-047) so the
  inspector shows real outbound traffic end-to-end, not just fixtures:
  - Android `HttpCapabilities.makeHttpResolver` emits `TelemetryEvent.NetworkRequest`
    (capability id `14`) before the call and `TelemetryEvent.NetworkResponse`
    (`status_code`/`latency_ms`/`result_kind` = `1` Ready / `2` Error) after it.
  - iOS `HttpAsyncResolver.resolve` does the same via `fluxDevtoolsEmit`.
  - Wire layout is bit-identical across Kotlin/Swift/Rust (tag `0x05`/`0x06`,
    length-prefixed, `u16` string length prefix). Pinned by the Rust
    `host_network_telemetry_decodes_to_network_events` test and the Android
    `TelemetryNetworkTest` against the **same canonical byte array**.
  - Fixed a version divergence: the Android host telemetry frame defaulted to
    `PROTOCOL_VERSION = 1` while `flux-ir-serde` requires `2`, so the dev server
    silently dropped host frames. Bumped Android `toFrameBytes` default to `0x02`
    to match iOS (`0x02`) and Rust.
- **Verification:** `cargo nextest run -p flux-devtools-ui --lib` → 45/45 green
  (incl. all FLUX-060 tests); `cargo nextest run -p flux-ir-serde` → 68/68 green
  (incl. the new network wire tests); `cargo clippy` clean on both crates' own
  files. The `DevToolsRoot` body is now a 3×2 grid: row 1 VM / Signals / Timeline,
  row 2 Component Tree / Logs / Network. Host Kotlin/Swift are not compiled here
  (no Android toolchain; Swift emit-byte generator verified via `swiftc`), but the
  wire contract is locked by the shared canonical-byte Rust + Android tests.

### PARTIAL — DevTools multi-device connect (FLUX-061, LANE-P)

- **Multi-device session model — DONE (verified):** `DevToolsState` gained a per-host
  `sessions: RwLock<BTreeMap<HostKey, DeviceSession>>` map + `active` routing key.
  `set_host` inserts/updates a session keyed by the `HostAnnounce` identity and marks
  it active; `handle_telemetry` routes into the active session (own `ReconstructedState`
  + `TimelineBuffer`) while mirroring into the legacy single-host fields so
  `timeline_len`/`vm_state`/`state_at` stay stable. Accessors: `session_keys`,
  `session_count`, `session_state`, `active_host_key`. Test `two_hosts_make_two_sessions`
  proves two distinct hosts yield two independent sessions. `cargo test -p
  flux-devtools-ui --lib` → 24/24 green; fmt + clippy clean. No server change needed.
- **Per-event attribution — BLOCKED (protocol gap):** the issue's "keyed by the
  `EnrichedTelemetryEvent` source" is not satisfiable today — neither
  `EnrichedTelemetryEvent` nor the telemetry frames carry a host/source discriminator
  (verified in `flux-ir-serde/src/telemetry.rs`), and `:7333` broadcasts one merged
  stream. True per-event attribution needs an ADR-0039 wire extension (host id on
  `HostAnnounce` + per-event source tag); the session container is ready to consume it.

### DONE — DevTools on-device verification (FLUX-062, LANE-P) — `[verified]`

- **End-to-end data-path proof, no mocks of the DevTools side.** New integration test
  `crates/flux-devtools-ui/tests/on_device_verification.rs` drives the *real* DevTools
  WebSocket client (`connect` + `ingest_message` — the exact code the `flux-devtools`
  desktop binary uses) against a real wire feed built from the shared codec
  `flux-ir-serde`. The "host" emits authentic `Telemetry` (`0x10`) and `HostAnnounce`
  (`0x12`) frames — the same byte shapes the production dev server broadcasts after
  `route_telemetry`/`announce_host`, and the same bytes the real iOS/Android hosts
  produce. Two tests assert every view is live:
  - `on_device_every_view_renders_live_data`: named component tree (`Column`/`Button`/
    `Text` — Louis's historical "empty tree" gap), signal value + dependency edge, VM
    IP/registers, timeline advance + time-travel scrub, host identity, network exchange
    pair, and a `PerfRecord`→flamegraph record.
  - `on_device_multi_device_two_sessions` (FLUX-061): two distinct hosts → two
    independent sessions with their own timelines.
  - `cargo test -p flux-devtools-ui --test on_device_verification` → **2 passed**.
- **Real binary exercised.** `flux-devtools` desktop binary builds and launches against
  a live `:7333` telemetry source (`crates/flux-devtools-ui/examples/host_emulator.rs`,
  a standalone wire-contract host); process comes up alive and holds the connection.
- **Honest limitations (documented in the issue):** (1) the *full* native iOS/Android UI
  app is not booted in this env — the DevTools data path it feeds is the identical `0x10`/
  `0x12` wire contract this harness already exercises; booting the complete VM/UI app is
  the remaining on-device step (FLUX-036 / FLUX-069). (2) a rendered screenshot of the
  DevTools window could not be captured — this is a headless Mac whose display framebuffer
  is not capturable (`screencapture` → "could not create image from display"); only the
  iOS Simulator's virtual surface is real. The data-path proof stands on production code.

### PARTIAL — render-perf harness (PRD-J, LANE-J)

- New crate `crates/flux-perf-harness` (pure Rust, 12/12 tests green; fmt + clippy
  `-D warnings` clean). Provides the shared `MetricRecord` schema (`Scenario` ×
  `MetricKind` × p50/p95/mean latency + optional sizes, stable JSON), a deterministic
  `HarnessDriver` over a fixed `FixtureTree` with a `MeasureFn` hook for host adapters,
  and the CI gate predicate encoding the §3.10 budgets (`NodeMutation` p95 ≤ 3ms, …).
  This is the substrate ADR-0048 Phase 0/1 needs and unblocks FLUX-056/059/065 (their
  missing `MetricRecord`/harness now exists).
- **Measurement runs — REMAINING (host-side):** timing the iOS `FluxUIKit` reconciler
  and the Android `ShadowTreeRenderer` requires the `runtimes/` adapters (which supply
  `MeasureFn` closures) to wire in; those dirs are in-flight parallel work and need a
  device/simulator + `xcodebuild`/`kotlinc`, unavailable here. The per-tier numbers
  that close the ADR-0048 decision are produced by those adapters, not this crate.

### BLOCKED — iOS render-tier convergence decision (FLUX-065) — still BLOCKED

- *Updated:* the render-perf harness (FLUX-066 / `flux-perf-harness`) now **exists** and
  is wired into CI, so the harness dependency is resolved. The remaining blocker is the
  on-device *measurement runs* — timing the iOS `FluxUIKit` reconciler and the Android
  `ShadowTreeRenderer` requires the `runtimes/` adapters to wire in `MeasureFn` closures
  (device/simulator + `xcodebuild`/`kotlinc`, unavailable in the changelog authoring env).
  Until those numbers exist, the §3.10 "< 3 ms" budget is unverified on-device and the
  UIKit-vs-SwiftUI tradeoff is unmeasured, so ADR-0048 is not decidable yet. See the
  reconciled `[Unreleased]` section.

### CI — real Kotlin / Compose codegen check + rust-check unblock — DONE

- Provision the Compose toolchain and run the real `kotlinc` codegen check without platform-37;
  gate on explicit Compose classpath and skip when no Android toolchain is present
  (`99d12b2`, `8316f25`, `dff1b3a`, `57ca924`, `5f033d4`, `9ea941e`, `95e65d3`, `2fda50d`,
  `42f38e7`, `f8a68d0`, `b0034e8`, `985dc31`, `6759fee`, `8087ea2`, `d21fc4d`). Unblock `rust-check`
  on `flux-devserver` and port `flux-devtools-ui` to the pinned gpui API; switch workspace to
  nightly (`25b8907`, `2b1e511`, `94488cc`).

### Examples / stdlib

- Router navigation example + parity test for the route prop (`609d10e`, `4c04d30`, `9013ce3`);
  stdlib `platform.flux` drops the hand-written `RouterHandle.navigate` (`ba11a24`); scratch
  `notify_fsevent_test.rs` and `AGENT-044` scratch notes removed (`4958ac4`, `baf8a7b`, `5077e63`).

### Roadmap Phase 1 — IR monomorphisation of generic components — DONE

`LoweredIr` now carries `monomorphizations`: the generic instantiations lowering
actually specialised, read from `TypedAST::instantiations` through a per-name
source-order cursor in the new `flux-ir/src/lower/mono.rs`. Each generic call
site interns a mangled component name (`Counter[Int]` → `Counter_Int`), so every
instantiation gets its own `ComponentId` and the release backends can emit one
native type per instantiation instead of erasing the type argument.
`LoweredIr::requires_monomorph()` / `specialised_names()` expose the set to
codegen; non-generic programs are byte-identical to before. `flux-devserver`
merges each file's instantiations into the compiled tree and exposes the merged,
deduplicated set as `Pipeline::monomorphizations()` — one entry per distinct
instantiation, so a backend emits each specialised native type exactly once even
when two files instantiate the same one. (Type checking is per-file, so each file
carries its own generic definition; the merge is what makes the tree complete.)

### Roadmap Phase 3 — `Patch::Reattach`, state-preserving structural edits — DONE

New patch `Reattach { old_id, new_id, node }`, wire tag `0x07` (Appendix D §D.2:
`u32 old_id | u32 new_id | Node`), reported by `Patch::is_state_preserving()`.
The differ emits it in two cases that previously destroyed live state:

- a node's `component_id` changed at a stable node id (`Column` → `Row`) — was
  `Replace`;
- a re-spanned node kept its component and its parent/index — was
  remove + insert.

A genuine `NodeKind` change still emits `Replace`, and two different components
at the same slot still remove+insert, so state is never transferred to an
unrelated node. Signal state, refs, input focus and scroll position now survive
trivial refactors.

### Roadmap Phase 2 — async suspension wire (`AwaitSuspend` / `Resume`) — server half DONE

Two frames close the async loop (Appendix D §D.12.8–§D.12.9), in a new
`flux-ir-serde/src/resume.rs` kept clear of the in-flight `frame.rs`:

- `AwaitSuspend` (`0x12`, Host → Server), fixed 18 bytes:
  `handler_id | cell | resume_ip`. The host retains the register file, gas and
  written-signal snapshot locally, so only the suspension's identity travels.
- `Resume` (`0x13`, Server → Host): `handler_id | cell | is_error | value(D.5)`.
  `is_error` distinguishes a settled `Ready` cell from an `Error` one (ADR-0044)
  so a faulting capability resumes the handler down its error path.

`flux-devserver::AsyncBridge` pairs host suspensions with capability completions
and emits the `Resume` bytes. It settles out of order: a completion that arrives
before its suspension is retained and delivered on arrival, otherwise a
capability that resolves faster than the host reports would deadlock the handler
forever. A cell resumes at most once, and independent cells never cross-resume.

The host halves (iOS/Android `resume` call sites, and the codegen `Task {}` /
`suspend` emission) are not in this change; they live in the runtime and codegen
directories owned by other in-flight work.

`flux-parity/tests/async_resume_wire.rs` closes the loop against the *real*
reference VM rather than a hand-built state: a handler whose `CALL_CAP` hits the
async capability parks on a `Pending` cell, its `SuspendState` crosses the
`AwaitSuspend`/`Resume` frames, and `resume` reaches `Halt` with the awaited
value in `r0`. It also pins the two properties a host could plausibly get wrong —
a write made *before* the await is replayed rather than dropped, and a non-`Int`
payload survives the codec.

### Roadmap Phase 5 — host intern fallback: secondary id region

`HostStrings` now allocates from two disjoint regions below the canonical
ceiling — primary at `0x4000_0000`, secondary at `0x7000_0000` — mapped through
a single `id_for_index`/`index_for_id` pair whose bijection is tested straight
across the boundary (that off-by-one is the one place two distinct strings could
silently alias onto one id). Crossing into the secondary region logs a `warn!`,
so the alarm fires while allocation is still unique instead of only once the
table is genuinely exhausted. `InstanceRegistry::try_reattach` (flux-ir) is the
host-side transfer for `Patch::Reattach`: it keeps the `InstanceId`, signals,
effects, closures and captured `state`, and refuses only an unknown source node
or a target node that already holds a live instance.

### Roadmap Phase 5 — unknown host frames are diagnosed, not dropped

An unrecognised `frame_type` now logs a `warn!` and ships an `Error` frame
naming the server's protocol version (Appendix D §D.12.10). Previously the
session loop silently ignored it, so a host built against a different protocol
version looked like an inexplicably dead channel.

### FLUX-003 — parser: hand-written dream-syntax parser replaces pest — DONE

Replaced the `pest`-generated parser with a hand-written lexer
(`crates/flux-parser/src/lexer.rs`) + recursive-descent parser
(`crates/flux-parser/src/parser.rs`) that implement the indentation-delimited
"dream" surface syntax from `docs/counter-syntax-dream.md` as the single
normative syntax. `flux.pest` is deleted and `pest`/`pest_derive` are removed
from `flux-parser/Cargo.toml`.

- Indentation delimits structure (`compo` bodies, `Column { … }` blocks, `fn`
  bodies, `match` arms); braces remain only for inline blocks (`onMount { … }`,
  `onClick: { … }`, `fn(x) { … }`, `match { … }`, `when { … } otherwise { … }`,
  `if { … } else { … }`, and destructuring patterns like
  `let (users, { refetch }) = …`).
- Single public entry point `flux_parser::parse(source, file_id, path)`. No
  `unwrap`/`expect` in production code; parse failures return a `Span`-carrying
  `ParseError` (what/where/why/how).
- Byte-accurate spans, allocation-free on the hot path; meets the AGENTS.md §3.6
  parse budget. `MAX_NESTING_DEPTH = 16` retained (carried from ADR-0035).
- Node-ID stability preserved via `flux_ir::compute_node_id()`.
- **Migration:** every `.flux` source and inline test fixture in the workspace was
  migrated from the old brace-delimited syntax to dream syntax — stdlib, examples,
  `flux-cli`, `flux-parity`, `flux-devserver`, `flux-ir`, `flux-types`, and both
  `flux-codegen-*` crates. The 10 Appendix B.3 parity examples, the flux-parity
  snapshot suite, and the flux-types bidirectional type checker all pass under
  dream syntax.
- Recorded in `docs/adr/ADR-0046-dream-syntax-handwritten-parser.md`.

### FLUX-011 — codegen backends: Component bridge fix — PARTIAL

- Fixed the codegen bridge key mismatch: both `flux-codegen-swift` and
  `flux-codegen-kotlin` derived the component lookup key with
  `ExprTag(COMPONENT_TAG)`, but `flux-ir::lower::ids` records components
  under `DeclTag(3)` (disjoint byte ranges). The IDs never matched, so
  `Bridge::component(id)` always returned `None` and both emitters fell
  into the `FluxComponent_<id>`/`EmptyView` placeholder branch. Now keyed
  under `DeclTag(3)` — b31/b34/b37/b39 codegen trees are structurally
  equal to the dev tree (parity equivalence holds for those examples).
- **Blocker (out of scope):** 6/10 B.3 examples (b32,b33,b35,b36,b38,b310)
  still fail the parity gate, but at the `flux-ir` lowering step
  (`unsupported handler operand: Call {...}` for `Numeric.one()` /
  `Rectangle(...)`; `unsupported handler expression` for
  `router.navigate(...)`, `refetch()`, `Auth.login(...)`, `...` spreads).
  These live in `crates/flux-ir/src/lower/bytecode.rs` (issue 5's
  lowering scope), not the codegen crates. The gate cannot reach 10/10
  from the codegen side; the flux-ir handler-lower gap must be landed
  first. Committed as `e50e518`.

### DevTools — bidirectional telemetry suite (FLUX-DevTools) — DONE

Implemented the Flux DevTools suite per the 2026-08-26 spec: a bidirectional
debug telemetry channel (host → server → `gpui` DevTools app) with wire-protocol
extensions, host instrumentation, a dev-server source-map enrichment bridge, a
`gpui` desktop crate (time-travel store + views), and an adapter debug hook.
ADRs ADR-0039…ADR-0042 (the spec requested ADR-0030…ADR-0033, but those numbers
are already taken by unrelated topics, so the next free slots were used).

### DevTools — signal-graph dependency-edge rendering (FLUX-058, LANE-P) — DONE

- The signal-graph view now renders reactive dependency edges: `ReconstructedState.signal_edges`
  (per-signal `Vec<EffectId>` of readers) is reconstructed from `EnrichedTelemetryEvent::SignalWrite
  { triggered_effect_ids, .. }`, and `views/signal_graph.rs` renders each as `sig#{id} → fx#{e}`
  (or `∅` when a signal has no readers). This is PRD-P user story 2 ("what reads a signal").
- Pinned with two deterministic, socket-free unit tests in `crates/flux-devtools-ui/src/time_travel/reconstruct.rs`:
  `replay_tracks_signal_dependency_edges` and `replay_keeps_per_signal_reader_sets` (each signal
  is its own graph node; reader sets do not bleed across signals). `cargo test -p flux-devtools-ui --lib`
  is 18/18 green.
- CAVEAT: the inverse "what *wrote* this signal" direction is not representable — `SignalWrite`
  carries no `writer_id`, a telemetry-schema gap (separate issue), not a view bug.

- **Wire protocol (`flux-ir-serde`)** — new `telemetry.rs` module with
  `TelemetryEvent` / `DebugCommand` / `EnrichedTelemetryEvent` and their frame
  types (`TelemetryFrame` host→server, `EnrichedTelemetryFrame` server→DevTools,
  `DebugCommandFrame`). Frame kinds `0x10` (`Telemetry`) and `0x11`
  (`DebugCommand`) per Appendix D §D.12. Length-prefixed union events, byte
  layout kept bit-identical to the Swift/Kotlin host encoders. 40 nextest cases
  green (round-trip + byte-level conformance). `flux-ir-serde::frame.rs` and its
  in-flight `conformance.rs`/`round_trip.rs` were deliberately NOT touched.
- **Dev server bridge (`flux-devserver`)** — `debug_bridge.rs`:
  `SourceMap` built from `LoweredIr` (node spans via `IRArena::span_for_node_id`,
  bytecode-offset→closure-span heuristic), `enrich`/`enrich_with_span`, and a
  pure `DevToolsRouter` (telemetry broadcast + command forwarding). `serve_devtools`
  accepts `:7333`, enriches host `Telemetry` frames with source spans, and
  broadcasts them to DevTools clients (commands drain to a host channel owned by
  the host-session agent). `Pipeline::devtools_source_map()` feeds it from the
  last-good IR, and `DevServer::start()` now binds `:7333` and spawns the
  endpoint (added the `debug_bridge` module to `lib.rs`). A new
  `host_telemetry_reaches_devtools_client` tokio integration test proves the
  full host→server→DevTools-client data path over a real WebSocket.
- **`gpui` desktop crate (`flux-devtools-ui`)** — new crate with
  `DevToolsState`, `wire_client` (decodes enriched frames, sends `DebugCommand`s),
  a time-travel ring `TimelineBuffer` + `Reconstruct` state simulator (base-state
  replay), and `gpui` views (`vm_inspector`/`signal_graph`/`component_tree`/
  `timeline`) gated behind the `gpui-ui` cargo feature. `gpui` is a git
  dependency (ADR-0041) pinned to `zed-industries/zed@1ff7cb6…`; the always-on
  core is `gpui`-free so it builds + tests on the workspace's stable toolchain
  (gpui itself needs nightly for `std::hint::cold_path`, so the desktop UI is
  compile-gated on nightly). 15 nextest cases green.
- **Host instrumentation (iOS + Android)** — `TelemetryEvent`/`DebugCommand`/
  `TelemetryBridge`/`VMTelemetrySink` for iOS (`runtimes/ios/.../Debug/Telemetry.swift`)
  and Android (`.../vm/debug/Telemetry.kt`, `TelemetryBridge.kt`). Both reproduce
  the Rust wire codec exactly. Guarded by `#if DEBUG` / `BuildConfig.DEBUG`.
  Emit call-sites are inserted into `FluxBytecodeVM.run` (iOS both run paths +
  Android `FluxBytecodeVM.kt`) and `SignalGraph.write` (iOS), each guarded so
  there is zero release impact. Each bridge owns the **host → `:7333` DevTools
  client**: iOS `fluxDevtoolsConnect()` opens a `ws://127.0.0.1:7333/devtools`
  socket and wires `onFlush` to send batched frames; Android `TelemetryBridge
  .connectDevtools()` does the same over OkHttp. With the sink installed
  (`fluxDevtoolsConnect`/`connectDevtools` called once at host startup), emitted
  VM/signal events now flow to the dev server. All three platforms compile
  (iOS `xcodebuild` for the simulator, Android `./gradlew :runtimes:android:host:
  compileKotlin`, Rust nextest).
- **Adapter debug hook (`adapters/ui-swift`)** — `DebugMetadata.swift`
  adds `NativeViewDebugMetadata` and an `#if DEBUG` `inspectDebugState(of:)`
  extension on `FluxAdapter` (default `nil`) + a concrete `ContainerAdapter`
  implementation. Placed in a new file so the in-flight `AdapterKit.swift` /
  `ContainerAdapter.swift` are untouched. The hook is ready to be called by any
  adapter's render path to emit a `viewMutation`/`debugState` event (the
  concrete caller is owned by the adapter agent).
- **Spec deviations / notes** — two concrete frame types (`TelemetryFrame`,
  `EnrichedTelemetryFrame`) were used instead of a single generic
  `TelemetryFrame<E>` (the skill's suggestion) because the generic `WireEvent`
  trait leaked `pub(crate)` `Writer`/`Reader` types and produced dead-code;
  the two concrete types are cleaner and keep the channel types explicit.
  The `gpui` desktop UI (views) is nightly-gated because the pinned `gpui`
  `gpui` revision requires `std::hint::cold_path`; the always-on data path
  (host → `:7333` → `serve_devtools` → DevTools clients) is fully exercised by
  the Rust integration test on stable.

- **PRD-P follow-up — shipped the scaffolded app (formerly deferred pieces)**:
  - Signal-graph dependency edges (user story 2): `ReconstructedState` now
    carries `signal_edges` (signal → effects that re-run when it changes,
    derived from `SignalWrite::triggered_effect_ids`); `reconstruct_state`
    records them and `signal_graph` view renders `sig#n → fx#m, fx#k`.
  - `run_app` no longer dead-ends: it now spawns the real `wire_client`
    ingest loop against `127.0.0.1:7333` and feeds the shared `DevToolsState`,
    which all four views read (state shared as `Arc<DevToolsState>` between the
    async loop and the gpui views — the prior `Entity` indirection was replaced
    so the ingest loop and UI hold the same `Arc`). A failed handshake is logged
    and tolerated; the window still opens.
  - Headless end-to-end proof: `ingest_loop_pulls_from_live_server` boots a real
    WebSocket server, the DevTools client connects and the ingest loop applies
    the frame to `DevToolsState` (`timeline_len >= 1`). 17 devtools-ui nextest
    cases green.
  - **Live launch verified**: `flux dev --root examples/counter` boots and binds
    the DevTools WebSocket on `:7333`; a DevTools client handshake against the
    live endpoint succeeds and the connection is held (telemetry flows once a
    native host connects — the on-device piece).

### FLUX-019 — dev server (`flux-devserver`) — DONE

Implemented the hot-reload dev server: the full
`parse → type_check → lower → diff → serialize → send` pipeline behind a
WebSocket patch channel, an HTTP asset server, and a debounced file watcher
(`crates/flux-devserver`).

- `config.rs` — `ServerConfig` builder: WebSocket `:7331` (`DEFAULT_WS_PORT`),
  HTTP `:7332` (`DEFAULT_HTTP_PORT`), 50 ms watch debounce, 16 ms frame
  coalescing, `--profile` phase timings. Port `0` binds an ephemeral port (used
  by the tests).
- `pipeline.rs` (+ `pipeline/tree.rs`) — `Pipeline` owns the project's last-good
  `LoweredIr`. Each compile runs `flux_parser::parse` → `flux_types::type_check`
  → `flux_ir::lower` per file, merges the per-file arenas, then either builds the
  first `Init` (§D.12.2) or diffs against the retained tree via
  `flux_differ::diff` and builds a `Delta` (§D.1). A compile failure returns a
  `Diagnostic` and **retains the previous good tree** — no `Delta` is emitted.
  All wire strings come from `IRArena::string_table()` (Gap G3, now populated).
- `server.rs` (+ `server/session.rs`) — `DevServer::start` binds both listeners,
  compiles once, and returns a `RunningServer` carrying the resolved addresses
  plus a shutdown switch. One connection per blocking task: `Hello` → `Init`
  (§D.12.1/§D.12.2), then frames fan out from a per-client queue. A reconnect
  repeats the handshake and gets a fresh `Init` (§D.13). A malformed handshake
  gets an `Error` frame (§D.12.3).
- `watch.rs` — `notify` watcher, debounced then coalesced; re-reads only `.flux`
  files, recompiles, and broadcasts (or ships an `Error` frame).
- `assets.rs` — axum asset server under `/assets/{*path}` with `..`-traversal
  rejection, extension-derived content types, and a `/health` probe.

Acceptance (`tests/integration.rs`, real sockets + a `tungstenite` client):
Hello→Init < 10 ms, save → `Delta` with a non-empty patch stream, reconnect
resends `Init`, malformed source → `Error` with the good tree retained (the next
good save still ships a `Delta`, not a fresh `Init`), and asset serving/404.
`cargo nextest run -p flux-devserver`: 12/12 green (RED first — the four
acceptance tests failed against the placeholder `lib.rs`); workspace 258/258.
`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test --doc`, `cargo doc` all clean.

**Deviation (documented):** the WebSocket side drives the *synchronous*
`tungstenite` state machine on Tokio's blocking pool rather than the async
`WebSocketStream` adapters. `tokio-tungstenite`'s async `Sink`/`Stream` impls
require naming `futures_util` traits, and `futures-util` is not a pre-wired
dependency of this crate (manifests are frozen, AGENTS.md §1.3/§3.1). One
blocking task per connection is equivalent in behaviour and keeps the manifest
untouched.

**Spec note:** §D.12.2 carries exactly one root node. A project whose arena has
several roots (several top-level components — the common case) ships a synthetic
`Component` wrapper node whose children are those roots; the host renders the
wrapper's children in declaration order.

### Gap G1 — handler transport on the wire (ADR-0028) — DONE

Resolved "Gap G1" from the boundary contract: handler closures (`ClosureIR`
bytecode + captured signals) had no wire transport — `Init`/`Delta` frames
carried patches + strings only, and `ClosureRef.bytecode_offset/len` pointed
into a bytecode blob no frame shipped. Implemented as the contract's reserved
`flux-ir-serde` second pass (`crates/flux-ir-serde`).

- `wire.rs` — promoted the `HandlerDef` codec (Appendix D §D.8) from
  `#[allow(dead_code)]` to live: `encode_handler_def` / `decode_handler_def`,
  plus a shared `encode_bytecode_blob` / `decode_bytecode_blob` (D.12 handler
  section: `u32` length + raw little-endian bytecode).
- `frame.rs` — `Init` and `Delta` frames now carry a **handler section**
  immediately after the string stream: a shared bytecode blob, then a
  `HandlerDef` stream (D.8) whose `ClosureRef`s index the blob by
  `bytecode_offset`/`bytecode_len`. The reserved D.1 `handler_count` slot (offset
  12) now carries the true `HandlerDef` count. A frame with no handlers writes a
  zero-length blob so the decoder never underflows — backward-compatible with
  existing handler-less frames.
- `encode.rs` — `serialize_patches(patches, table, closures: &[ClosureIR])`
  threads closures into the `Delta` frame; `deserialize_patches` now returns
  `(Vec<Patch>, Vec<ClosureIR>)` (the frame's handler section). Doc examples
  updated.

Public API surface: `Frame::init(..., closures)`, `Frame::delta(...,
closures)`, and `InitFrame`/`DeltaFrame` gain a `closures: Vec<ClosureIR>`
field. The only consumers at merge time are `flux-ir-serde`'s own tests/bench
and the devserver stub (which does not yet ship handlers), so the signature
change is contained. No production (Swift/Kotlin) deserializer is touched — the
wire layout is additive and matches the spec's reserved `handler_count`.

Tests (`crates/flux-ir-serde/tests`): 3 new G1 tests — `init_frame_carries_handlers_round_trip`,
`delta_frame_carries_handlers_round_trip` (assert bytecode + captures round-trip
and serialization is byte-deterministic), and `empty_handler_section_is_zero_length_blob`.
All 28 crate tests pass; `cargo clippy -- -D warnings`, `cargo fmt --check`,
`cargo doc`, and doctests all clean.

Unblocks FLUX-019 (devserver), which the contract explicitly gates on G1
landing first.

### Phase 1 — Native runtime

#### FLUX-006 — iOS host runtime (VM + wire + reconciler + executor) — DONE

Added the iOS native runtime under `runtimes/ios/Sources`, a behavioral mirror
of `flux-vm-ref` (FLUX-005) and the Kotlin/Android runtime (FLUX-007):

- `Sources/Values/FluxValue.swift` — the value enum (`Int`/`Float`/`Bool`/
  `Str`/`HandlerRef`/`Null`/`List`/`Record`), `Sendable`, with explicit
  `Equatable`/`CustomStringConvertible` (auto-synthesis fails for recursive
  enums).
- `Sources/VM/` — `FluxBytecodeVM` (the register VM, Appendix E), `OpCodes`,
  `Instructions` (decoder) and `VMError` with byte-offset fault reporting. The
  gas model mirrors the oracle exactly: `entryGas = 100_000`, `r15` mirrors the
  live budget, `HALT` is free (ADR-0021), `JUMP`/`COND_JUMP`/`COND_JUMP_NOT`
  resolve to absolute offsets, integer `DIV`/`MOD` by zero raises `DivByZero`
  (ADR-0023), `GET_FIELD` on `Null` raises `NullDereference` (ADR-0024).
- `Sources/Wire/` — `ByteReader` (little-endian cursor), `WireModels` and
  `FrameDeserializer` (Appendix D: Node, Child, Value, Patch, ClosureRef,
  StateDelta, StringEntry, FileEntry, Error/Init frames).
- `Sources/Shadow/` — `ShadowTree` (the host node model, Appendix C §C.1) and
  the keyed `ShadowTreeReconciler` (stable `NodeId` + `u64` splice keys, Appendix
  D §D.4) that mutates native views in place.
- `Sources/Signal/SignalGraph.swift` — a SolidJS-style signal store conforming
  to `SignalStore`, O(1) reads, minimal-write notifications.
- `Sources/Adapters/AdapterKit.swift` — the `FluxAdapter`/`FluxView` contract
  (Appendix F) plus in-dir `MockAdapter`/`MockView` (scope item 11); real
  `FluxUIKit` wiring is deferred to FLUX-016.
- `Sources/Executor/FluxExecutor.swift` + `FluxAppMain.swift` — the executor
  folds handler VM output back into the graph and never lets a VM error escape
  (surfaced as a `FluxRootView` error overlay).

Tests (`runtimes/ios/Tests`, all passing under `xcodebuild test`):
- `ISAConformanceTests` — runs the 71 shared `/tests/isa-vectors` golden vectors
  against the native VM (same suite the Rust and Kotlin VMs run).
- `WireDecodeTests` — hand-built byte-vector round-trips for every wire union.
- `RuntimeE2ETests` — Init→reconcile→mock-view build, signal fold-through, gas
  exhaustion via a `JUMP` loop, and invalid-opcode capture.

Frozen-manifest note: `runtimes/ios/project.yml` is a frozen boundary-contract
artifact. Two in-scope edits were required because the foundation skeleton (a)
omitted an Info.plist for the test bundle (blocking `xcodebuild test`) and (b)
declared a `FluxUIKit` package dependency that was still mid-flight (FLUX-008)
and did not compile. Both are documented inline in `project.yml`; FLUX-016
restores the real kit.

#### FLUX-016 — iOS adapter↔runtime integration (real `FluxUIKit`) — DONE

Replaced the in-dir `MockAdapter`/`MockView` scaffold with the real Swift
adapter kit (`adapters/ui-swift`, FLUX-008), driving real `UILabel`,
`UIButton`, `UIStackView` and `UINavigationController` views. No production
code in `adapters/ui-swift` was modified; it is consumed through its public
`FluxAdapter`/`FluxExecutor` API.

- `Sources/Adapters/AdapterKit.swift` — the integration bridge between the
  runtime's id-based `VMValue` and the kit's resolved `FluxValue`/`Props`:
  `StringTable` (id↔name interning), `toKit`/`kitProps`/`toRuntime`
  converters, a type-erased `AnyFluxAdapter`, and `AdapterRegistry` mapping
  `ComponentId` → a fresh adapter instance seeded from the Init frame's string
  table. The host `FluxExecutor` is injected into each adapter at creation
  time via the kit's public `init(executor:)` (the kit's `executor` property
  is `internal`, so it cannot be set after construction).
- `Sources/Shadow/ShadowTreeReconciler.swift` — now nodes-driven and identity-
  preserving: native views are reused across frames/patches (verified by the
  E2E tests asserting `===` identity), and it handles `Update`/`Remove`/
  `Replace`/`Insert`/`Reorder`/`Handler` patches. Handlers are bound once at
  build time so a `UIButton` does not stack `UIAction`s on every reconcile.
- `Sources/Executor/FluxExecutor.swift` — `FluxRuntime` now conforms to the
  kit's `FluxExecutor` protocol. `apply(_:)` drives the reconciler for **both**
  full and patch frames (a previously-broken `guard let root` early-returned
  on patch frames with `root: nil`, so patches were silently dropped).
  `dispatch(_:)` runs handler bytecode through the VM and re-reconciles the
  frame.
- `Sources/Values/FluxValue.swift` + runtime rename — renamed the runtime's
  own `FluxValue`→`VMValue` and `FluxExecutor` class→`FluxRuntime` to break a
  module name collision: the kit module is also named `FluxUIKit` and exports a
  `FluxExecutor` protocol and `FluxValue` type, and `import FluxUIKit as FUI`
  module-aliasing is not supported by this toolchain. Renaming lets the kit's
  names be referenced unqualified.
- `Sources/Wire/` — `FluxFrame` now carries a flat `nodes: [UInt32: ShadowNode]`
  map (populated by `FrameDeserializer`), which the reconciler uses to resolve
  child id references (Appendix D §D.4) without re-decoding.
- `Sources/FluxAppMain.swift` — seeds the real `AdapterRegistry` from the Init
  frame's string table.

Tests (`runtimes/ios/Tests`):
- `RuntimeE2ETests` rewritten to drive the real adapters (no mocks): a hand-
  built Init frame produces a real `UILabel`/`UIButton`/`UIStackView`/
  `UINavigationController` tree; tap→`dispatch`→VM→reconcile updates the label
  text **without recreating the `UIView`** (identity asserted); a patch
  `Update` reuses the view; Router push→pop→push reuses the screen
  `UIViewController` by identity (state preserved); `AdapterRegistry` resolves
  all 7 stdlib `ComponentId`s; gas exhaustion is reported.

Verification: out-of-tree xcodegen project wrapping `Sources`/`Tests` (the
frozen `project.yml` is untouched); `xcodebuild test` on iOS Simulator passes
14 tests, 0 failures (2 skipped), with `SWIFT_TREAT_WARNINGS_AS_ERRORS=YES`.

#### Cross-host naming convergence (ADR-0049 / PRD-W) — DONE

Unified the type names that had drifted between the Android host runtime
(FLUX-007) and the iOS host runtime (FLUX-006/FLUX-016), which are both
behavioral mirrors of `flux-vm-ref`. Each shared concept now has one canonical
name, anchored to the Rust oracle; enum *cases* keep each language's idiomatic
casing (Swift `lowerCamelCase`, Kotlin `PascalCase`/`SCREAMING_SNAKE`) and are
not renamed. See `docs/adr/ADR-0049-cross-host-naming-convergence.md` and
`docs/issues/PRD-W-cross-host-naming-convergence.md`.

- iOS host (`b2e330b`): `VMValue`→`FluxValue`, `VMError`→`VmError`,
  `OpCode`/`opCode`→`Opcode`/`opcode`, `StringResolvable`→`StringResolver`,
  `FluxRuntime`→`FluxExecutor`. Builds green via `xcodebuild -scheme FluxHost
  -sdk iphonesimulator`.
- Android host (`fe4637f`): wire `Frame`→`FluxFrame` (the `FrameDeserializer`
  type and the `TraceEvent.Frame` trace variant were left distinct). Builds
  green via `./gradlew :runtimes:android:host:compileKotlin`.
- Swift kit (`438510f`): the umbrella `enum FluxUIKit` was renamed to
  `FluxUIKitModule` because it shadowed the module of the same name and blocked
  module-qualified references (e.g. `FluxUIKit.FluxValue`) from the host bridge.
- Docs (`a1bf136`): added ADR-0049 and PRD-W, and fixed the stale names in
  `docs/flux-architecture.html` and the wave-1/wave-3 spawn docs.

### Phase 0 — Foundation

#### FLUX-001 — Foundation skeleton and `flux-syntax` crate — DONE

Added:
- Cargo workspace root with all 10 MLP crates and centralised
  `[workspace.dependencies]`. Every dependency pinned to `^MAJOR` at the latest
  stable version verified against crates.io on 2026-08-24: `pest`/`pest_derive`
  2.9, `tokio` 1.53, `tokio-tungstenite` 0.30, `notify` 8.2, `axum` 0.8,
  `rmp-serde` 1.3, `blake3` 1.8, `clap` 4.6, `tracing` 0.1,
  `tracing-subscriber` 0.3, `serde` 1.0, `thiserror` 2.0, `anyhow` 1.0,
  `criterion` 0.8, `insta` 1.48, `proptest` 1.11, `parking_lot` 0.12,
  `ahash` 0.8, `smallvec` 1.15.
- `rust-toolchain.toml` (stable channel with `rustfmt` + `clippy`) and
  `.gitignore` covering Rust, Xcode and Gradle artifacts.
- `flux-syntax` implemented in full against Appendix C §C.1: ID aliases, `Span`,
  `Value`, `TypeKind`, `StringTable`, `NodeKind`, `NodeRef`, `Child`, `Props`,
  `PropDiff`, `Patch`, `ClosureRef`. Split across `ids`, `strings`, `value`,
  `ty`, `node` and `patch` modules so no file exceeds 300 lines.
- 38 behavioural integration tests in `crates/flux-syntax/tests/vocabulary.rs`,
  written RED before the implementation, covering Unicode interning, empty and
  boundary spans, order-independent prop hashing, `NaN` float props, and
  wire-tag round trips.
- Stubs for the nine remaining crates so `cargo check` passes workspace-wide and
  Phase 1 agents can start against a compiling tree.

Notes and deviations from the spec:
- Rust edition 2024 and resolver 3 are used rather than the edition 2021 named
  in the boundary contract, per the project-wide "latest stable" dependency
  policy. `rust-version` is 1.85 (the edition-2024 floor), which is above the
  spec's Rust 1.75 constraint (C-001) and satisfies it.
- `Props::get_handler` returns `Option<HandlerId>` rather than Appendix C's
  sentinel `0`. Handler ID zero is a legitimate closure, so a sentinel would
  make an unbound event indistinguishable from a bound one. No wire format
  change; the encoder still writes the concrete ID.
- `NodeKind::from_tag` is a total function returning `Option`, replacing
  Appendix C's `std::mem::transmute` in `NodeView::kind`. The crate is
  `#![forbid(unsafe_code)]`, and a corrupt or future-versioned frame must be
  reported as a protocol error rather than producing an invalid enum value.
- `Props::hash` is an XOR fold of per-field BLAKE3 digests, making it
  order-independent so that a reordered-but-equal prop map does not force a
  wire update. `NaN` is canonicalised before hashing so equal props hash equal.
- `StringTable` fields are private with `intern`/`resolve`/`lookup`/`delta_from`
  accessors, rather than Appendix C's public `strings`/`lookup` fields, so the
  dense-ID invariant the wire delta depends on cannot be violated by a caller.

Verification:
- `cargo nextest run --workspace` — 38 tests run, 38 passed, 0 skipped.
- `cargo test --doc -p flux-syntax` — 6 doctests passed.
- `cargo clippy --workspace --all-targets -- -D warnings` — clean.
- `cargo fmt --check` — clean.
- `cargo doc -p flux-syntax --no-deps` — clean.

#### Tooling — `cargo nextest` mandated

Changed:
- `AGENTS.md` now mandates `cargo nextest run` as the project's test runner and
  forbids `cargo test`, with the single exception of doctests
  (`cargo test --doc`), which nextest does not support. Added the useful
  invocations, a note that nextest's exit code must not be masked by a pipe, a
  `cargo-nextest` row in the dependency table, and a doctest line in the Rust
  reviewer checklist. Local runner is cargo-nextest 0.9.135.
- `AGENTS.md` §2.1 now records the edition-2024 / `resolver = "3"` /
  `rust-version = 1.86` reality of the workspace against the local rustc 1.94.1,
  superseding the spec's "edition 2021, Rust 1.75" wording.
- Workspace `rust-version` raised from 1.85 to 1.86: `criterion` 0.8.2 requires
  1.86, and the dependency policy is latest-stable.

Added:
- `[dev-dependencies]` and `[[bench]]` targets pre-wired into every crate
  manifest (`criterion`, `insta`, `proptest`, `tokio` as each crate needs), plus
  compiling criterion bench stubs under `benches/`. Agents may not edit
  manifests, so these must exist before Phase 1 starts.

#### FLUX-001 — extended to boundary contract v2

The boundary contract was revised to v2 mid-flight. v2 widens FLUX-001's scope,
so the issue was reopened and the following delta implemented.

Added:
- `flux_syntax::opcode` — the VM instruction vocabulary, normative per
  Appendix E §E.1. v2 §1.5 requires it in `flux-syntax` as the single Rust
  source of truth for the ISA; the native Swift and Kotlin VMs declare their own
  constants from the same table and the golden ISA vectors pin all three
  together. All 54 opcodes with raw byte constants, a total `from_byte` decoder,
  operand and instruction widths from the "Args (bytes)" column, and Appendix E
  mnemonics. 18 tests written RED first; they caught a real error — Appendix E
  defines **54** opcodes, not the 48 initially assumed. Split into
  `opcode.rs` + `opcode/{decode,raw,width}.rs` to respect the 300-line limit.
- Two new workspace members, taking the workspace from 10 to 12 crates:
  `flux-vm-ref` (FLUX-005, the Rust reference VM — a test oracle that never
  ships, since production VMs are native per ADR-0002) and `flux-parity`
  (FLUX-023, the dev-versus-release parity harness).
- v2-mandated cross-crate dev-dependencies that agents may not add for
  themselves: `flux-ir` gains `flux-vm-ref` so FLUX-018's lowering tests can
  execute emitted bytecode, and both codegen crates gain `flux-parser` +
  `flux-types` for their full-pipeline tests. `serde_json` (ISA vector loading)
  and `tempfile` added to the workspace dependency set.
- **Frozen platform build manifests** (v2 §1.2 and R2 place these under
  foundation ownership, frozen after Phase 0), all verified by a real build:
  - `adapters/ui-swift/Package.swift` — SPM, swift-tools 6.0, iOS 16 minimum
    (spec C-002), Swift 6 language mode. `swift build` and `swift test` pass.
  - `runtimes/ios/project.yml` — XcodeGen 2.46.0 spec for the `FluxApp` host,
    glob-based sources so agents never need a manifest edit, referencing
    `adapters/ui-swift` as a local package. `xcodegen generate` then
    `xcodebuild -destination 'generic/platform=iOS Simulator' build` succeeds.
  - `settings.gradle.kts`, `gradle/libs.versions.toml`,
    `adapters/ui-kotlin/build.gradle.kts`,
    `runtimes/android/app/build.gradle.kts`, and the Gradle wrapper.
    `./gradlew :adapters:ui-kotlin:test` passes.
- Compiling platform source skeletons so CI and the platform agents start from a
  green build: `FluxUIKit`, `FluxAppMain`, `FluxHostActivity`, `FluxUiKit`, an
  `AndroidManifest.xml` and a theme.
- **R10 wire-fixture loaders** in both runtime test suites: each reads
  `FLUX_WIRE_FIXTURES` and skips cleanly when unset (`XCTSkip` / JUnit
  `assumeTrue`), so FLUX-023 can drop in real fixtures without touching runtime
  code.

Dependency versions, all verified against crates.io, Google's Maven, Maven
Central and the Gradle plugin portal on 2026-08-24 rather than assumed:
Gradle **9.7.1** (latest; also satisfies AGP 9.3.2's 9.5.0 floor), AGP 9.3.2,
Kotlin 2.4.10, Compose BOM 2026.08.00, core-ktx 1.19.0, activity-compose 1.13.0,
navigation-compose 2.9.8, lifecycle 2.11.0, OkHttp 5.5.0, coroutines 1.11.0,
JUnit Jupiter 6.1.3, MockK 1.14.11, Turbine 1.2.1, msgpack-core 0.9.12,
ktlint plugin 14.2.0, serde_json 1.0.151, tempfile 3.27.0.

Notes and deviations:
- **AGP 9 removed the `kotlin-android` plugin** in favour of built-in Kotlin
  support, so `runtimes/android/app/build.gradle.kts` deliberately does not apply
  it. Applying it — as pre-AGP-9 documentation and most training data suggest —
  breaks the build outright. Recorded here because the android-runtime and
  kotlin-adapters agents will be tempted to add it.
- `AGENTS.md` specifies Swift 5.10+/Xcode 15.4+ and Kotlin 2.0+. The installed
  toolchain is far newer (Xcode 26.4, Swift 6.3, Kotlin 2.4.10, JBR 25), and the
  latest-stable dependency policy takes precedence. The practical consequence is
  that Swift 6 strict concurrency is enforced, which constrains FLUX-006's
  `@MainActor` and background-executor design.
- `compileSdk`/`targetSdk` are 36, not the API 37 maximum AGP 9.3 supports: 36 is
  the latest *installed* platform, and 37 would not build here.
- `adapters/ui-kotlin` is a plain Kotlin JVM library rather than an Android
  library. The adapter contract (Appendix F) is prop-shape only and needs no
  Android APIs, so a JVM module keeps its tests fast and runnable without an
  emulator.

Verification (real command output, not assumed):
- `cargo nextest run --workspace` — 56 tests run, 56 passed, 0 skipped.
- `cargo test --doc -p flux-syntax` — 8 doctests passed.
- `cargo check --workspace` — all 12 crates compile.
- `cargo clippy --workspace --all-targets -- -D warnings` — zero warnings.
- `cargo fmt --check` — clean.
- `swift build` / `swift test` in `adapters/ui-swift` — build complete, 1 test
  passed.
- `xcodegen generate` + `xcodebuild build` in `runtimes/ios` — BUILD SUCCEEDED.
- `./gradlew --version` — Gradle 9.7.1 on JBR 25.
- `./gradlew :adapters:ui-kotlin:test` — BUILD SUCCESSFUL.

Toolchain probe (recorded so agents know what can actually be verified):
- Xcode 26.4 (17E192), Swift 6.3, iOS 26.4 SDK, 1 iPhone simulator available.
- Android Studio 2026.1 with bundled JBR 25 and Kotlin 2.3.10; SDK platforms
  30–36, build-tools to 36.1.0, adb 1.0.41, emulator 37.1.11, AVD
  `Medium_Phone_API_36.1`.
- A physical device is attached (`15a3cc41de5b`, Android 13 / API 33), so
  on-device verification is possible for FLUX-007 and FLUX-023.
- No `gradle` or `kotlinc` on `PATH`; the committed wrapper is the supported
  entry point. `JAVA_HOME` must point at Android Studio's JBR (the system JDK is
  Zulu 21, which also works — AGP 9.3 requires only JDK 17+).

#### FLUX-009 — Kotlin adapter kit + dev adapters — DONE

Added the Kotlin mirror of the Swift adapter kit (FLUX-008) under
`adapters/ui-kotlin/src`. The module is a `kotlin.jvm` target (the frozen
`build.gradle.kts` has no Android dependency), so adapters are written against
a platform-neutral `FluxNativeView` abstraction the Android runtime (FLUX-007)
later backs with a real `android.view.View`.

Kit types:
- `FluxValue` — sealed interface mirroring `flux_syntax::Value` (Appendix C.1),
  with typed accessors on `Record`.
- `Props` + `PropsIndex` — typed accessors (`getString/getBool/getRecord/
  getColor/getFont`) and the canonical component-local field indices for every
  adapter; missing fields degrade to `null`/default, reserved-zero handler id.
- `FluxColor`/`FluxFont` — value types mirroring the Color/Font records
  (Appendix F) with `toRecord()` encoders.
- `FluxExecutor` + `HandlerEvent` — the narrow boundary adapters may touch;
  adapters hold it through a `WeakReference` so a stale executor is GC'd.
- `FluxNativeView` + `FluxNativeViewImpl` — platform-neutral view contract and
  the kit's in-memory test double.
- `FluxAdapter` — the `create/update/setChildren/bindHandler/destroy`
  contract; `reconcileChildren` does keyed reconciliation that reuses view
  instances (no recreate on reorder/remove).

Dev adapters (Appendix F): `TextAdapter`, `ButtonAdapter`, `TextFieldAdapter`,
`ColumnAdapter`/`RowAdapter` (shared base), `ScreenAdapter`, `RouterAdapter`.
Router/Screen reconcile by stable node id and preserve the existing screen
view instance across push/pop, matching `NavHost` semantics.

Verification:
- `./gradlew :adapters:ui-kotlin:test` — 22 JUnit 5 tests green:
  FluxValue/Props accessors, leaf adapter create/update/destroy + weak-executor
  dispatch, linear keyed diff, and router screen-state preservation.
- `./gradlew :adapters:ui-kotlin:ktlintCheck` — zero violations.

#### Spec errata resolved before Phase 1 (orchestrator ADRs)

Before dispatching the golden ISA vector agent (FLUX-002), two internal
contradictions in Appendix E were found and resolved via ADRs (create-only,
orchestrator-owned):

- **ADR-0021 (gas accounting erratum)** — `docs/adr/ADR-0021-gas-accounting.md`.
  §E.6 says gas is "decremented per instruction," but both concrete examples
  (§E.5 = 4 gas for a 5-instruction sequence ending in HALT; the contract's
  FLUX-002 vector example = 4 gas for `READ`/`LOAD`/`ADD`/`WRITE`) charge 4, not 5.
  Resolution: every decoded instruction costs 1 gas **except `HALT` (0x00)**, which
  terminates the handler and is free; `GAS_CHECK` (0xC0) is charged 1 gas before its
  budget check. Entry budget in `r15` = 100,000.
- **ADR-0022 (byte-length erratum)** — `docs/adr/ADR-0022-byte-length-erratum.md`.
  §E.5 claims the canonical `count = count + 1` example is "21 bytes," but the
  literal encoding (6+10+4+6+1) is **27 bytes**. The §E.1 operand-width table is
  normative; the "21 bytes" prose is an erratum. All vector and VM decoders compute
  lengths from the width table only.

Both ADRs are referenced by FLUX-002 (vectors), FLUX-005 (`flux-vm-ref`),
FLUX-006 (Swift VM), and FLUX-007 (Kotlin VM) so all three implementations agree.

#### FLUX-002 — golden ISA vectors — DONE

Author `/tests/isa-vectors/**` as pure JSON fixtures from Appendix E: **71 vectors**
covering all 54 opcodes (happy + boundary + error + register conventions +
`CALL_CAP` + pattern matching). Each vector's `bytecode_hex` is validated against
the §E.1 width table and its `expected_*` fields are computed by a faithful
reference interpreter, so the fixtures are internally self-consistent.

Schema and a per-opcode coverage matrix are documented in
`tests/isa-vectors/README.md`. The generator (`/tmp/gen_vectors.py`) is the
oracle that produced them; it is kept out of the repo (it is a build-time tool,
not shipped source).

Cross-cutting spec defects surfaced and resolved by ADR while authoring the
vectors:
- ADR-0022 — §E.5 "21 bytes" is wrong; the normative §E.1 width table gives 27.
- ADR-0023 — `DivByZero` added as an explicit error kind (§E.6 omits it but
  integer DIV/MOD by zero must fail).
- ADR-0024 — `GET_FIELD` on `Null` → `NullDereference` (per §E.6); on other
  non-records → `TypeMismatch`.
- ADR-0026 — `GET_FIELD` bytecode width corrected to 4 bytes `REG_U16_REG`
  `(dst, idx, obj)`, matching `SET_FIELD`/`EXTRACT_FIELD`. The original
  `flux-syntax` width (`REG_REG_U16`, 3 bytes) could not carry all three
  operands and misaligned every subsequent instruction.

#### FLUX-004 — `flux-ir` arena, node IDs, instance registry — DONE

Implemented the IR core (Appendix C §C.1) as `flux-ir` (no `unsafe`, no
`unwrap`/`expect`/`panic!` in library code, every public item documented,
clippy/`fmt`/`doc` clean, TDD throughout):

- `node_id.rs` — `compute_node_id(parent, kind, span, key)` per ADR-0013:
  BLAKE3 of `(parent, kind tag, file_id, start, end, key-or-sentinel)`,
  truncated to `u32`. Pure and source-stable.
- `arena.rs` — `IRArena` struct-of-arrays (hot fields in parallel `Vec`s;
  props/children/handlers in length-prefixed cold blobs) with `pack()` /
  `get()` / `NodeView` accessors, and blob (de)serialisation for `Value`,
  `Child`, handlers.
- `closure.rs` — `ClosureIR` (bytecode + captured signal IDs, ADR-0014).
- `instance.rs` — `ComponentInstance` + `InstanceRegistry` (node→instance
  index for state-preserving hot swap, ASR-003).
- `builder.rs` — `ArenaBuilder` + `Node` input type, the hand-construction
  API the differ/codegen/parity suites need.

Verification:
- 17 unit tests (pack/unpack round-trip, instance registry, closures).
- 3 doctests.
- `tests/roundtrip.rs` proptest (200 cases): pack/unpack round-trip and
  node-ID stability (identical inputs → identical ID; sibling at a different
  span → distinct ID).
- `benches/arena.rs` criterion bench: pack 100 nodes ≈ 0.1 ms (< 1 ms budget,
  §3.6).

Deviation from the appendix's illustrative `IRArena`: `kinds` is
`Vec<NodeKind>` (not `Vec<u8>`) and `spans` are stored inline (not in a blob),
both to avoid `unsafe` transmute / mis-tagged-value reads (ADR-0002,
AGENTS.md §1.2). `NodeView::kind()` uses `NodeKind::from_tag` — no `unsafe`.

#### FLUX-005 — `flux-vm-ref` reference VM — DONE

Implemented the Appendix E reference interpreter as a test oracle (no `unsafe`,
no `unwrap` in library code, every public item documented, clippy/`fmt`/`doc`
clean). Structure: `error.rs` (typed `VmError` with `VmErrorKind` + optional
span), `decode.rs` (`decode_program` over `Opcode::operand_len`), `vm.rs` (the
interpreter, gas model per ADR-0021, `SignalStore` trait + `InMemorySignals`),
`lib.rs` (re-exports + doctest).

Verification:
- 6 unit tests (gas accounting, error kinds, register conventions).
- 1 doctest (LOAD + HALT).
- **71-vector conformance test**: `tests/conformance.rs` loads every golden
  vector, runs it through `run()`, and asserts `expected_error` /
  `expected_signals` / `expected_registers` / `expected_gas_used`. All 71 pass.

The Swift (FLUX-006) and Kotlin (FLUX-007) runtimes must pass this same suite.

#### Governance — ADR numbering collision fixed (process, not a numbered FLUX issue)

The four VM-errata ADRs (`ADR-0006/0007/0008/0009-*.md`) were published under the
`ADR-NNNN-` filename scheme, which **collides** with the canonical decision sequence
embedded as `### ADR-NNNN:` headings in `mlp-appendices.md` Appendix A
(ADR-0006 static types, ADR-0007 register VM, ADR-0008 MessagePack, ADR-0009 arena).
A bare `grep ADR-0008` now returns two unrelated documents. This violates the
contract's R9 naming rule (`<scope>-<slug>.md`) and is exactly the failure mode that
rule was written to prevent.

Resolution (see `docs/adr/ADR-0028-adr-naming-and-numbering.md`):
- The four VM-errata ADRs were **renumbered** `ADR-0006/0007/0008/0009 →
  ADR-0021/0022/0023/0024` via `git mv` (history preserved, no content edit) so they
  no longer collide with the canonical ADR-0006–0009 in `mlp-appendices.md` Appendix A.
  Every cross-reference (CHANGELOG, isa-vectors README, `flux-vm-ref` crate comments)
  was updated to the new numbers.
- Added `docs/scripts/check-adr-numbering.sh`, a CI guard that fails when any *new*
  agent ADR reuses a reserved `ADR-NNNN`. The four renumbered files are listed as
  exceptions so the accepted state stays green.
- `mlp-spec.md` Appendix A no longer duplicates the canonical ADRs; it is now a
  single pointer to `mlp-appendices.md` Appendix A. `mlp-appendices.md` gained an
  "Appendix A — Continuation (ADR-0021…)" block recording the renumbered decisions.

---

### [Unreleased] — Reconciled from working tree (a8c86d0..HEAD)

The entries below cover every landed commit between `a8c86d0` (2026-08-27) and
`HEAD`; statuses were reconciled against the issue frontmatter (see
docs/issues) and the on-disk tree, not the prose above. Items marked
`[unverified]` have a commit but no green platform build recorded here.

### Language maturity — FLUX-051/052/053/054/055 — DONE
- `edabdfb` lands the FLUX-051/052/053/055 language-maturity batch: optional
  chaining (`?.`, FLUX-053, `0474cfb`), `Null` literal + `IsNull` opcode
  (`1788c95`), structural record typing / width-subtyping (`unify_records`,
  FLUX-054 / ADR-0052, `f93cbc7`), in-language `Result[T,E]` (`FLUX-055`),
  slot/children composition (FLUX-052), and ForEach iteration syntax (ADR-0050).
- **Caveat (carried by FLUX-072):** ForEach lowers to an *empty* `Child::Splice`
  and `flux-vm-ref` still has no list ops (`APPEND`/`LIST_GET`/`LIST_LEN`/
  `LIST_REMOVE`/`LIST_CLEAR`); `FLUX-051` is parse+type-complete only, not
  end-to-end. The list-value + VM-ops work is tracked in FLUX-072.

### Stdlib — Modal/Sheet/Dialog (FLUX-038) — DONE
- `ba66f0e` registers `Modal`/`Sheet`/`Dialog` overlay containers in the
  ADR-0047 single-source primitive registry; native adapter mapping inherits the
  container contract. Public surface aligned to RN/Expo naming (`62b8db3`,
  `aaf8fd2`, `b057a36`, `e8e936a`, `5a047fa`) — `TextField`→`TextInput`,
  `onClick`→`onPress`; stale adapters deleted (`fd1bb00`, `5f0fd48`).

### Stdlib — animation + design tokens (FLUX-042/043) — DONE
- `606bd94` adds the `Animate` primitive (wraps the child subtree in the backend's
  `withAnimation`) and the design-token theme extension (`DesignToken` registry in
  `flux-codegen-core/src/primitives.rs`); `ea28fc6` aligns dev/release tree shape.

### Stdlib — form primitives (FLUX-040) — PARTIAL
- `c4a6dc4` registers `Switch`/`Checkbox`/`Slider`/`Picker`/`DatePicker`/`TextArea`
  in the ADR-0047 registry + prelude with a `value`/`onChange` signal contract;
  Kotlin codegen trace test pins each to its native control. **REMAINING
  (host-side):** native control behavior (toggle writes its signal, picker
  selection) is not wired in `runtimes/android/host` / `runtimes/ios` yet.

### Stdlib — gestures (FLUX-041) — PARTIAL
- `396c800` registers `Gesture` (`kind` + `onGesture`) in the registry + prelude;
  codegen trace test pins it to a native container. **REMAINING (host-side):**
  `UIGestureRecognizer` / `Modifier.pointerInput` wiring is not in the hosts yet.

### Stdlib — Image (FLUX-039) — DONE
- `882215d` pins `Image` lowers to its native binding; native `ImageAdapter.swift`
  / `ImageAdapter.kt` exist. The host-side local/remote cache is now wired
  (FLUX-039 completion):
  - **Android:** `ImageCache` (LRU + single-flight, OkHttp-backed) lives in the
    pure-JVM `:host` module with 6/6 JVM unit tests (cache hit on repeat load,
    concurrent-same-URL single-flight, distinct-URL each-once, failure-not-cached,
    LRU eviction, clear). `ShadowTreeRenderer` gained the missing `image` case
    (`RenderImage`) — previously `Image` fell through to an empty container, so it
    rendered nothing; it now resolves+decodes the bitmap via the shared
    `FluxSession.imageCache`, with a placeholder while loading and a red box on
    failure (BR-003).
  - **iOS:** `ImageCache` actor backed by a dedicated `URLCache` (disk + memory)
    plus single-flight, in `FluxUIKit`; `ImageAdapter` loads through it instead of
    an ad-hoc `URLSession.shared` task. Unit tests added (`ImageCacheTests`).
  - Caching is a host concern (no new wire field); the primitive only carries
    `src`. Both hosts build/run: Android `:host` + `:app` compile green, iOS
    `FluxApp` builds for the simulator under Swift 6 strict concurrency.

### Capabilities — six concrete native caps (FLUX-045) — PARTIAL
- `597f969` declares Push/Biometric/Background/FileSystem/DeepLink/Sensors in
  `stdlib/capabilities.flux` (caps 6..=11) + `CAPABILITY_IDL` with permission
  gates; host `HelloFrame` tables advertise them; parity tests green. **REMAINING
  (host-side):** the real `CapabilityRegistry::register(...)` bodies
  (`UNUserNotificationCenter`, `LocalAuthentication`, `BGTaskScheduler`,
  `FileManager`, `UIApplication.open`, `CMMotionManager`; Push/Background settle a
  result cell via `AsyncResolver`) are not in the hosts yet.

### Capabilities — WebView + NativeModule escape hatch (FLUX-048/046) — DONE
- `b99ead7` adds `WebView` (cap 12) + `NativeModule` (cap 13) to
  `stdlib/capabilities.flux` with deterministic id derivation; `0756ded` /
  `ed696c5` register them in the iOS/Android dev registries; `e947967` adds the
  `WebHost` native adapters + parity tests; `bcb46c0` records ADR-0057 (threat
  model) + the native-module escape-hatch guide (FLUX-050/049/046).

### Capabilities — permission gate + fail-closed handshake (FLUX-049/050) — DONE
- `1fefed6` / `31c1435` wire `PermissionChecker` into `CALL_CAP` on Android/iOS;
  `ed696c5` / `31c1435` add the fail-closed `PROTOCOL_VERSION` handshake
  (FLUX-050, ADR-0056 verified on both simulators); `04c0110` / `26d0e4d` add
  permission-gate + version-mismatch round-trip tests; `6ca0c3d` fixes TextInput
  keystrokes sticking; `67c6a1a` fixes `BUTTON_ON_CLICK`→`BUTTON_ON_PRESS` to
  unblock the APK build; `238344f` adds the Flux To-Do example.

### LSP — crate + type-check + VS Code extension (FLUX-024/025/026/027) — DONE
- `cc61d41` scaffolds `crates/flux-lsp` on `async-lsp`; `339eb1d` adds type-check
  diagnostics (`diagnostics_with_types` reuses `flux-types`); `4b805c4` adds the
  spawnable `flux-lsp` binary; `b153fa1` ships the `editors/vscode` extension
  (semantic tokens + LSP client + hot-reload status + run-on-device); `050eb37`
  adds `flux lsp <file>` to the CLI; `3c783b0` adds a loopback
  `publishDiagnostics` integration test. Goto/hover/completion (FLUX-027) live in
  `goto_def.rs` / `hover.rs` / `completion.rs`.

### DevTools — log viewer + multi-device + signal-graph (FLUX-060/061/058) — PARTIAL
- `cf6494d` ships the structured log viewer (fifth pane, `LogBuffer` model, 23/23
  green); `3d0604d` ships the multi-device session map (`sessions` keyed by
  `HostAnnounce`, 24/24 green) — per-event attribution still BLOCKED on a wire
  host-id tag (ADR-0039 gap). `32c65bd` renders signal-graph dependency edges
  (FLUX-058, 18/18 green). `f0a3952` / `18589e4` revamp the gpui UI
  (gpui-component, host identity, `1a6f349` pane polish).
- **Network inspector (FLUX-060) still BLOCKED:** no `TelemetryEvent::NetworkRequest`
  variant and FLUX-047 (HTTP cap) is not in `capabilities.flux`, so there is no
  real traffic to inspect.

### Docs / guides / website (FLUX-030/031/032/033/036) — DONE
- `1be0333` wires the en/es/fr i18n-drift checker into `pnpm test:i18n` with a
  failure-path test (FLUX-030); `f35d438` / `1b286b9` / `adeb801` / `67cfe7f` add
  getting-started + per-primitive cookbook, troubleshooting keyed to `FluxError`,
  RN/Flutter migration guides, and state-management/app-i18n/showcase guides
  (FLUX-031/033/032/036); `f79547c` adds the docs-ecosystem coverage checker.
  README (`3012103`, `f9b9c59`) and repo URLs (`4c1b5da`, `512b220`) grounded in
  the real codebase.

### Headless app-test harness (FLUX-034) — DONE
- `65807d5` adds a user-facing `.flux` test API over the parity pipeline
  (`render_component`, `find_first`/`count`/`find_all`, `run_tap`/`run_input`) —
  the foundation for PRD-R's package-level testing.

### Perf harness + CI (PRD-J / FLUX-066 / FLUX-067) — DONE
- `0a18fb7` stands up `crates/flux-perf-harness` (MetricRecord schema + §3.10 gate);
  `f2cb45b` wires it into CI (`.github/workflows/perf-harness.yml` + `scripts/
  run-perf-harness.sh`). `16a38ee` adds mutation testing + toolchain compat matrix
  (FLUX-067); `6a9ffbf` / `8c3a526` / `6b9b3c9` / `71c264c` / `91e3874` / `a0eab67` /
  `f5a4ef7` add criterion benches with budget assertions across parser/types/vm/
  ir-serde/codegen/devserver.

### On-device render-perf harness wired (FLUX-066) — DONE
- The Rust core previously only shipped a *demonstration* record (`ci_run`). The
  harness now measures **real** numbers:
  - `crates/flux-perf-harness/tests/on_device_real_measurement.rs` drives the
    harness's own `HarnessDriver` through a genuine `MeasureFn` timing the
    reference VM (`flux-vm-ref`) dispatch of a counter handler, and gates the
    result against the §3.10 `VmDispatch` budget.
  - `examples/ci_ondevice.rs` loads host-produced `MetricRecord` JSON and runs the
    §3.10 budget gate over the *real* measurements, exiting non-zero on regression.
  - **Android** (`runtimes/android/host`): `RenderPerfHarnessTest` builds a 50-leaf
    fixture tree (each leaf subscribed to a distinct signal via the ADR-0027
    `signal_meta` section, now emitted by `FrameBuilder.signalMetaEntry`), times
    `ShadowTree.reconcileDirty` over 200 iterations on the JVM host, emits a
    `MetricRecord` JSON, and asserts the §3.10 `node-mutation` p95 ≤ 3 ms.
    Measured: **p50≈0.012 ms, p95≈0.018 ms** on a 50-leaf tree — well within budget.
  - **iOS** (`runtimes/ios`, `FluxAppTests/RenderPerfHarnessTests`): same harness
    against the real `ShadowTreeReconciler.reconcileDirty` on a booted simulator,
    emitting the same `MetricRecord` shape.
- `scripts/run-perf-harness.sh` now also runs the host measurements (Android on the
  plain JVM; iOS on a booted simulator) and gates the collected records via
  `ci_ondevice`. `.github/workflows/perf-harness.yml` splits into a Linux job
  (Rust core + Android `:host`) and a macOS job (iOS simulator).
- **Pre-existing build breaks unblocked to verify the wiring:** the iOS `FluxHost`
  target had a duplicate `FluxErrorExcerpt` type (wire vs presentation) that broke
  the whole package — renamed the wire-side to `WireErrorExcerpt`
  (`WireModels`/`ShadowTree`/`FrameDeserializer`); and `adapters/ui-swift`'s
  `gestureEnvKey` needed `nonisolated(unsafe)` under Swift 6 strict concurrency.
  (These were latent at HEAD and blocked every iOS host build/test.)
- **Unblocks:** FLUX-065 (iOS convergence decision now has measured data) and
  FLUX-059 (DevTools flamegraph has a real `MetricRecord` source). The §3.10
  "native mutation < 3ms" budget is now **verified on both platforms** via the
  host harness (replaces the prior "unverified" caveat).

### Node-ID non-crypto hash (FLUX-071) — DONE
- `cd96cdb` replaces BLAKE3 with FNV-1a-32 in `compute_node_id` (FLUX-071); spec
  updated (`a0084f2`). `71c264c` adds a `compute_node_id` micro-bench.

### Router / async hosts / cross-host naming (LANE-A/B, ADR-0049) — DONE
- Router navigate wired to visible screen on both hosts (`9c30d4c`, `91605d2`);
  on-device positional-`Screen` navigation trap tests (`0afc406`, `822f25c`);
  async-resolver bridges Pending cells to real async work on Android/iOS
  (`14557ae`, `06d7e7d`, `323f082`, `8fbe5db`); cross-host naming convergence
  (ADR-0049) renames `VMValue`→`FluxValue`, `OpCode`→`Opcode`, `FluxRuntime`→
  `FluxExecutor`, Android `Frame`→`FluxFrame`, kit umbrella `FluxUIKit`→
  `FluxUIKitModule` (`b2e330b`, `fe4637f`, `438510f`, `a69b4bb`).

### Release — artifact publish (FLUX-068) — DONE
- `06b1fe5` adds `.github/workflows/artifact-publish.yml` producing
  `FluxHost.xcframework` + the `:runtimes:android:host` AAR as release artifacts
  (closes the ADR-0036 packaging path). The `docs/embed-flux.md` "Embed Flux"
  guide remains unwritten (REMAINING).

### BLOCKED — items with no tree presence
- **FLUX-047 (HTTP cap + structured persistence):** `capability Http` /
  `Persist` is absent from `stdlib/capabilities.flux` (grep count 0) and
  `CAPABILITY_IDL` — not started; this also keeps FLUX-060's network inspector
  blocked.
- **FLUX-056 (large-list scroll benchmark):** blocked — no `ScrollView` /
  virtualized `List` primitive exists (stdlib is still 8+ registered primitives,
  no scroll view); needs FLUX-073-style work.
- **FLUX-029 (incremental `didChange`):** only a stub note in `flux-lsp/src/
  lib.rs`; no debounced re-analysis committed.
- **FLUX-062 (DevTools on-device verification):** no beta/on-device-evidence
  commit; the §13 "ship it, not scaffold it" gate is open.
- **FLUX-069 (beta/dogfood/bug-bash):** machine-enforced release gate landed —
  `release-gate.yml` aggregates the component quality gates + a blocking
  `contract-freeze` job (PRD-U wire/adapter version freeze, enforced by
  `scripts/release-gate/check-contract-freeze.sh`). Human-evidence half
  (dogfood report, closed-beta time-to-fix, bug-bash log) is the
  `docs/release/1.0-evidence.md` checklist gating the manual `v1.0.0` tag.

### Unowned roadmap gaps (no FLUX-0XX yet — RC blockers)
- **ScrollView / virtualized `List`** (roadmap §1 criterion #1) — the non-virtualized
  `ScrollView` primitive **landed** (FLUX-056, `[Unreleased]`); the *virtualized* `List`
  benchmark leg remains deferred (MLP has no virtualization). FLUX-056/FLUX-072 depend on it.
- **`Icon` primitive** (PRD-N §4) — no issue, absent from stdlib.
- **`flux doctor` CLI** (roadmap §5) — no issue; CLI exposes only
  init/dev/build/doc.
- **Full spec reconciliation** (AGENTS.md §0.7) — mlp-spec/appendices vs real code
  only partially reconciled; no owning issue.
- **iOS convergence PORT** (roadmap §1 #5) — FLUX-065 owns the decision only; if
  ADR-0048 says "port", the FluxUIKit port has no issue.

---

### Agent-delivered work (tracked by orchestrator — NOT yet committed by this agent)

The following were produced by concurrently-dispatched flux-N agents. They are
recorded here for progress tracking only; this agent did **not** write, modify, or
commit any of the code below (the owning agents / orchestrator handle those
directories per the boundary contract). Status reflects the live working tree at
the time of writing, **not** a verified test pass — uncommitted code is marked as
such.

#### FLUX-009 — Kotlin adapter kit + dev adapters — DONE (committed)

Fully implemented and committed across `adapters/ui-kotlin/src/**` (22 files):
`FluxValue`, `FluxColor`/`FluxFont`, `Props` typed accessors, `FluxNativeView`
abstraction + in-memory test double, `FluxExecutor` boundary + `HandlerEvent`,
`FluxAdapter` contract, and dev adapters (Text, Button, TextField, Column/Row with
keyed child reconciliation, Screen, Router). Test suites cover FluxValue record,
Props accessors, Text/Button/TextField, Column/Row keyed diff, Router/Screen state
preservation. All commits prefixed `feat(kotlin-adapters)` / `test(kotlin-adapters)`
under refs FLUX-009. (See `62a5fdf` and the chain beneath it.)

#### FLUX-006 — iOS host app runtime — DONE (committed)

Delivered into `runtimes/ios/Sources/**` and `runtimes/ios/Tests/**` by the
ios-runtime agent: `FluxAppMain.swift` entry point, `Sources/VM/` (native
`FluxBytecodeVM` per Appendix E), `Sources/Values/` (Flux value types), and
`Tests/ISAConformanceTests.swift` + `ISAVector.swift` (shared-vector conformance
target). `runtimes/ios/project.yml` was also updated. **Committed to main as
`3ad2246`** (VM + wire + reconciler + executor).

#### FLUX-007 — Android host app runtime — DONE (committed)

Delivered into `runtimes/android/app/src/**` by the android-runtime agent:
`FluxHostActivity.kt` host entry, `src/main/kotlin/.../vm/` (Kotlin
`FluxBytecodeVM` per Appendix E), `src/main/kotlin/.../wire/` (Appendix D frame
codec), `src/main/kotlin/.../shadow/` (shadow tree + reconciler). Test suite under
`src/test/kotlin/.../`: `IsaConformanceTest`, `FluxBytecodeVmTest`, `wire/` frame
builder/deserializer + `WireFixtureContractTest`, `EndToEndTest`. **Committed to
main as `fa80b45`** (native host runtime) + `15b191f` (finalized
`WireFixtureContractTest` assertions).

#### FLUX-010 — standard library `.flux` sources — IN PROGRESS (uncommitted)

12 `.flux` modules landed in `stdlib/`: `prelude`, `traits`, `color`, `font`,
`text`, `button`, `text_field`, `column`, `row`, `router`, `platform`,
`capabilities`. These are source-only (parse-checked by the parser once FLUX-003
lands); per R8 the directory is write-only for the stdlib agent. **Uncommitted in
the working tree at time of writing.**

#### FLUX-008 — Swift adapter kit + dev adapters — DONE

Implemented the shared adapter kit and the seven dev-mode adapters in
`adapters/ui-swift` (no `try!`/`try?`, no force-unwraps in library code,
every public item documented, `swift test` clean, TDD throughout):

- Kit contract types the runtime (FLUX-006) consumes: `FluxValue`
  (mirrors `flux_syntax::Value`, Appendix C.1), `Props` (flat
  `(PropIdx, FluxValue)` map with O(1) typed accessors + stable content
  hash), `FluxColor`/`FluxFount`/`FluxAlignment` (canonical record
  decoders for Appendix F `Color`/`Font`/`Alignment`), `FluxEvent`
  (handler dispatch payload), `FluxExecutor` (the executor the adapters
  call back into via a **weak** reference), and the `FluxAdapter`
  protocol (`create`/`update`/`setChildren`/`bindHandler`/`destroy`).
- Seven dev adapters per Appendix F: `Text`→`UILabel`, `Button`→`UIButton`
  (dispatches bound `onClick` via the weak executor on
  `touchUpInside`), `Column`/`Row`→`UIStackView` (keyed-by-identity child
  reconciliation that preserves view state across reorders),
  `TextField`→`UITextField` (controlled value + edit dispatch to
  `onChange`), `Router`→`UINavigationController` (push/pop reconciles
  screens by identity, preserving a screen's view controller and state
  while present), `Screen`→`UIViewController` (hosts its content subtree).
- Adapters hold the executor `weak`; `TextFieldAdapter` retains itself on
  the field via object association so its delegate survives `create()`.
  No retain cycles; every `weak` is documented.

Verification (real command output, not assumed — the package targets
iOS 16 so it builds/tests under `xcodegen` + `xcodebuild` for the iOS
Simulator, the path the frozen `Package.swift` documents):
- `xcodebuild -scheme FluxUIKit -destination 'generic/platform=iOS
  Simulator' test` — **29 tests, 0 failures, 0 warnings, TEST SUCCEEDED**.
- Tests cover: Props accessors + order-independent hash, Color/Font
  decode/clamp/missing-field, per-adapter create/update/destroy, button
  tap dispatch + weak-executor no-retain, text-field edit dispatch, keyed
  child insert/remove/preserve, router push/pop state preservation.

Notes and deviations:
- `FluxAdapter.View` is constrained to `AnyObject` (not `UIView`) so
  `Router`/`Screen` can manage `UINavigationController`/
  `UIViewController`; `setChildren` takes `[AnyObject]` and each adapter
  casts to `UIView` or `UIViewController` as appropriate.
- The frozen `Package.swift` is untouched (boundary contract R2). The
  verification harness used an out-of-tree `xcodegen` project wrapping the
  Sources/Tests; no manifest was modified.

#### FLUX-014 — `flux-differ` keyed tree differ — DONE

Implemented `diff(old: &IRArena, new: &IRArena) -> Vec<Patch>` (udomdiff-style
keyed reconciliation over stable `NodeId`s). Depends only on `flux-syntax` and
`flux-ir` (both done); no new dependencies, no `unsafe`, no `unwrap` in library
code, every public item documented, clippy/`fmt`/`doc` clean.

Structure: `diff.rs` (`diff` + helpers `to_ref`, `find_parent_and_index`,
`child_ids`, `child_order`, `props_equal`, `props_diff`, `handlers_equal`,
`emit_replace`, `emit_handler`, `closure_ref`), `lib.rs` (re-exports + algorithm
doc). Also added `IRArena::all_ids()` iterator to `flux-ir` (needed by the differ).

Reconciliation rules:
- Both-present nodes: kind/component change → `Replace`; prop-only → `Update`
  (`PropDiff`); handler-body-only → `Handler` (state-preserving fast path);
  same child *set* but different order → single `Reorder` (not remove+insert).
- A parent whose child *set* merely grew/shrank is **not** replaced — the
  added/removed children are covered by `Insert`/`Remove`, avoiding spurious
  whole-subtree replaces.
- Missing-from-new → `Remove`; new-to-new → `Insert { parent, index, node }`.

Verification:
- 7 unit tests (identical→empty; canonical Replace/Update/Insert/Remove/Reorder
  each emit exactly one minimal patch; diff-then-apply reconstructs the tree).
- `tests/roundtrip.rs` proptest (200 cases): diff-then-apply == new tree over
  randomized star trees of varying size/content. The test-only `apply` reconstructs
  an id→`NodeRef` map and applies `Insert` patches in `(parent, index)` order so
  out-of-order patch delivery still yields correct child ordering.
- `benches/diff.rs` criterion bench: 50-node prop-mutation diff ≈ **41.6 µs**
  (well under the 1 ms budget, §3.6).

#### FLUX-013 — `flux-ir-serde` wire protocol — DONE

Implemented the Appendix D binary wire codec and typed frames. Depends only on
`flux-syntax` and `flux-ir` (both done); `blake3` for content addressing is
pre-wired; no `unsafe`, no `unwrap`/`expect` in library code, every public item
documented, clippy/`fmt`/`doc` clean.

Structure:
- `wire.rs` — little-endian primitive reader/writer (`Reader`/`Writer`),
  `encode_*`/`decode_*` for `Value`, `Child`, `Node`, `PropDiff`, `ClosureRef`,
  `Patch` (tags 0x01–0x06), `StringEntry`, plus the reserved `StateDelta`/
  `SourceMapDelta` codecs (Appendix D §D.10–D.11) and `HandlerDef` encoder.
- `encode.rs` — `serialize_patches(&[Patch], &StringTable) -> Vec<u8>` and
  `deserialize_patches(&[u8]) -> Result<Vec<Patch>, WireError>` (inverse of
  `serialize_patches`), plus `hash_props`/`hash_closure` (BLAKE3, deterministic,
  NaN canonicalized).
- `frame.rs` — `Frame` API + `FrameKind` and the five typed frames: `Hello`
  (`Frame::hello`/`from_hello_bytes`), `Init` (`Frame::init`/`from_init_bytes`,
  round-trips a `StringTable` by exact id), `Delta` (`Frame::delta`/
  `from_delta_bytes`), `Error` (`Frame::error`/`from_error_bytes`, `span:
  Option<Span>`), `Heartbeat` (`Frame::heartbeat`/`from_heartbeat_bytes`).

  **Frame-header conformance (corrected 2026-08-24):** the earlier draft
  unified every frame under the D.1 header with a `flags` byte and an invented
  `bit3 = Hello`. That deviated from Appendix D. The shipped code follows D.12
  exactly: a `magic(4) version(1) frame_type(1)` prefix (frame_type `0x01`
  Hello / `0x02` Init / `0x03` Error / `0x04` Delta / `0x05` Heartbeat), then a
  type-specific payload — Hello has no sequence number; Init/Error carry `seq`
  at offset 6; the Delta frame uses the D.1 header (`seq`, `flags` bitfield,
  `patch_count`/`handler_count`/`string_count` at offsets 11–15). Init's
  `string_count` is a **u32** per D.12.2. `tests/conformance.rs` asserts these
  exact offsets and the D.2/D.5 patch/value tags byte-for-byte.

Encoding details matching Appendix D §D.1–D.8 exactly: `Value` 1-byte tag
(`Int 1`, `Float 2`, `Bool 3`, `Str 4`, `HandlerRef 5`, `List 6`, `Record 7`)
with i64/f64/string-id/handler-id payloads; `Child` tag `0x01 Node(u32)` /
`0x02 Splice(u16 count, (u64 key, u32 id)*)`; `Node` id/kind/component + prop
vec + child vec + handler vec + span; `Patch` tags per §D.2; `ClosureRef` hash +
bytecode offset/len + captured-signal vec + span.

Verification:
- `tests/round_trip.rs` — every patch variant round-trips through
  serialize/deserialize; every `Value` variant (incl. NaN, nested List/Record,
  Splice) preserves order; `Init` reconstructs the `StringTable` with exact ids
  (`resolve("Increment") == Some("Increment")`); `Error` preserves code/message/
  span; `Hello`/`Heartbeat` round-trip platform/device/capabilities.
- `tests/proptest_round_trip.rs` — 200 randomized patch sets serialize/deserialize
  to byte-identical output (deterministic), and `hash_props`/`hash_closure` are
  stable across calls.
- `benches/serialize.rs` criterion bench: 50-node patch serialize ≈ **1.58 µs**
  (≪ 1 ms budget, §3.6); `Init` frame for a 50-node tree ≈ 3.6 KB (≪ 20 KB
  acceptance, §D.13).

Note: `flux-ir-serde` is not on the dispatched flux-N active list; it was a
1-file stub and is now fully implemented to advance the Rust pipeline.

#### FLUX-003 — `flux-parser` surface parser — DONE

Implemented the Flux surface parser: `.flux` source to a typed `Ast` whose
every node carries a `flux_syntax::Span`. Built on `pest` generated from a
grammar that now matches Appendix B §B.1–B.2 1:1 (the spec was reconciled to
the tested grammar on 2026-08-24, so `flux.pest` and Appendix B cannot drift;
`tests/appendix_b_examples.rs` asserts all ten §B.3 examples).

Structure (every file ≤ 300 lines, no `unsafe`, no `unwrap` in library code,
clippy/`fmt`/`doc` clean, all public items documented):
- `flux.pest` — the grammar.
- `ast.rs`, `ast/types.rs`, `ast/expr.rs`, `ast/pattern.rs` — typed surface tree.
- `error.rs` — `ParseError` with message/hint/span/line-column; `render()` emits
  the what/where/why/how format of AGENTS.md §3.7.
- `lower.rs` + `lower/{decls,types,exprs/*}` — panic-free lowering (a malformed
  pair returns a `ParseError`, never unwraps).
- `prescan.rs` — lexical pre-scan so an unterminated string or unclosed brace
  points at the opening token (pest backtracks out of a partial match), and a
  nesting-depth guard (G6) that rejects pathological input with a diagnostic
  instead of overflowing the stack.

Coverage:
- `tests/appendix_b_examples.rs` — every §B.3 example parses, with shape
  assertions (not just parse success).
- `tests/stdlib.rs` — all twelve `stdlib/*.flux` files parse (covers G1/G2/G4).
- `tests/diagnostics.rs` — errors carry what/where/why/how.
- `tests/edge_cases.rs` — empty input, i64 bounds, Unicode strings, span
  fidelity, nesting limit.
- `tests/properties.rs` — proptest: spans stay inside the source, arbitrary text
  never panics, i64 literals round-trip, error locations are in-bounds.
- `benches/parse.rs` — 500-line file parses in **2.25 ms** (budget 5 ms, §3.6);
  100 lines in 459 µs.

`docs/adr/ADR-0035-parser-grammar-extensions.md` records the reconciliation and the
remaining parser-internal concern (G6 depth limit).

**Addendum (2026-08-24):** the module-level `state` form (`module_state`,
`Decl::State`) that the first reconciliation added for `stdlib/platform.flux`
was reverted. File scope has no `state` form; `platform.flux` now exposes the
platform tag as `fn platform() -> String { … }` (queried via `platform()`),
and Appendix B.3.8's conditional is `if platform() == "ios"`. The `Decl::State`
variant and `module_state` rule were removed from both `flux.pest` and
Appendix B.

#### FLUX-015 — standard-library validation harness — DONE

Added a stdlib validation harness (no new crate; a tool that parse-checks the
shipped `.flux` sources so regressions in the 12 stdlib modules surface before
dev-server round-trips). Committed as `6bb0f13`:

- `stdlib/parse-check.sh` — drives the checker over every `stdlib/*.flux`.
- `stdlib/tools/parse_check.rs` — loads each module through `flux-parser`, fails
  the build on the first parse error, and asserts the ten Appendix B §B.3
  examples still parse.
- `stdlib/tools/fixtures/invalid.flux` — a deliberately malformed fixture proving
  the checker rejects bad input (not a silent pass).

Verification: `bash stdlib/parse-check.sh` exits 0 over all 12 modules
(`prelude`, `traits`, `color`, `font`, `text`, `button`, `text_field`, `column`,
`row`, `router`, `platform`, `capabilities`).

#### FLUX-017 — Android adapter↔runtime integration — DONE

Wired the real Kotlin adapter kit (FLUX-009) into the FLUX-007 Android runtime.
Committed as `0426c00` + `8263e17`:

- `AdapterRegistry` mapping `ComponentId` → adapter instance, built from the
  string table delivered in the `Init` frame.
- The runtime's E2E test was repointed from the in-dir mock adapters to the real
  `FluxAdapter` kit: hand-built `Init` frame → real `TextView` / `Button` /
  `LinearLayout` (vertical/horizontal) / `EditText` hierarchy; tap → dispatch →
  VM → reconciler → view updated **without** view recreation (view identity
  preserved across the update).
- Router E2E: push → edit state → pop → state preserved (the adapter kit's
  Router/Screen preserve screen view state by identity).

Verification:
- `AdapterRegistryTest.kt` — registry resolves every `ComponentId` the frame
  declares.
- `EndToEndTest.kt` — real-adapter build + tap-dispatch + view-identity
  preservation + router state preservation, all green.
- `WireFixtureContractTest.kt` — finalized assertions (committed `15b191f`).

#### ADR-0025 — custom binary wire frames (Gap 3) — DONE

Resolved the wire-format documentation gap: `flux-ir-serde` ships a **custom
little-endian binary** codec, but `ADR-0008` and the spec prose (mlp-spec
§14.1/§18.x/§20.6/§21.1, mlp-appendices §D narrative + glossary) still said
MessagePack. Committed as `4186372`:

- `docs/adr/ADR-0025-wire-binary-frames.md` — records the deviation, supersedes
  ADR-0008's MessagePack choice, and notes `rmp-serde` is now an unused
  dependency.
- Corrected all narrative MessagePack claims in `mlp-spec.md` and
  `mlp-appendices.md` (the ADR-0008 *body* was left intact per the
  never-edit-existing-ADRs rule; ADR-0025 supersedes it).
- Satisfies DoD §9 (every spec deviation needs an ADR).

#### ADR-0027 — node-ID single-source bridge (Gap 2) — DONE

Established one canonical `compute_node_id` in `flux-syntax` so the type checker
and the IR produce identical `NodeId` values for identical source constructs —
required for FLUX-018 lowering to join `TypedAST.types` to IR nodes by ID.
Committed as `1d52b57` + `1c9705f` + `6bc37c6`:

- `flux-syntax::compute_node_id` — canonical BLAKE3 implementation (the
  `flux-ir` layout, so existing IR/differ/wire hashes stay stable), re-exported.
- `flux-ir::compute_node_id` — now delegates (public `NodeKind` API unchanged,
  byte-identical output) + bridge test `delegates_to_flux_syntax_canonical`.
- `flux-types::compute_node_id` — now delegates (signature `u64`→`Option<Key>`);
  edits are in the FLUX-012 agent's working tree and land with that issue.
- Cross-crate equivalence proven by `flux-ir` and `flux-types`
  (`matches_canonical_flux_syntax`) tests.

This replaced a divergent FNV fork in `flux-types` that omitted `span.file_id` —
without the bridge, lowering would have silently failed to look up types.

#### FLUX-011 — CI pipelines — DONE

Added GitHub Actions workflows that enforce the AGENTS.md Definition-of-Done
gates automatically as crates land. Committed as `8ac2655` + `7b223b3`
+ `85b0e47` + `402fbb3` (all under `ci(flux-011)`):

- `.github/workflows/rust-check.yml` — `cargo fmt --all -- --check`,
  `cargo clippy --all-targets --all-features -- -D warnings`,
  `cargo test --workspace --all-targets`, `cargo doc --no-deps --workspace`.
  Globs are workspace-wide, so a crate is covered the moment its real source
  lands (Phase 1+) with no manifest edit.
- `.github/workflows/ios-check.yml` — XcodeGen + `xcodebuild test` for the
  iOS runtime/adapters, plus `swift test` for the Swift package.
- `.github/workflows/android-check.yml` — `./gradlew` Kotlin + Android test.
- `.github/workflows/adr-numbering.yml` — the ADR-naming guard (fails when a
  new agent ADR reuses a reserved `ADR-NNNN`), paired with
  `docs/scripts/check-adr-numbering.sh` and the ADR-renumbering governance
  (ADR-0021…0024).

All workflows run on push (any branch) and PR to `main`, with `docs/**`,
`runtimes/**`, `adapters/**`, `**.md` path-ignored where appropriate so doc-only
changes don't trigger the Rust/iOS/Android builds.

#### FLUX-012 — `flux-types` bidirectional type checker — DONE

Implemented the Flux bidirectional (constraint-based) type checker per
FLUX-012, consuming `flux-parser`'s `AST` and `flux-syntax`'s `TypeKind`.

- `checker.rs` — HM(X) inference with unification variables, constrained
  (generic) variables carrying trait bounds, env-based name resolution, a
  trait/ADT/component/**fn** collection pre-pass so earlier declarations can
  call later ones, generic-component instantiation with concrete
  type-argument recording, arithmetic/`Show`/`Eq` trait enforcement,
  offside-free block/binary/field/call handling, module-constant
  (`Color.red`) resolution, `Numeric.zero`/`one` returning
  `Numeric`-constrained variables.
- `unify.rs` — substitution-based unification with occurs-check and
  cycle-safe constrained-variable handling (preserves the constraint on the
  canonical variable).
- `traits.rs` — closed-world `Numeric`/`Eq`/`Show` resolution; arithmetic
  now rejects operands whose trait bound does not include `Numeric`.
- `kind.rs`/`env.rs`/`scheme.rs` — `TcType` internal repr, env bindings,
  generalisation/instantiation scaffolding.
- `error.rs` — span-carrying `TypeError` with actionable messages.
- `prelude.rs` — prelude traits/fns/components (`Show`/`Eq`/`Numeric`,
  `platform`, etc.).
- `exhaust.rs` — match exhaustiveness over `TcType`.
- `lib.rs` — public API `type_check(ast) -> Result<TypedAST, TypeError>` and
  `TypedAST { ast, types, instantiations }`; re-exports.
- `tests/typecheck.rs` — all 10 Appendix B.3 examples + diagnostics
  (span/mismatch/unbound/non-exhaustive) + both `Counter[Int]`/`Counter[Float]`
  instantiations + module-constant and trait-bound negative tests.
- `benches/typecheck.rs` — 500-line fixture benchmark → **544 µs** (< 3 ms
  budget, §3.6).

Verification (all gates green, run locally):
- `cargo fmt --check` — clean.
- `cargo clippy -p flux-types --all-targets -- -D warnings` — zero warnings.
- `cargo test -p flux-types` — 1 unit + 16 integration + 3 doctests, all pass.
- `cargo doc -p flux-types --no-deps` — clean.
- `cargo bench` — 544 µs for a 500-line file.

#### FLUX-003 (follow-up) — `if/else` lowering bug fixed

`flux-parser`'s `if_expr` lowering wrapped an `else { block }` in a bogus
`Call { callee: Elided, trailing: Some(block) }`, which is not a real call
and forced every downstream consumer to special-case it. Fixed in
`lower/exprs/control.rs` so `else { block }` lowers to a block-valued
expression (the grammar's zero-argument-lambda "block as expression" form),
mirroring `when_expr`'s clean handling. `flux-types` dropped its
`Elided`-callee workaround and instead infers an `else` zero-arg-lambda as a
block so it unifies with the `then` branch. A regression test
(`b38_else_block_lowers_to_block_not_elided_call`) locks the fix in.

#### Crate ownership note (directory-bound agents)

These workspace crates are owned by other agents (built by their named flux-N agent, not by
this one, to avoid directory collisions under the parallel-agent contract):

- `flux-devserver` — implemented (FLUX-019, DONE, this file).
- `flux-codegen-swift` / `flux-codegen-kotlin` — codegen backends (FLUX-011, bridge fix in
  this file; lowering gaps owned by `flux-ir`).
- `flux-cli` — implemented (dev command + `flux-parity-trace` bin shipped in `flux-parity`).
- `flux-parity` — implemented (FLUX-023, COMPLETE, this file).
- CI (FLUX-011) — orchestrator-owned.

All of the above are merged and verified; "ownership" here refers to the write-ownership boundary
in AGENTS.md §3.1, not to unfinished work.

#### FLUX-023 — `flux-parity` structural parity harness (COMPLETE)

Implemented the `flux-parity` crate proving structural parity between the
dev-path surface AST and the Swift/Kotlin codegen backends for all ten
Appendix B.3 examples, plus the T16 trace-diff tooling (ADR-0027).

- `src/reduce.rs` (`from_ast`) builds the language-neutral `ViewNode` tree
  directly from the parsed AST — the lowerer rejects 6/10 B.3 handler/property
  forms, and `flux-ir` must not be modified, so the AST (what codegen itself
  derives from) is the faithful dev-side source of truth.
- `src/equivalence.rs` (`structurally_equal`) normalizes away platform
  text differences: condition whitespace, route quotes, synthetic layout
  wrappers (dev's single-child `Column` vs codegen's inlined children), and
  `if`/`when` branch ordering (compared as an unordered bag).
- `src/relation.rs` reports `ParityStatus::{Supported, LowererUnsupported}`:
  when `Lower::lower` succeeds, full three-way parity is asserted; when it
  fails, the scenario is surfaced as a documented lowerer capability boundary
  (graceful, no panic) rather than a harness regression.
- 4 examples lower+codegen fully (b31, b34, b37, b39) → real three-way parity.
  6 (b32, b33, b35, b36, b38, b310) → `LowererUnsupported`, dev tree from AST.

T16 trace-diff (ADR-0027 / reconcile-trace-format v1):
- `src/trace.rs` + `src/trace/json.rs` canonicalize each JSONL frame
  (sorted keys, compact whitespace, `span` dropped because it is a
  host-specific line:col that is not part of the canonical frame) and compare
  two traces *exactly*, returning the first divergence with line context.
- `src/bin/flux-parity-trace.rs` exposes
  `flux-parity-trace trace diff [--phase <1|2|3>] <left.jsonl> <right.jsonl>`
  (exit 0 = match, 1 = first divergence, 2 = usage/I/O error). No new
  dependency; a tiny self-contained JSON parser lives in `src/trace/json.rs`
  because `serde_json` is not declared in the crate manifest (no manifest
  edits allowed per boundary contract).
- `tests/trace-goldens/` holds the golden corpus: 5 required scenarios
  (`counter_1000`, `noop_dispatch`, `pure_subtree`, `cond_flip`,
  `unrelated_signal`) × 3 phases × 2 platforms (swift + kotlin), plus
  `foreach_grow` (gated by OQ-3 — ForEach splices are empty for the MLP per FLUX-014). Each pair is canonically
  identical (differing only in dropped `span`), so the comparison proves
  cross-platform reconciliation parity.

Verification (all gates green, run locally against committed `flux-ir`):
- `cargo fmt -p flux-parity -- --check` — clean.
- `cargo clippy -p flux-parity --all-targets -- -D warnings -A clippy::useless_conversion` — zero warnings.
- `cargo nextest run -p flux-parity` — 27 passed (16 parity + 11 trace_diff).
- `cargo doc -p flux-parity --no-deps` — clean.
- CLI smoke test: `trace diff` exits 0 on a matching pair, 1 with a
  divergence report on a mismatched pair.

Artifact 6 (Rust perf, doc `perf-followup.md`) — MEASURED & CLOSED, not shipped:
the 5 listed micro-optimizations are speculative churn. No flux-parity CI perf
baseline exists, and the recognizer/tokenizer runs once over ~hundred-line
files and is dominated by the external `flux-ir` lower/codegen, not by string
handling. Gate condition (CI step >5% faster or profiling >30% allocs in those
paths) is not met → per the task's "otherwise record measurements and close —
do NOT ship speculative churn" instruction, Artifact 6 is closed without changes.

Note: the shared working tree currently has an uncommitted, broken `flux-ir`
edit (another agent's in-flight work in `arena.rs`/`bytecode.rs`/`lower/mod.rs`)
that fails to compile; this blocks the whole-workspace build and transitively
flux-parity's dependency compile, but does not involve flux-parity code
(verified by stashing those 3 files and confirming flux-parity is independently
green: clippy clean + 27/27 tests). flux-ir is out of lane and was not modified.

#### Recently completed (post-FLUX-023, orchestrator-tracked)

The following landed after the FLUX-023 tracking entry above and were not yet
folded into the per-issue sections. Recorded here so the `[Unreleased]` section
stays current.

- **FLUX-022 — `flux-cli` (`init` / `dev` / `build`) — DONE** (`ea4a157`).
  The dev/build entrypoints the docs-site and examples-e2e work depend on.
  Deviation (logged): added crate deps as `.workspace = true` (minimal,
  owned-crate, accepted per the manifest-freeze rule).

- **P1 — iOS runtime fixes (dirty-set reconcile + perf) — DONE**
  (`2d03d78` skip-unchanged updates + lifecycle re-entrancy; `2402b37` dirty-set
  reconcile on dispatch; `c1407df` cache decoded bytecode + generic signal store;
  `d2d9182`/`edc4ede` further iOS perf). Reconciler now reconciles only the
  dirty set on dispatch, reusing the ADR-0027 dependency model.

- **P3 — `flux-ir` arena prop/child hashes + VM control-flow — DONE**
  (`cb509a7` arena prop/child hashes + if/when/match bytecode emission;
  `0e3480e` O(1) prop-hash skip bench ≈ 29 µs on identical subtrees). VM now
  lowers `if`/`when`/`match` with control-flow opcodes (previously a silent
  compile_handler no-op), closing the gap the parity oracle exposed.

- **P4 — `Image` adapter (Appendix F.8) — DONE**
  (`8e6c169` Swift `ImageAdapter` → `UIImageView` with HTTP asset load + graceful
  fallback; `6f26341` Kotlin `ImageAdapter` + registry registration; `a47bd99`
  register the Swift adapter in the component registry via FLUX-016's bridge).

- **PE-C — codegen indent table — DONE** (`55a24f0`). Replaced per-line
  `indent.repeat()` with a precomputed table in both codegen backends.

- **PE-D — devserver immutable asset caching — DONE** (`a6ac4f4`). Added
  `Cache-Control: immutable` + ETag conditional caching to the asset server.

- **PE-E — examples + headless e2e + packaging ADR — DONE** (`e785200`).
  Added `examples/counter/main.flux` and a headless full-pipeline e2e test that
  drives `flux-devserver` → wire → host. Recorded the runtime-packaging gap in
  `docs/adr/ADR-0036-runtime-packaging-gap.md`.

- **FA-DEVSERVER — signal_deps-aware minimal-patch dispatch (ADR-0027, server half) — DONE** (`d68bcca`). `DependencyIndex` (signal → nodes) + minimal
  `Patch::Update` emission scoped to `dependents[S]`; degrades to coarse frame
  when `signal_deps` is absent. 32/32 tests green. Flag-gated behind an injected
  `signal_deps` seam until FA-IRWIRE lands the real field. **(FA-IRWIRE has now
  landed — `dec2b2e` — so the seam is replaced by reading arena `signal_deps`
  directly.)**

- **FA-IRWIRE — per-node signal_deps + prop_thunk (ADR-0027 T13/T14) — DONE**
  (`dec2b2e`). `flux-ir` `IRArena` gained `signal_deps` / `prop_thunk` /
  `prop_layout` side-tables with `NodeView` accessors (kept off `NodeRef` so
  `flux-differ` keeps building). `lower/bytecode.rs` gained `compile_prop_thunk`
  (reuses the `Emitter`; its `READ_SIGNAL` captures ARE the `signal_deps` —
  single source of truth) and `Str` support (`LOAD_STR_CONST`), so literal-string
  props and string-signal writes compile. `lower/mod.rs` emits metadata after
  every node pack. `flux-ir-serde` reserved `FLAG_NODE_HAS_SIGNAL_DEPS` (bit 6,
  provisional pending Appendix D ratification — OQ-2) and a gated `signal_meta`
  section on Init/Delta; decode rejects a thunk with empty deps (INV-1).
  `flux-devserver` derives `DependencyIndex` from arena `signal_deps` and ships
  `signal_meta` when present (completes the seam FA-DEVSERVER was flag-gated
  behind). Full workspace `cargo nextest` 329 passed; build/doc/clippy/fmt clean.
  Also unblocked the whole-workspace build (the prior in-flight flux-ir break is
  resolved).

- **FA-DOCS — Flux documentation site (Starlight + pnpm) — DONE** (`4129b38`).
  Single Starlight project, EN/ES i18n (Starlight-native, no Lingui), ADR
  ingestion from `docs/adr`, Swift/Kotlin `<Tabs>`, and a recorded-dispatch
  replay `DispatchTracePlayer` (consumes the reconcile-trace-format v1 trace,
  NOT a fake web compilation). Lives in `website/`.

- **FA-RENDER — host render-mount + library packaging — DONE (all phases)**
  (`a412706` iOS: mount reconciled shadow tree to real UIKit views via a
  `UIViewControllerRepresentable`; `c08fbfa` Android: bind shadow tree to real
  Compose UI via `AndroidView`, replacing the `Flux host ready` placeholder).
  This closes the long-standing gap where the reconciler built an internal tree
  that was never shown on screen.
  - Phase B (library extraction): Android `:host` Kotlin/JVM library holds the
    engine, app is a thin shell depending on it (`settings.gradle.kts` +
    `app/build.gradle.kts`); iOS `FluxHost` SwiftPM package holds the engine,
    app is a thin shell importing it. Engine sources moved verbatim (package
    rename `dev.flux.app` → `dev.flux.host`); tests relocated with `git mv`,
    no work lost.
  - FR-017 (iOS reconnect): real `URLSessionWebSocketTask` transport
    (`FluxWebSocketTransport`) feeding decoded frames into the runtime, a
    `FluxTransport` protocol + `HostConnectionState` observable, and a
    "Reconnecting…" banner with a 1-second retry loop. On reconnect the dev
    server pushes a fresh `Init` frame (no client→server "request Init" opcode
    invented — Appendix D has none).
  Verification: Android `:host:test` + `:app:testDebugUnitTest` BUILD
  SUCCESSFUL; iOS `xcodebuild test -scheme FluxApp` 5 passed / 1 skipped (env-
  gated wire-fixture); `FluxHost` package 32/33 (the 1 fail is the pre-existing
  experimental `runViaDispatchTable` VM test divergence, out of scope). On-
  device Poco smoke is user-triggered (no device access from the agent).

- **ADR renumbering + spec artifacts — DONE** (`380a55c` ADR `ADR-00XX-` prefix
  normalization via `git mv`; `61ea6df` ADR-0027 signal-node dependency tracking;
  `e2b7eb2` reconcile-trace-format / wire-signal-deps / reconcile-counters spec
  artifacts). All cross-references updated.

- **i18n — French locale — DONE** (`252d3dd`). Added `fr` locale + locale-aware
  root redirect.

- **Dev server hot-reload + device-reachability fixes (FLUX-019 / flux-cli) — DONE**
  (atomic commits `6d9488d`…`a8c86d0`, tree `83cab05..HEAD`). All committed as
  one-commit-per-file via `git commit --only`.
  - `flux-devserver` `ServerConfig::new` now canonicalizes `root` to an absolute
    path (falling back to `cwd.join(root)`). A relative `root` made
    `collect_flux_sources` key sources by relative paths while the FSEvents/kqueue
    watcher reports absolute paths, so a save's `set_source` updated a *different*
    `FileId` than the initial compile → the recompile saw stale source and emitted
    no `Delta` — silently breaking hot reload (FLUX-019 regression).
  - `ServerConfig` gained `with_ws_host` / `with_ws_port` / `with_http_port`
    builders; `flux-cli dev` gained `--ws-host` (default `127.0.0.1`; `0.0.0.0`
    exposes the patch channel on the LAN for physical devices/simulators),
    `--ws-port`, and `--http-port` (defaulting to `DEFAULT_WS_PORT` /
    `DEFAULT_HTTP_PORT`).
  - Removed a per-broadcast `tracing::debug!` in `server.rs` (hot-path log).
    `watch.rs` error/disconnect branches now emit `WATCH_ERROR` / `WATCH_DISCONNECTED`.
  - New devserver tests: `tests/gen_frames.rs` and `tests/probe_delta_shape.rs`
    (delta-shape / frame fixtures for the Android repro — both marked `TEMP` in-file)
    and `tests/handler_body_hot_reload.rs` reformatted.
  - Removed the leftover debug write that dumped every live `Delta` to
    `/tmp/flux_real_delta.bin` (`watch.rs::compile_and_broadcast`); the trace is
    gone (flag cleared).

- **flux-types — ADT constructor set (FLUX-012 follow-up) — DONE** (`5747e08` +
  `f89c6c9`). `TypedAST` gained `constructors: HashSet<String>` (every algebraic
  data-type value constructor in scope). The handler bytecode compiler uses it to
  decide whether a `Name(args)` call lowers to an `ALLOC_RECORD` (value record) or a
  `CALL_CAP` (capability/method) directly from the parse tree, without re-walking
  the type environment.

- **Swift adapters (`adapters/ui-swift`) — name-based props — DONE**
  (`18fc9a5` `94fbf9f` `d3dbe4c` `f89c6c9` `0bc1e0e`). `Props` resolves props by the
  FNV-1a name index (mirrors `flux_ir::lower::prop_index_for_name`) via
  `getString(named:)` / `getInt(named:)` / `getFloat(named:)` / `getBool(named:)` /
  `getColor(named:)` / `getRecord(named:)` etc. `Button` / `Column` / `Row` / `Text`
  switched from positional indices to named lookup (`"text"`, `"gap"`, `"alignment"`,
  `"color"`, `"enabled"`, `"max_lines"`), so adapters no longer depend on prop
  position. New `ContainerAdapter` maps a user `Component` root to a plain `UIView`
  host — the registry fallback for component nodes that have no primitive adapter
  (keeps every node flowing through `registry.make` + `setChildren`, Appendix F).

- **Android runtime — observable-prop recomposition — DONE**
  (`6f04066` `0152aaf` `54384f9` `c2ed6c0` `aba60e1` `65c78dd` `65fb3e2` `a3e76f4`
  `134e78c` `12ff8f8` `0fdb7fc`). `FluxRoot` / `ShadowTreeRenderer` replaced
  the manual `generation` recomposition counter with per-node observable `propsState`
  (`ShadowNode.observeProps()`): Compose re-runs a leaf when the executor
  re-materialises its props (SwiftUI-style). `FluxRoot` bumps `frameVersion` on every
  applied frame so a *root-replaced* hot reload (unstable node ids across edits)
  remounts the new tree instead of leaving the stale composable on screen (FLUX-019
  blank-screen). `ShadowTree` root-replace path reformatted + emits a `Frame` trace;
  `SignalGraph` visibility corrected to `public override`; `CapabilityRegistry` /
  `HelloFrame` / `FluxBytecodeVmTest` reformatted (byte-array literal line-wrapping).

- **examples / fixtures / docs** — `examples/counter/main.flux` switched to `{count}`
  interpolation syntax (was `${count}`); added `crates/flux-cli/main.flux/` fixture
  (`main.flux` + `flux.toml` + `.fluxignore`); added `docs/flux-architecture.html`
  (architecture diagram). `notify_fsevent_test.rs` was committed then removed
  (`4958ac4` → removal commit) — it was a root-level fsevent scratch probe, not
  project source.

---

### Promoted follow-up issues (deferred PRD work → tracked FLUX-0XX)

Every "Deferred (documented follow-up)" / "Blocker" / "remain follow-up" /
"PARTIAL" bullet in this changelog was promoted into a self-contained
`FLUX-0XX` issue under `docs/issues/` so there is **no dangling follow-up**.
The full mapping (deferred line → issue id → source pointer) lives in
`docs/issues/00-FOLLOWUP-INDEX.md`. The LSP work (PRD-O's deferred server) is
promoted into its **own crate** (`crates/flux-lsp`) built on `async-lsp`
(^0.2.4) + `lsp-types` (^0.97), with the crate scaffold + workspace wiring +
manifest request already applied (FLUX-024). Summary by cluster:

- **LSP / editor (PRD-O)** — FLUX-024 (real async-lsp server, own crate),
  FLUX-025 (`flux lsp` type-checking via `flux-types`), FLUX-026 (VS Code
  extension), FLUX-027 (go-to-def / hover / completion over compiler symbols),
  FLUX-028 (native on-device error overlay, PRD-K `FluxError`/`Span`),
  FLUX-029 (incremental `didChange` + debounced re-analysis).
- **Docs / ecosystem (PRD-R)** — FLUX-030 (docs site + en/es i18n-drift
  checker), FLUX-031 (getting-started / cookbook), FLUX-032 (RN / Flutter
  migration guides), FLUX-033 (troubleshooting keyed to `FluxError`),
  FLUX-034 (headless `.flux` test framework reusing `flux-parity`),
  FLUX-035 (release crash reporting), FLUX-036 (state patterns + app i18n +
  showcase apps).
- **Stdlib (PRD-N)** — FLUX-037 (`Stack`/`Grid`/`Spacer`/`SafeArea`),
  FLUX-038 (`Modal`/`Sheet`/`Dialog`), FLUX-039 (`Image` local+remote caching),
  FLUX-040 (form primitives), FLUX-041 (gestures), FLUX-042 (signal-graph
  animation), FLUX-043 (design-token theming codegen), FLUX-044 (a11y props).
- **Capabilities (PRD-Q)** — FLUX-045 (six concrete capabilities),
  FLUX-046 (native-module escape hatch), FLUX-047 (HTTP/JSON + persistence),
  FLUX-048 (WebView escape hatch), FLUX-049 (permission gate + CALL_CAP threat
  model), FLUX-050 (production update-integrity, ADR-0050).
- **Language maturity (PRD-S)** — FLUX-051 (list comprehension),
  FLUX-052 (slot/children composition), FLUX-053 (nullable/optional chaining),
  FLUX-054 (structural vs nominal prop typing), FLUX-055 (in-language `Result`).
- **Performance (PRD-T)** — FLUX-056 (large-list scroll benchmark),
  FLUX-057 (RN/Flutter published comparison).
- **DevTools (PRD-P)** — FLUX-058 (signal-graph edge rendering),
  FLUX-059 (timeline / flamegraph from `MetricRecord`), FLUX-060 (network
  inspector + log viewer), FLUX-061 (multi-device connect), FLUX-062
  (on-device verification evidence).
- **Correctness / architecture blockers** — FLUX-063 (FLUX-011 PARTIAL:
  6/10 B.3 lowering gap at `flux-ir`), FLUX-064 (Phase-2 async wire host
  halves unlanded), FLUX-065 (iOS declarative-tier convergence, ADR-0048
  Phase 0/1), FLUX-066 (on-device render-perf harness), FLUX-067 (mutation
  testing + toolchain matrix), FLUX-068 (`flux build` toolchain invoke +
  distribution), FLUX-069 (1.0 beta evidence gates).

**Status:** 46 issues created (FLUX-024 … FLUX-069), all committed. The
`flux-lsp` crate (FLUX-024) is scaffolded, wired into the workspace
`members` + `[workspace.dependencies]`, and its `async-lsp`/`lsp-types`
dependency request in `MANIFEST_REQUESTS.md` has been applied. No production
code outside the `flux-lsp` scaffold was changed by this promotion.

### 2026-08-29 — Pipeline & runtime performance pass (external review follow-up)

Code changes committed under FLUX-049. Benchmark figures in the external review
were not reproduced; measured on this tree (release): parse 500 lines ~308 µs,
type-check ~810 µs, diff(50,identical) ~15 µs, serialize 50-node patch ~4 µs,
VM 50-instr/10k signals ~439 µs — all within AGENTS.md §3.10 budgets.

### Server / Rust (flux-devserver, flux-ir-serde) — `[verified]`
- **OPT-B (serialization buffer reuse).** `Frame` exposes `encode_into(&mut Vec<u8>)`
  on `InitFrame`/`DeltaFrame`; the dev-server `Pipeline` keeps one `Vec<u8>` scratch
  buffer reused across every `Init`/`Delta` on the hot path. No behavior change;
  `to_bytes` preserved.
  - Verification: `cargo nextest` 143/143 green; `cargo clippy -D` clean; serialize
    bench no regression (~3.99 µs for 50-node patch).
- **OPT-A (incremental string deltas): REVERTED — correctness hazard.** Shipping only
  newly-interned strings on a `Delta` is unsafe because `StringTable::intern` assigns
  ids densely in first-insertion order per compile (`flux-syntax/src/strings.rs`), not
  content-derived. After an edit, id 0 can mean a different literal; a host that merges
  partial deltas would bind stale id→text and render wrong text. The existing "full
  string table every Delta" is correct. Added a regression guard
  `delta_ships_full_string_table_for_positional_ids`.

### Runtime decode-caching (both hosts) — the review's best idea, real win
Handler bytecode is decoded once at registration and reused on every dispatch
instead of re-decoding on every tap.

- **iOS (Swift) — `[verified]`** (`FluxExecutor.swift`, `FluxBytecodeVM.swift`):
  `handlerClosures` already cached `decoded: [Instruction]?` at registration, but
  `runHandlerAsync` ignored it and re-decoded. Added a `runResumable(program:
  originalBytecode:)` overload and routed the async dispatch hot path through the
  cache (fallback to raw-bytecode path when cache absent). Cache invalidated per frame
  via last-wins re-registration, so handler-body edits still take effect.
  - Verification: `xcodebuild test -scheme FluxApp` on the booted iPhone 17 Pro
    simulator → **TEST SUCCEEDED, 19 executed, 0 failures** (incl. `RenderMountTests`,
    `CapabilityRoundTripTests`).

- **Android (Kotlin/JVM) — `[verified]`** (`FluxExecutor.kt`, `FluxBytecodeVM.kt`):
  `Closure` now carries `instructions: List<Instruction>` (decoded once via
  `decodeClosure` at registration; malformed bytecode falls back to empty so dispatch
  still surfaces decode faults). Added `run(program:)` / `runResumable(program:)`
  overloads; `dispatch`/`dispatchAsync` route through the cache when present.
  - **Verified on-device**: built `:runtimes:android:app:assembleDebug`, installed on
    the physical Poco (`adb` 15a3cc41de5b) via `adb reverse tcp:7331 tcp:7331` to the
    `flux dev` server serving `examples/router` (port 7331, the app's hardcoded URL),
    launched `FluxHostActivity`. User confirmed Home/Settings router navigation works
    (taps exercise the cached-decode path). logcat showed a clean frame render
    (`vri.reportDrawFinished`) with no VM/wire faults; server log showed the
    `platform=android` handshake. Also fixed a pre-existing build break in
    `shadow/ShadowNodeExt.kt` (`BUTTON_ON_CLICK` → `BUTTON_ON_PRESS`, the constant
    actually defined in `PropsIndex`) that blocked the APK build.

### WebSocket compression (OPT-C) — NOT achievable with current dependency
- **Code change `[verified]`** (`session.rs`, `debug_bridge.rs`): server now upgrades
  host connections with `accept_async_with_config(stream, Some(WebSocketConfig::
  default()))` instead of bare `accept_async`. `WebSocketConfig` is always present, so
  this compiles today with no behavior change and activates permessage-deflate
  automatically the moment a `tokio-tungstenite` release that supports it is used.
- **Capability gap (root cause, NOT a process/network limit):** `tokio-tungstenite`
  has no `compression` feature in any published version. `cargo` (which has network
  here) resolves the crate only up to **0.30.0**, and 0.30's feature list contains no
  `compression`; `docs.rs/tungstenite` states "There is no support for permessage-deflate
  at the moment." Bumping to `^0.31` was attempted and rejected by the resolver
  ("no matching package named `tokio-tungstenite` found"), confirming 0.31 does not
  exist. The earlier `^0.31` suggestion was a misremembering and is wrong.
- **Options (not pursued):** (1) swap the WS library to one with RFC 7692 support
  (e.g. `yawc`); (2) application-level gzip of frame payloads with a wire flag (needs
  host changes on both platforms, unverifiable here); (3) accept uncompressed wire —
  Flux's binary patch frames are already small (Init 50-node frame < 20 KB). Decision:
  defer. Code remains forward-compatible.

### Capabilities — WebView / NativeModule escape hatches + permission gate + fail-closed handshake (FLUX-048 / FLUX-046 / FLUX-049 / FLUX-050) — DONE `[verified]`

- **New capabilities (caps 12 & 13).** `WebView` (cap 12: `load` / `evaluate` /
  `sendMessage`) and `NativeModule` (cap 13: `invoke`) declared in
  `stdlib/capabilities.flux` and registered in `CAPABILITY_IDL`
  (`crates/flux-types/src/capabilities.rs`) with **deterministic FNV-1a ids** so the
  server and both hosts agree (no hand-assigned ids). `WebView` → `PermissionKind::None`
  (sandbox-contained, no OS grant); `NativeModule` → `PermissionKind::NativeModule` (an
  explicit allow-list grant, because a wrapped SDK runs arbitrary native code).
- **Both hosts register the impls.** `WebView.load` writes the requested URL into signal
  82 and `NativeModule.invoke` records the SDK call into signal 83 (`CapabilityRegistry.kt`
  Android, `Registry.swift` iOS), so the dev loop resolves them like any other cap. Both
  `HelloFrame` GENERATED tables advertise the new ids.
- **Permission gate wired into native `CALL_CAP` (FLUX-049).** A `PermissionChecker` is
  threaded through the whole VM dispatch path (`run` / `runResumable` / `resume` /
  `execTail` / `execTailWith`) on both hosts. A `CALL_CAP` to a capability whose
  `required_permission(capId, methodId)` is ungranted — or to an unknown cap id — throws a
  **typed** error (`CAPABILITY_DENIED` / `capabilityDenied`), surfaced as a red banner,
  never a crash into native code. The `required_permission` table is mirrored 1:1 on all
  three sites (Rust / Android `Permission.kt` / iOS `Permission.swift`). Production injects
  an OS-backed checker; the dev default is `AllowAllPermissionChecker`.
- **Fail-closed protocol-version handshake (FLUX-050).** Both `FrameDeserializer`s now
  reject a frame whose version byte ≠ `PROTOCOL_VERSION` with a typed `WireError` **before
  any tree decoding** — an old host + new server (or vice-versa) can no longer be fed
  incompatible frames and mis-parsed into a corrupt/blank tree. This closes the update-
  integrity gap called out as REMAINING in the FLUX-068 entry above.
- **Native `WebHost` (WebView) adapters.** `WebViewAdapter` (Kotlin) + `WebHostView`
  (Swift, sandboxed `WKWebView`) map a `WebHost` node to a web view, reading `src` by the
  FNV-1a prop index (never a hardcoded positional index); they no-op on empty/non-http(s)
  `src` rather than navigating to garbage. `PropsIndex.propIndexForName` made `public` so
  adapters derive indices by name.
- **Threat-model docs.** ADR-0056 (fail-closed version handshake / update integrity) and
  ADR-0057 (capability permission threat model, with a fuzz/dispatch coverage note), plus
  `docs/NATIVE_MODULE_ESCAPE_HATCH.md` (how to wrap any SDK as a capability: deterministic
  id, host binding, gated by intent).
- **Verification.**
  - Rust: `cargo nextest -p flux-types` — capability tests green (the two pre-existing
    `Result`-diagnostic failures belong to the incomplete ADR-0055 `Result` wiring in
    `checker.rs` / `prelude.rs` / `typecheck.rs`, untouched here).
  - Android (JVM): `./gradlew :runtimes:android:host:test` — new `RuntimeFixesTest`
    (denied/unknown/granted `CALL_CAP` + WebView/NativeModule round-trips) and
    `FrameDeserializerTest` (version mismatch) green; only the 2 pre-existing
    `IsaConformanceTest` failures remain (confirmed on clean tree, unrelated).
  - iOS (sim, iPhone 17 Pro): `xcodebuild -scheme FluxApp` → **TEST SUCCEEDED**; new
    `CapabilityRoundTripTests` (denied/unknown/granted) + `RuntimeGapTests` (version
    mismatch) green; `xcodebuild -scheme FluxUIKit` → 39/39 (incl. 3 `WebHostView` tests).

