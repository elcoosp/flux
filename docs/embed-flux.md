# Embedding Flux in an existing app

*FLUX-068 deliverable. Covers the consumption path for the distribution
artifacts the `artifact-publish` workflow produces (ADR-0036 packaging gap →
host engine extraction), and the wire version contract both hosts enforce
(ADR-0056). Every command, path, and API signature below is verified against
this tree; the pinning tests are listed in §7.*

## 1. What you can embed today

| Artifact | Produced by | Contents |
|---|---|---|
| `FluxHost.xcframework` | `artifact-publish.yml` job `ios-xcframework` (macOS runner, `xcodegen` + `xcodebuild`, device + simulator slices) | `FluxHost.framework` — the `FluxHost` engine module (executor, VM, wire deserializer, shadow-tree reconciler, adapter registry, error overlay) plus the `FluxUIKit` adapter module |
| `flux-host-app-apk` | `artifact-publish.yml` job `android-aar` (linux runner, `./gradlew :runtimes:android:app:assembleDebug`) | the runnable `:app` demo APK |
| `:runtimes:android:host` | Gradle **source** dependency (no Maven publication yet — see §6) | pure JVM engine module: wire decoder, VM, signal graph, shadow tree, OkHttp transport, executor |

Both workflow jobs upload to the run's Actions artifact panel. The xcframework
job additionally smoke-checks the artifact by compiling and linking a one-line
`import FluxHost` consumer with `swiftc` against the simulator slice before
uploading, so a broken bundle never ships.

> **Android AAR note.** The FLUX-068 row originally specified a
> `:runtimes:android:host` **AAR**. That target cannot exist as specified:
> `:host` is a `kotlin-jvm` module (`runtimes/android/host/build.gradle.kts`,
> plugin `kotlin-jvm`, no Android/Compose dependency — its unit tests run on
> the plain JVM without an emulator). An AAR requires the Android library
> plugin, which would drag the Android SDK into the engine and break the
> headless test property. The workflow documents this pivot and publishes the
> `:app` debug APK as the consumable Android artifact instead; §5 shows the
> source-dependency embed path.

## 2. Prerequisites: the dev loop and the release gate

The host renders what the Rust pipeline sends over WebSocket. Two CLI verbs
matter (`crates/flux-cli/src/lib.rs`):

```sh
cargo install --git https://github.com/elcoosp/flux flux-cli   # or build from a checkout

flux dev --root examples/counter --ws-host 0.0.0.0   # WebSocket :7331, assets :7332
flux build --platform ios   --root examples/counter  # or --platform android
```

- `flux dev` serves the hot-reload wire channel (default `ws://127.0.0.1:7331`)
  and the asset HTTP server (`:7332`). With `--ws-host 0.0.0.0` a physical
  device reaches the machine's LAN IP; pair it with `--token <tok>` so only
  hosts presenting the same `Hello` pairing token can push bytecode
  (Appendix D §D.12.1; the host reads it from `FLUX_DEV_TOKEN` or `[dev] token`
  in `flux.toml`).
- `flux build --platform ios|android` writes the generated sources under
  `platforms/<platform>/Generated/` **first**, then invokes the native
  toolchain as a release gate: a present `xcodebuild`/`./gradlew` is spawned
  for real and a non-zero exit fails `flux build` with the toolchain's exit
  code (`crates/flux-cli/src/build/toolchain.rs`). When the toolchain is
  absent, the emitted sources are kept and the exact manual command is logged
  as a warning — CI without Xcode/Gradle still produces sources.
  `failing_toolchain_makes_build_fail`, `absent_toolchain_emits_and_returns_ok`,
  and `passing_toolchain_returns_ok` in `crates/flux-cli/src/build/tests.rs`
  pin all three behaviors with stubbed resolvers.

## 3. The version contract (read this before embedding)

Every wire frame starts `magic(u32 LE = 0x465C5558) | version(u8) | kind(u8)`.
The version handshake is **fail-closed** (ADR-0056):

- Rust server: `flux_ir_serde::PROTOCOL_VERSION = 3`, floor
  `PROTOCOL_VERSION_MIN = 2` (`crates/flux-ir-serde/src/frame.rs`).
