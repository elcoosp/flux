/// One method on a capability: its wire name, numeric id, and sync/async
/// binding (FLUX-070).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MethodIdl {
    /// The method name as written in `.flux` (e.g. `take`, `navigate`).
    pub name: &'static str,
    /// The numeric method id used by `CALL_CAP`.
    pub id: u16,
    /// Declared `async fn` (FLUX-070): the release host resolves the result
    /// cell after the call returns, so the lowerer emits `AWAIT` after
    /// `CALL_CAP` (ADR-0045 §3). `false` for a plain `fn` — the cell is
    /// already `Ready` on return and the sync hot path stays park-free.
    pub is_async: bool,
}

impl MethodIdl {
    /// Declares an `async fn` method: its result cell resolves after the call
    /// returns (camera, network, sensors — the platform calls that wait on the
    /// OS), so compiled callers park on the cell and resume on resolution.
    #[must_use]
    pub const fn async_method(name: &'static str, id: u16) -> Self {
        Self {
            name,
            id,
            is_async: true,
        }
    }

    /// Declares a sync `fn` method: its result cell is already `Ready` on
    /// return, so no `AWAIT` is emitted (ADR-0045 §3 keeps the sync hot path
    /// park-free — a `Ready` cell would only add a no-op interpreter re-entry).
    #[must_use]
    pub const fn sync_method(name: &'static str, id: u16) -> Self {
        Self {
            name,
            id,
            is_async: false,
        }
    }
}

/// One capability: its wire name, numeric id, and methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilityIdl {
    /// The capability name as written in `.flux` and advertised in `Hello`.
    pub name: &'static str,
    /// The numeric capability id used by `CALL_CAP`.
    pub id: u32,
    /// The methods this capability exposes.
    pub methods: &'static [MethodIdl],
}

impl CapabilityIdl {
    /// Resolves a numeric `(cap_id, method_id)` pair to its wire names.
    ///
    /// Returns `None` when the ids are not part of the MLP manifest — a program
    /// that `CALL_CAP`s an unknown id cannot be satisfied by any host.
    #[must_use]
    pub fn names_for(cap_id: u32, method_id: u16) -> Option<(&'static str, &'static str)> {
        let cap = CAPABILITY_IDL.iter().find(|c| c.id == cap_id)?;
        let method = cap.methods.iter().find(|m| m.id == method_id)?;
        Some((cap.name, method.name))
    }

    /// Resolves a capability name to its numeric id, or `None` if the name is
    /// not part of the MLP manifest.
    ///
    /// Used by the IR lower to emit the `CALL_CAP` `cap_id` from the capability
    /// identifier written in `.flux`, so the compiler and runtime stay in lock-
    /// step with [`CAPABILITY_IDL`].
    #[must_use]
    pub fn id_for(name: &str) -> Option<u32> {
        CAPABILITY_IDL.iter().find(|c| c.name == name).map(|c| c.id)
    }

    /// Resolves a `(capability_name, method_name)` pair to its numeric method id,
    /// or `None` if either name is not part of the MLP manifest.
    #[must_use]
    pub fn method_id_for(cap: &str, method: &str) -> Option<u16> {
        let cap = CAPABILITY_IDL.iter().find(|c| c.name == cap)?;
        cap.methods.iter().find(|m| m.name == method).map(|m| m.id)
    }

    /// Reports the sync/async binding declared for `(cap, method)`
    /// (FLUX-070, ADR-0045 §3 — "Lowering decides sync-vs-async from the
    /// capability IDL").
    ///
    /// `None` when the pair is not part of the MLP manifest (a user
    /// capability, FLUX-046): its binding is a contract between the app and
    /// its host, outside this table, so the lowerer keeps the v1
    /// `CALL_CAP`-only shape for it.
    #[must_use]
    pub fn method_is_async(cap: &str, method: &str) -> Option<bool> {
        let cap = CAPABILITY_IDL.iter().find(|c| c.name == cap)?;
        cap.methods
            .iter()
            .find(|m| m.name == method)
            .map(|m| m.is_async)
    }
}

