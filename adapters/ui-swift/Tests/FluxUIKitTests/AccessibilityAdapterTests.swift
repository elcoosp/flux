//  AccessibilityAdapterTests.swift
//  FLUX-044 — every FLUX-037..043 component adapter threads the a11y props
//  (`label`/`role`/`focusOrder`) onto its native view's accessibility element.
//
//  Testing Decision (docs/issues/FLUX-044-stdlib-a11y-props.md): "Each new
//  primitive's parity test asserts the a11y prop reaches the native view's
//  accessibility element on both backends." This file is the Swift backend
//  half; `adapters/ui-kotlin/.../AccessibilityAdapterTest.kt` carries the
//  identical sweep on the Kotlin backend. FLUX-043 (theming) has no component
//  and FLUX-039 (image caching) upgrades the pre-existing `Image`, so neither
//  contributes an adapter to the sweep.

import XCTest
@testable import FluxUIKit

final class AccessibilityAdapterTests: XCTestCase {
    /// The a11y props every sweep entry drives through its adapter.
    private func a11yProps() -> Props {
        Props([
            Props.propIndex(for: "label"): .str("Flux a11y"),
            Props.propIndex(for: "role"): .str("button"),
            Props.propIndex(for: "focusOrder"): .str("2"),
        ])
    }

    private func assertA11ySurfaced(
        _ kind: String,
        view: UIView,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        XCTAssertEqual(
            view.accessibilityLabel, "Flux a11y",
            "\(kind) adapter must surface the a11y label onto its native view",
            file: file, line: line
        )
        XCTAssertTrue(
            view.accessibilityTraits.contains(.button),
            "\(kind) adapter must map the a11y role onto the native trait",
            file: file, line: line
        )
        XCTAssertEqual(
            view.accessibilityHint, "focusOrder:2",
            "\(kind) adapter must surface the a11y focus order onto its native view",
            file: file, line: line
        )
    }

    @MainActor
    func testEveryFlux044AdapterSurfacesA11yPropsOnItsNativeView() {
        // Layout (FLUX-037) + Toggle.
        let stack = StackAdapter()
        let stackView = stack.create()
        stack.update(stackView, from: Props(), to: a11yProps())
        assertA11ySurfaced("stack", view: stackView)

        let grid = GridAdapter()
        let gridView = grid.create()
        grid.update(gridView, from: Props(), to: a11yProps())
        assertA11ySurfaced("grid", view: gridView)

        let spacer = SpacerAdapter()
        let spacerView = spacer.create()
        spacer.update(spacerView, from: Props(), to: a11yProps())
        assertA11ySurfaced("spacer", view: spacerView)

        let safeArea = SafeAreaAdapter()
        let safeAreaView = safeArea.create()
        safeArea.update(safeAreaView, from: Props(), to: a11yProps())
        assertA11ySurfaced("safearea", view: safeAreaView)

        let toggle = ToggleAdapter()
        let toggleView = toggle.create()
        toggle.update(toggleView, from: Props(), to: a11yProps())
        assertA11ySurfaced("toggle", view: toggleView)

        // Overlay + motion (FLUX-038/042): Modal/Sheet/Dialog share the
        // `OverlayContainerAdapter` update; Animate overrides it.
        let modal = ModalAdapter()
        let modalView = modal.create()
        modal.update(modalView, from: Props(), to: a11yProps())
        assertA11ySurfaced("modal", view: modalView)

        let sheet = SheetAdapter()
        let sheetView = sheet.create()
        sheet.update(sheetView, from: Props(), to: a11yProps())
        assertA11ySurfaced("sheet", view: sheetView)

        let dialog = DialogAdapter()
        let dialogView = dialog.create()
        dialog.update(dialogView, from: Props(), to: a11yProps())
        assertA11ySurfaced("dialog", view: dialogView)

        let animate = AnimateAdapter()
        let animateView = animate.create()
        animate.update(animateView, from: Props(), to: a11yProps())
        assertA11ySurfaced("animate", view: animateView)

        // Form (FLUX-040).
        let form = SwitchAdapter()
        let switchView = form.create()
        form.update(switchView, from: Props(), to: a11yProps())
        assertA11ySurfaced("switch", view: switchView)

        let checkbox = CheckboxAdapter()
        let checkboxView = checkbox.create()
        checkbox.update(checkboxView, from: Props(), to: a11yProps())
        assertA11ySurfaced("checkbox", view: checkboxView)

        let slider = SliderAdapter()
        let sliderView = slider.create()
        slider.update(sliderView, from: Props(), to: a11yProps())
        assertA11ySurfaced("slider", view: sliderView)

        let picker = PickerAdapter()
        let pickerView = picker.create()
        picker.update(pickerView, from: Props(), to: a11yProps())
        assertA11ySurfaced("picker", view: pickerView)

        let datePicker = DatePickerAdapter()
        let datePickerView = datePicker.create()
        datePicker.update(datePickerView, from: Props(), to: a11yProps())
        assertA11ySurfaced("datepicker", view: datePickerView)

        let textArea = TextAreaAdapter()
        let textAreaView = textArea.create()
        textArea.update(textAreaView, from: Props(), to: a11yProps())
        assertA11ySurfaced("textarea", view: textAreaView)

        // Gesture (FLUX-041): a missing/unknown `kind` early-returns into the
        // error state, so the sweep drives a valid recognizer kind.
        let gesture = GestureAdapter()
        let gestureView = gesture.create()
        let gestureProps = Props([
            Props.propIndex(for: "kind"): .str("longPress"),
            Props.propIndex(for: "label"): .str("Flux a11y"),
            Props.propIndex(for: "role"): .str("button"),
            Props.propIndex(for: "focusOrder"): .str("2"),
        ])
        gesture.update(gestureView, from: Props(), to: gestureProps)
        assertA11ySurfaced("gesture", view: gestureView)
    }

    /// The no-op counterpart (§3.5 degrade-to-default): absent a11y props
    /// leave the accessibility element untouched and never throw. The
    /// `GestureAdapter` entry carries a valid `kind` so it reaches its update
    /// tail like every other adapter (its missing-kind path is pinned by
    /// `FormGestureAdapterTests`).
    @MainActor
    func testMissingA11yPropsStayANoOp() {
        let stack = StackAdapter()
        let stackView = stack.create()
        stack.update(stackView, from: Props(), to: Props())
        XCTAssertNil(stackView.accessibilityLabel, "stack must degrade to default")

        let gesture = GestureAdapter()
        let gestureView = gesture.create()
        let noA11y = Props([Props.propIndex(for: "kind"): .str("swipe")])
        gesture.update(gestureView, from: Props(), to: noA11y)
        XCTAssertNil(gestureView.accessibilityLabel, "gesture must degrade to default")
        XCTAssertNil(gestureView.accessibilityHint, "gesture must degrade to default")
    }
}