- Android host: `FrameDeserializer.PROTOCOL_VERSION = 0x03`, `…_MIN = 0x02`
  (`runtimes/android/host/.../wire/FrameDeserializer.kt`); a mismatch throws a
  typed `WireError` ("protocol version 0x%02X not supported by host …") before
  any tree decoding.
- iOS host: the same constants in
  `runtimes/ios/FluxHost/Sources/FluxHost/FrameDeserializer.swift`; a mismatch
  surfaces as `WireError.unsupportedVersion`, rendered by the red error banner
  (Appendix E §E.6) — never a silent mis-decode and never a native crash.

A deliberate protocol bump therefore touches exactly three sites (server + two
hosts) plus the round-trip tests
(`FrameDeserializerTest.rejectsProtocolVersionMismatchFailClosed` on Android,
`RuntimeGapTests.testRejectsProtocolVersionMismatchFailClosed` on iOS).
Embedders pin the xcframework / `:host` revision **together with** the dev
server version — a skew is a loud red banner, not a blank screen.

## 4. iOS: embedding `FluxHost.xcframework`

The xcframework ships the **engine** (SPM package `runtimes/ios/FluxHost`,
products `FluxHost` static + `FluxHostDynamic` dynamic, which itself wraps the
`FluxUIKit` adapter product from `adapters/ui-swift`). The thin host shell —
WebSocket transport, view controller, real capability bodies — lives in the
app target (`runtimes/ios/Sources/Host/`, four small files) and is the part a
consumer vendors or reimplements, exactly like the stock `FluxApp` does.

1. **Link.** Drop `FluxHost.xcframework` into your Xcode project under
   *Frameworks, Libraries, and Embedded Content* → *Embed & Sign* (both the
   device and simulator slices are in the bundle). Deployment target: iOS 16
   (the CI consumer probe builds `-target arm64-apple-ios16.0-simulator`).
2. **Vendor the shell files** from `runtimes/ios/Sources/Host/`:
   `FluxTransport.swift` (protocol + `HostConnectionState` reconnect banner),
   `FluxWebSocketTransport.swift` (`URLSessionWebSocketTask` client with the
   FR-017 1-second retry loop), `FluxHostController.swift` (mounts the
   reconciled `UIView` tree into a `UIViewController`). These compile against
   the engine's public API only.
3. **Wire the runtime** (mirrors `runtimes/ios/Sources/FluxAppMain.swift`):

```swift
import FluxHost

let table = MaterializationStringTable()
// Seed the stdlib primitive names; the Init frame interns the rest.
table.store(id: 0, value: "Text")
table.store(id: 1, value: "Button")
// … remaining stdlib names as in FluxAppMain.init()

let registry = AdapterRegistry(table: table)          // declarativeTextTier: false (default)
let executor = FluxExecutor(graph: SignalGraph(), registry: registry)
// Optional: inject real capability bodies (FLUX-045) — without this the
// capability cells resolve through the engine's dev-safe paths.
// CapabilityRegistry.realNativeHost = <your NativeCapabilityHost>

let transport = FluxWebSocketTransport(url: URL(string: "ws://127.0.0.1:7331")!)
transport.onFrame = { data in executor.handleFrame(data) }   // frames decode on the main actor
transport.connect()
```

4. **Mount the tree.** Push `FluxHostController(executor:)` into your view
   hierarchy (SwiftUI: wrap it in a `UIViewControllerRepresentable`, as
   `FluxRootView` does; UIKit: present it directly). Layer
   `FluxErrorOverlay`/`ReconnectingOverlay` from the engine module for the
   §E.6 fault banner and the FR-017 reconnect UX.
5. **Point the transport at the dev server.** Resolve the URL the way
   `FluxAppMain` does: `FLUX_WS_URL` launch environment → `FLUX_WS_URL`
   Info.plist key → `ws://127.0.0.1:7331` loopback default. A device on LAN
   uses `ws://<mac-lan-ip>:7331` (AGENTS.md §3.9).
6. **Optional native modules** (FLUX-046): register user capability wrappers
   through `FluxExecutor(graph:registry:userModuleEntries:)` and advertise
   them to the server via `FluxWebSocketTransport(url:session:userModules:)`
   (`NotesModule` in the engine module is the reference wrapper over the app's
   Documents directory).