/// The MLP capability set (mirrors `stdlib/capabilities.flux`).
///
/// IDs are stable and match the native `CapabilityRegistry` tables (cap 1 =
/// Camera, cap 2 = Storage, cap 3 = RouterNav, cap 4 = Clipboard, cap 5 =
/// Geolocation). Sync vs async is a binding detail declared per method
/// (FLUX-070): sync methods resolve the result cell before returning; async
/// methods (platform calls that wait on the OS — camera, permissions, network,
/// sensors) resolve through the VM's await machinery (ADR-0044 / ADR-0045) and
/// return a `Result` on failure. The classification follows the FLUX-070 doc
/// ("Camera.take, Clipboard.get, Geolocation.get, Storage.get, and the
/// real-sensor async methods are `async fn`; pure in-memory sync methods
/// (`Storage.set` dev echo, `Router.navigate`) stay `fn`") and the host
/// registries' `[async]` annotations; `stdlib/capabilities.flux` mirrors it
/// with `async fn` markers (guarded by the devserver parity test).
pub const CAPABILITY_IDL: &[CapabilityIdl] = &[
    CapabilityIdl {
        name: "Camera",
        id: 1,
        methods: &[
            // Camera control waits on the OS (AVCaptureSession / Camera2) — async.
            MethodIdl::async_method("takePicture", 1),
            MethodIdl::async_method("startPreview", 2),
            MethodIdl::async_method("stopPreview", 3),
        ],
    },
    CapabilityIdl {
        name: "Storage",
        id: 2,
        methods: &[
            // Mutations resolve in place (dev echo / UserDefaults write); reads
            // resolve through the persisted store — the FLUX-070 split.
            MethodIdl::sync_method("setItem", 1),
            MethodIdl::async_method("getItem", 2),
            MethodIdl::sync_method("removeItem", 3),
            // --- FLUX-078: the iOS host registers a `(2, 99)` reference async
            // capability (ADR-0045 result-cell demo). It was hand-assigned on the
            // host and never declared here, so its id was non-deterministic.
            // Declare it deterministically so both hosts and the server agree.
            MethodIdl::async_method("devReferenceAsync", 99),
        ],
    },
    CapabilityIdl {
        name: "RouterNav",
        id: 3,
        methods: &[
            // Navigation records the route target in place — sync (FLUX-070).
            MethodIdl::sync_method("navigate", 1),
        ],
    },
    CapabilityIdl {
        name: "Clipboard",
        id: 4,
        methods: &[
            // Pasteboard writes resolve in place; reads resolve through the
            // pasteboard (FLUX-070 names `Clipboard.get` async).
            MethodIdl::sync_method("setString", 1),
            MethodIdl::async_method("getString", 2),
        ],
    },
    CapabilityIdl {
        name: "Geolocation",
        id: 5,
        methods: &[
            // Location fixes wait on the OS provider (CLLocationManager /
            // FusedLocationProvider) — async (FLUX-070).
            MethodIdl::async_method("getCurrentPosition", 1),
        ],
    },
    // --- FLUX-045: six concrete native capabilities (PRD-Q deferred set) ---
    // IDs continue the stable sequence; native host bodies are wired in
    // `runtimes/android/host` + `runtimes/ios` (parallel-owned, not here).
    CapabilityIdl {
        name: "Push",
        id: 6,
        methods: &[
            // Notification grant registration resolves async through the VM's
            // await machinery (ADR-0045); the host registry marks it `[async]`.
            MethodIdl::async_method("registerForNotifications", 1),
            MethodIdl::sync_method("scheduleNotification", 2),
        ],
    },
    CapabilityIdl {
        name: "Biometric",
        id: 7,
        methods: &[
            // LAContext / BiometricPrompt authentication resolves when the
            // user answers the prompt — async.
            MethodIdl::async_method("authenticate", 1),
        ],
    },
    CapabilityIdl {
        name: "Background",
        id: 8,
        methods: &[
            // BGTaskScheduler / WorkManager scheduling resolves through the
            // OS — the host registry marks it `[async]`.
            MethodIdl::async_method("schedule", 1),
        ],
    },
    CapabilityIdl {
        name: "FileSystem",
        id: 9,
        methods: &[
            // Sandboxed file I/O is blocking (FileManager / java.io): the cell
            // is Ready on return, same immediate-resolution class as Storage
            // mutations.
            MethodIdl::sync_method("readAsString", 1),
            MethodIdl::sync_method("writeAsString", 2),
            MethodIdl::sync_method("delete", 3),
        ],
    },
    CapabilityIdl {
        name: "DeepLink",
        id: 10,
        methods: &[
            // Fire-and-forget: opens the external handler and returns — sync.
            MethodIdl::sync_method("openURL", 1),
        ],
    },
    CapabilityIdl {
        name: "Sensors",
        id: 11,
        methods: &[
            // Device motion / ambient sensors (CMMotionManager /
            // SensorManager) deliver readings asynchronously — FLUX-070's
            // "real-sensor async methods".
            MethodIdl::async_method("read", 1),
        ],
    },
    // --- FLUX-048: WebView escape-hatch capability (release valve: embed web). ---
    // `load` (12,1) sets the webview `src` (a URL or html); `evaluate` (12,2)
    // runs JS in the page; `sendMessage` (12,3) posts to the host↔web bridge.
    CapabilityIdl {
        name: "WebView",
        id: 12,
        methods: &[
            // `load` assigns the src in place; `evaluate` resolves when the page
            // returns the script result (evaluateJavaScript completion);
            // `sendMessage` posts to the bridge and returns.
            MethodIdl::sync_method("load", 1),
            MethodIdl::async_method("evaluate", 2),
            MethodIdl::sync_method("sendMessage", 3),
        ],
    },
    // --- FLUX-046: native-module escape hatch (wrap any native SDK). ---
    // The host allow-lists which module names resolve (LANE-I); an undeclared
    // module is denied at the gate like any capability. `invoke` (13,1) calls a
    // method on the wrapped native module with positional args. Declared before
    // Http/Persist (ids 14/15) so the table follows id order.
    CapabilityIdl {
        name: "NativeModule",
        id: 13,
        methods: &[
            // The dev echo resolves in place; the wrapped SDK's timing is the
            // app binding's contract, so the manifest declares sync (v1 shape).
            MethodIdl::sync_method("invoke", 1),
        ],
    },
    // --- FLUX-047: HTTP fetch/JSON + structured persistence capabilities. ---
    // `Http` performs async network requests (resolves through the VM's await
    // machinery, ADR-0044/0045); `Persist` is structured, queryable local
    // persistence beyond key-value `Storage` (a thin queryable store).
    CapabilityIdl {
        name: "Http",
        id: 14,
        methods: &[
            // Network round-trips resolve when the response arrives — async.
            MethodIdl::async_method("fetch", 1),
            MethodIdl::async_method("getJson", 2),
            MethodIdl::async_method("postJson", 3),
        ],
    },
    CapabilityIdl {
        name: "Persist",
        id: 15,
        methods: &[
            // Mirrors the Storage split (FLUX-070): mutations resolve in place;
            // reads and field queries resolve through the persisted store.
            MethodIdl::sync_method("put", 1),
            MethodIdl::async_method("get", 2),
            MethodIdl::async_method("query", 3),
            MethodIdl::sync_method("delete", 4),
        ],
    },
];
