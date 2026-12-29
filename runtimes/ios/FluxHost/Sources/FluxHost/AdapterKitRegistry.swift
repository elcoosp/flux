//  AdapterKitRegistry.swift
//  The component→adapter registry for the adapter kit (FLUX-088 slice 43),
//  extracted from `AdapterKit.swift`: `AdapterRegistry` maps component ids and
//  names onto adapter factories (one table, seeded from the Init frame's
//  string table). The translation layer lives in `AdapterKit.swift`.

import Foundation
import FluxUIKit

@MainActor
public struct AdapterRegistry {
    /// Factories keyed by component name.
    private let byName: [String: RegistryFactory]
    /// The string table used to resolve a `ComponentId` to its name.
    private let table: MaterializationStringTable

    /// Creates a registry from `table`, binding every interned name that is a
    /// known primitive.
    ///
    /// - Parameter declarativeTextTier: the ADR-0048 Phase-1 feature flag
    ///   (FLUX-065). When `true`, `Text` nodes are built by the
    ///   `DeclarativeTextAdapter` SwiftUI prototype instead of the imperative
    ///   `TextAdapter`, so the FLUX-066 harness can measure both iOS tiers
    ///   through the same reconciler seam. Defaults to `false` — the
    ///   imperative UIKit tier keeps shipping until the ADR-0048 decision is
    ///   recorded.
    public init(table: MaterializationStringTable, declarativeTextTier: Bool = false) {
        self.byName = [
            "Text": { executor in
                if declarativeTextTier {
                    AnyFluxAdapter(DeclarativeTextAdapter(executor: executor))
                } else {
                    AnyFluxAdapter(TextAdapter(executor: executor))
                }
            },
            "Button": { AnyFluxAdapter(ButtonAdapter(executor: $0)) },
            "Column": { AnyFluxAdapter(ColumnAdapter(executor: $0)) },
            "Row": { AnyFluxAdapter(RowAdapter(executor: $0)) },
            "TextInput": { AnyFluxAdapter(TextInputAdapter(executor: $0)) },
            "Image": { AnyFluxAdapter(ImageAdapter(executor: $0)) },
            // FLUX-093 vector icon primitive (roadmap §4 media & input).
            "Icon": { AnyFluxAdapter(IconAdapter(executor: $0)) },
            "Router": { AnyFluxAdapter(RouterAdapter(executor: $0)) },
            "Screen": { AnyFluxAdapter(ScreenAdapter(executor: $0)) },
            // FLUX-037 layout primitives.
            "Stack": { AnyFluxAdapter(StackAdapter(executor: $0)) },
            "Grid": { AnyFluxAdapter(GridAdapter(executor: $0)) },
            "Spacer": { AnyFluxAdapter(SpacerAdapter(executor: $0)) },
            "SafeArea": { AnyFluxAdapter(SafeAreaAdapter(executor: $0)) },
            // FLUX-038 overlay containers + FLUX-042 animation wrapper (degraded
            // container form; native presentation/animation gated on ADR-0048).
            "Modal": { AnyFluxAdapter(ModalAdapter(executor: $0)) },
            "Sheet": { AnyFluxAdapter(SheetAdapter(executor: $0)) },
            "Dialog": { AnyFluxAdapter(DialogAdapter(executor: $0)) },
            "Animate": { AnyFluxAdapter(AnimateAdapter(executor: $0)) },
            // FLUX-040 form primitives (PRD-N family).
            "Switch": { AnyFluxAdapter(SwitchAdapter(executor: $0)) },
            // FLUX-077 — `Toggle` (data-driven two-state control, FLUX-072).
            "Toggle": { AnyFluxAdapter(ToggleAdapter(executor: $0)) },
            "Checkbox": { AnyFluxAdapter(CheckboxAdapter(executor: $0)) },
            "Slider": { AnyFluxAdapter(SliderAdapter(executor: $0)) },
            "Picker": { AnyFluxAdapter(PickerAdapter(executor: $0)) },
            "DatePicker": { AnyFluxAdapter(DatePickerAdapter(executor: $0)) },
            "TextArea": { AnyFluxAdapter(TextAreaAdapter(executor: $0)) },
            // FLUX-041 gesture primitive (PRD-N family).
            "Gesture": { AnyFluxAdapter(GestureAdapter(executor: $0)) },
            // FLUX-056 `ScrollView` (PRD-N family).
            "ScrollView": { AnyFluxAdapter(ScrollViewAdapter(executor: $0)) },
            // FLUX-048 `WebHost` (sandboxed native web view; see `FluxUIKit.WebHostView`).
            "WebHost": { AnyFluxAdapter(WebHostView(executor: $0)) },
        ]
        self.table = table
    }

    /// The component name `componentId` resolves to when this registry can
    /// build an adapter for it. Returns `nil` when the id is not interned or
    /// names no registered primitive.
    ///
    /// Exposes the resolution step independently of adapter construction:
    /// `make(for:)` returns a type-erased `AnyFluxAdapter` whose concrete kind
    /// is not recoverable, so tests and diagnostics resolve the name here.
    /// `kind(for:)` and `make(for:)` agree on every id — see the
    /// `AdapterRegistryTests` consistency checks.
    func kind(for componentId: UInt32) -> String? {
        guard let name = table.lookup(componentId), byName[name] != nil else { return nil }
        return name
    }

    /// Produces a fresh adapter for `componentId`, wired to `executor`, or
    /// `nil` if the id is unbound.
    ///
    /// Unbound ids are user-defined `Component` nodes (e.g. `Counter`): the
    /// dev server lowers them to `Component` roots with no primitive adapter,
    /// and the reconciler renders those as plain containers (see
    /// `ShadowTreeReconciler`). `make` itself returns `nil` for unbound ids;
    /// the reconciler supplies the container fallback so a typo'd primitive is
    /// surfaced (B8) rather than silently swallowed.
    func make(for componentId: UInt32, executor: (any FluxUIKit.FluxExecutor)?) -> AnyFluxAdapter? {
        guard let name = table.lookup(componentId), let factory = byName[name] else { return nil }
        return factory(executor)
    }

    /// Produces a fresh adapter for a component resolved to `name` by the
    /// caller (typically via the frame-synced string table), wired to
    /// `executor`, or `nil` if the name is unbound.
    func make(named name: String, executor: (any FluxUIKit.FluxExecutor)?) -> AnyFluxAdapter? {
        guard let factory = byName[name] else { return nil }
        return factory(executor)
    }

    /// Every component name this registry can resolve.
    var resolvedComponentIds: [UInt32] {
        byName.keys.compactMap { table.id(for: $0) }
    }
}
