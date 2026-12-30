package dev.flux.host.vm

import dev.flux.host.transport.HttpOkHttpTransport

/**
 * The MLP dev capability table (spec task G4) — FLUX-088 slice 33.
 *
 * Extracted from `CapabilityRegistry.makeDev` so the registry core
 * (`CapabilityRegistry.kt`: the `CapabilityImpl` vocabulary, the `(capId,
 * methodId)` key space, lookup and the factory entry points) and the ~20-entry
 * dev table each own one responsibility. The returned entries are consumed by
 * `CapabilityRegistry.fromEntries` (last-wins), so the insertion order below is
 * the registration order — the same order the former in-place `LinkedHashMap`
 * build produced.
 *
 * Dev/test bodies are deterministic in-memory echoes (the MLP dev host has no
 * real pasteboard/location/capture); caps 6..=11 delegate to the injected
 * [NativeCapabilityHost] and `Http`/`Persist` (FLUX-047) fetch through
 * [HttpOkHttpTransport] — the app shell supplies the real OS halves.
 */
internal fun devRegistryEntries(
    store: StorageBackend,
    nativeHost: NativeCapabilityHost,
): List<Pair<CapabilityKey, CapabilityImpl>> =
    buildList {
        fun put(
            capId: UInt,
            methodId: UShort,
            impl: CapabilityImpl,
        ) {
            add(CapabilityKey(capId, methodId) to impl)
        }
        // Camera.take (1,1): oracle-parity echo into signal 99; return its id.
        // The dev-safe camera bridge (real capture behind CameraX
        // ImageCapture) is intentionally NOT wired here so the oracle
        // vector stays deterministic (Task 2, LANE-C): headless/JVM tests
        // keep this echo; the app shell supplies real capture via a
        // separate `CameraCapability` that still writes field 0 → 99.
        put(1u, 1u.toUShort()) { args, signals ->
            val arg =
                when (val a = args) {
                    is FluxValue.RecordVal -> a.fields.firstOrNull()?.value
                    else -> null
                } ?: throw VmError(VmErrorKind.TYPE_MISMATCH, 0u)
            signals.write(99u, arg)
            99u
        }
        // Camera.startPreview (1,2): record preview flag in signal 96; return its id.
        put(1u, 2u.toUShort()) { _args, signals ->
            signals.write(96u, FluxValue.BoolVal(true))
            96u
        }
        // Camera.stopPreview (1,3): clear preview flag; return its id.
        put(1u, 3u.toUShort()) { _args, signals ->
            signals.write(96u, FluxValue.BoolVal(false))
            96u
        }
        // Storage.set(key, value) (2,1): persist into the backend, expose via signal 95.
        put(2u, 1u.toUShort()) { args, signals ->
            val keyId =
                when (val rec = args) {
                    is FluxValue.RecordVal ->
                        rec.fields.firstOrNull()?.value?.let { first ->
                            if (first is FluxValue.StrVal) first.id else null
                        }
                    else -> null
                } ?: throw VmError(VmErrorKind.TYPE_MISMATCH, 0u)
            val value =
                when (val rec = args) {
                    is FluxValue.RecordVal -> rec.fields.getOrNull(1)?.value
                    else -> null
                } ?: throw VmError(VmErrorKind.TYPE_MISMATCH, 0u)
            store.put(keyId, value)
            signals.write(95u, value)
            95u
        }
        // Storage.get(key) (2,2): read the persisted value, expose via signal 95.
        put(2u, 2u.toUShort()) { args, signals ->
            val keyId =
                when (val rec = args) {
                    is FluxValue.RecordVal ->
                        rec.fields.firstOrNull()?.value?.let { first ->
                            if (first is FluxValue.StrVal) first.id else null
                        }
                    else -> null
                } ?: throw VmError(VmErrorKind.TYPE_MISMATCH, 0u)
            val value = store.get(keyId) ?: FluxValue.NullVal
            signals.write(95u, value)
            95u
        }
        // Storage.delete(key) (2,3): clear the persisted value, expose `null` via signal 95.
        put(2u, 3u.toUShort()) { args, signals ->
            val keyId =
                when (val rec = args) {
                    is FluxValue.RecordVal ->
                        rec.fields.firstOrNull()?.value?.let { first ->
                            if (first is FluxValue.StrVal) first.id else null
                        }
                    else -> null
                } ?: throw VmError(VmErrorKind.TYPE_MISMATCH, 0u)
            store.put(keyId, null)
            signals.write(95u, FluxValue.NullVal)
            95u
        }
        // RouterNav.navigate(target) (3,1): record target in signal 97; return its id.
        put(3u, 1u.toUShort()) { args, signals ->
            signals.write(97u, args)
            97u
        }
        // Clipboard.set(value) (4,1): echo the value into signal 94 (the
        // Clipboard result cell). The MLP dev host has no real pasteboard,
        // so the dev body is a deterministic echo; release mode would
        // forward to UIPasteboard / ClipboardManager.
        put(4u, 1u.toUShort()) { args, signals ->
            signals.write(94u, args)
            94u
        }
        // Clipboard.get() (4,2): surface the last set value (signal 94) through
        // signal 93; default to `null` when nothing was set.
        put(4u, 2u.toUShort()) { _args, signals ->
            val value = signals.read(94u) ?: FluxValue.NullVal
            signals.write(93u, value)
            93u
        }
        // Geolocation.get() (5,1): the MLP dev host has no real location
        // provider, so surface a deterministic `null` (no fix available)
        // through signal 92. Release mode would resolve CLLocationManager /
        // FusedLocationProvider and write the coordinate here.
        put(5u, 1u.toUShort()) { _args, signals ->
            signals.write(92u, FluxValue.NullVal)
            92u
        }
        // WebView (12): escape-valve native web content (FLUX-048). All three
        // ops route through the injectable [NativeCapabilityHost] seam exactly
        // like caps 6..=11: `load` (12,1) navigates the live webview, `evaluate`
        // (12,2) runs JS in the page, `sendMessage` (12,3) posts to the host↔web
        // bridge. The default dev host echoes deterministically (headless JVM
        // tests; the load echo keeps the signal-82 contract), and the app shell
        // performs the real WKWebView / android.webkit calls. No OS permission
        // is required (PermissionKind::None) — sandboxing is the containment.
        put(12u, 1u.toUShort()) { args, signals ->
            nativeHost.call(12u, 1u.toUShort(), args, signals)
        }
        put(12u, 2u.toUShort()) { args, signals ->
            nativeHost.call(12u, 2u.toUShort(), args, signals)
        }
        put(12u, 3u.toUShort()) { args, signals ->
            nativeHost.call(12u, 3u.toUShort(), args, signals)
        }
        // NativeModule (13): wraps an arbitrary native SDK through the
        // `.native` escape hatch (FLUX-046). `invoke` (13,1) records the
        // requested (name, method) into signal 83; gated by
        // PermissionKind::NativeModule (the LANE-I allow-list), never an
        // open CALL_NATIVE.
        put(13u, 1u.toUShort()) { args, signals ->
            val request = (args as? FluxValue.RecordVal)?.fields?.firstOrNull()?.value ?: FluxValue.NullVal
            signals.write(83u, request)
            83u
        }
        // Reference async capability (2,99): allocate a fresh Pending cell, return its id
        // immediately (ADR-0045). The host resolves it later via SignalStore.resolveCell,
        // resuming the awaiting handler. Mirrors the oracle's `async_deferred`.
        put(2u, 99u.toUShort()) { _args, signals ->
            val id = signals.allocateCell()
            signals.markPending(id)
            id
        }
        // --- FLUX-045: six concrete native capabilities (PRD-Q deferred set) ---
        // ids 6..=11 are delegated to the injectable [NativeCapabilityHost]
        // (defaults to [DevNativeCapabilityHost] for dev/test; the app shell
        // supplies [AndroidNativeCapabilityHost] with real OS calls). This keeps
        // the pure-JVM `:host` core free of `android.*` imports while the real
        // device frameworks live in the app shell.
        for (cap in 6u..11u) {
            for (method in ushortRange(1u, 3u)) {
                put(cap, method) { args, signals ->
                    nativeHost.call(cap, method, args, signals)
                }
            }
        }
        // --- FLUX-047: Http (14) async + Persist (15) sync host bodies. ---
        // These reuse `store` (the same StorageBackend as `Storage`, since
        // Persist is a queryable wrapper over it) and a per-registry
        // HttpRequestStore + HttpOkHttpTransport so a real fetch resolves
        // through the network. The closures are generated by
        // [httpPersistEntries] to keep this table focused.
        val httpStore = HttpRequestStore()
        val httpTransport: HttpTransport = HttpOkHttpTransport()
        addAll(httpPersistEntries(httpStore, httpTransport, store))
    }

/** Builds the inclusive `UShort` sequence for the span from `start` to `end` (Kotlin has no `UShortRange` literal). */
private fun ushortRange(
    start: UInt,
    end: UInt,
): List<UShort> = (start..end).map { it.toUShort() }