The `Hello` handshake (`HelloFrame.bytes`, engine module) opens every
connection with `magic | version 3 | kind 0x01` plus the capability table
generated from the framework's capability IDL — the server's `is_satisfied`
check matches project-declared capabilities against exactly that table, so a
consumer app that skips step 6 simply advertises the built-in capabilities.

## 5. Android: embedding the `:host` engine

`:host` (`runtimes/android/host`) is a pure JVM module depending only on
`:adapters:ui-kotlin` and OkHttp. Until a Maven publication exists (§6), the
supported path is a **Gradle source dependency**:

1. **Vendor the modules.** Include the two directories in your build — either
   by vendoring the flux checkout as a [composite
   build](https://docs.gradle.org/current/userguide/composite_builds.html)
   (`includeBuild`) or by copying `adapters/ui-kotlin` and
   `runtimes/android/host` into your project and wiring them in
   `settings.gradle.kts`:

```kotlin
include(":adapters:ui-kotlin")
include(":runtimes:android:host")
```

2. **Depend on the engine** in your app module:

```kotlin
dependencies {
    implementation(project(":runtimes:android:host"))
    implementation(project(":adapters:ui-kotlin"))
}
```

3. **Wire the session** (mirrors `runtimes/android/app/.../FluxSession.kt`,
   a `ViewModel`): construct `FluxSession(wsUrl = "ws://<devserver>:7331")`,
   pass `nativeHost = AndroidNativeCapabilityHost(…)` so the six concrete
   capabilities (6..=11) perform real OS calls instead of the headless
   `DevNativeCapabilityHost` echoes, and pass `notesModule = NotesModule(…)`
   for the FLUX-046 file escape hatch. Call `session.start()` from your
   activity; `session.dispose()` on teardown.
4. **Or run the demo first.** The `flux-host-app-apk` artifact is the stock
   `:app` debug build — install it, set its dev-server URL, and validate the
   whole loop before touching your own app.

The Android engine decodes with the same fail-closed handshake (§3) and feeds
frames through the embedded VM into the signal graph — FR-008 — so handler
dispatch behaves identically to the stock app.

## 6. Not (yet) a supported embed path

- **Maven Central / SPM registry publication.** Artifacts today are Actions
  uploads plus a source-dependency flow for Android; there is no published
  coordinates to `implementation("…")` or `.package(url:)` against. The
  `artifact-publish` workflow is the place that would gain the publish step.
- **`:host` AAR.** Structurally impossible while the engine is pure JVM (§1) —
  and that property is what keeps the engine testable without an emulator.
- **Bitcode / library evolution.** The xcframework is assembled manually
  (bundle + injected swiftmodules) because building with library evolution
  (`BUILD_LIBRARY_FOR_DISTRIBUTION`) currently crashes the Swift frontend on
  this module; the smoke-check consumer probe is the guard that the shipped
  bundle still compiles + links for downstream apps. Revisit if the frontend
  bug is fixed upstream.

## 7. What pins each claim

| Claim | Pinned by |
|---|---|
| xcframework contents + consumer link | `artifact-publish.yml` smoke-check step (`swiftc -F … -framework FluxHost`) |
| xcframework slice layout | `FluxHost.xcframework` assembly step (Info.plist `AvailableLibraries`, swiftmodule injection) |
| `flux build` spawns + fails non-zero | `crates/flux-cli/src/build/tests.rs::failing_toolchain_makes_build_fail` |
| absent-toolchain fallback keeps sources | `…::absent_toolchain_emits_and_returns_ok` |
| fail-closed handshake (Android) | `FrameDeserializerTest.rejectsProtocolVersionMismatchFailClosed` |
| fail-closed handshake (iOS) | `RuntimeGapTests.testRejectsProtocolVersionMismatchFailClosed` |
| server-side version constants | `crates/flux-ir-serde/src/frame.rs` (`PROTOCOL_VERSION`, `PROTOCOL_VERSION_MIN`) |
| Hello advertises the IDL capability table | `HelloFrame.bytes` (GENERATED-BEGIN block, derived from `flux-devserver` capability IDL) |
| headless frame well-formedness | `crates/flux-devserver/tests/full_pipeline.rs` (Init/Delta byte-exact against `examples/counter`) |
