//! Which rendering tier / host / execution path a record was captured against.

use serde::{Deserialize, Serialize};

/// Which rendering tier / host / execution path a record was captured against.
///
/// This is the axis the ADR-0048 decision turns on: it lets the harness compare
/// the imperative iOS `FluxUIKit` reconciler against a declarative `SwiftUI`
/// prototype, and the dev VM path against the release codegen path, within one
/// comparable schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scenario {
    /// iOS, current imperative `FluxUIKit` reconciler, dev VM path.
    IosImperativeDev,
    /// iOS, declarative `SwiftUI` prototype (feature-flagged), dev VM path.
    IosDeclarativeDev,
    /// iOS, release codegen path.
    IosRelease,
    /// Android, declarative `ShadowTreeRenderer` + `DirtyReconciler`, dev VM path.
    AndroidDeclarativeDev,
    /// Android, release codegen path.
    AndroidRelease,
    /// **FLUX-073:** the loopback harness — a real dev server plus a headless
    /// WebSocket client on `127.0.0.1`, exercising the full `notify` → compile →
    /// wire → apply path with no native device. The honest baseline to tighten
    /// against until a physical-device runner exists (then add `IosLanE2e` /
    /// `AndroidLanE2e` scenarios).
    LoopbackE2e,
    /// **FLUX-056:** the dev-loop frame core, measured in-process with no
    /// transport or device: reference-VM dispatch of a real lowered handler →
    /// `DispatchReport` wire frame → server minimal-patch emission → `Delta`
    /// serialization. This is the honest server-side baseline for one scroll
    /// frame on a large list until a device runner exists; the on-device
    /// tiers add view mutation, layout and raster on top of it.
    DevLoopCore,
}
