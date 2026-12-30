package dev.flux.ui

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test

/**
 * FLUX-044 — accessibility props (`label`, `role`, `focusOrder`) are
 * host-render-only and resolved by name from the same FNV-1a index space the
 * dev server uses for every prop (AGENTS.md §3.2). They carry no wire field of
 * their own, so a leaf adapter must surface them onto the native view's
 * accessibility element and never throw when they are absent.
 */
class AccessibilityAdapterTest {
    @Test
    fun `text adapter surfaces a11y label role and focusOrder`() {
        val adapter = TextAdapter.create()
        val view = adapter.create(10u)
        val props =
            propsOf(
                PropsIndex.TEXT_TEXT to FluxValue.Str("Count"),
                PropsIndex.A11Y_LABEL to FluxValue.Str("Tap count"),
                PropsIndex.A11Y_ROLE to FluxValue.Str("header"),
                PropsIndex.A11Y_FOCUS_ORDER to FluxValue.Str("3"),
            )
        adapter.update(view, props)
        assertEquals("Tap count", view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_LABEL))
        assertEquals("header", view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_ROLE))
        assertEquals("3", view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_FOCUS_ORDER))
    }

    @Test
    fun `missing a11y props are a no-op`() {
        val view = FluxNativeViewImpl(11u, "text")
        view.applyAccessibility(propsOf(PropsIndex.TEXT_TEXT to FluxValue.Str("Hi")))
        assertNull(view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_LABEL))
        assertNull(view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_ROLE))
        assertNull(view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_FOCUS_ORDER))
    }

    @Test
    fun `a11y indices are derived from prop names not positions`() {
        // The dev server hashes the prop *name*, so the constant must match
        // `flux_ir::lower::prop_index_for_name("label" | "role" | "focusOrder")`.
        assertEquals(PropsIndex.propIndexForName("label"), PropsIndex.A11Y_LABEL)
        assertEquals(PropsIndex.propIndexForName("role"), PropsIndex.A11Y_ROLE)
        assertEquals(PropsIndex.propIndexForName("focusOrder"), PropsIndex.A11Y_FOCUS_ORDER)
    }

    @Test
    fun `button adapter surfaces a11y props`() {
        val adapter = ButtonAdapter.create()
        val view = adapter.create(12u)
        val props =
            propsOf(
                PropsIndex.BUTTON_TEXT to FluxValue.Str("Go"),
                PropsIndex.A11Y_LABEL to FluxValue.Str("Navigate"),
            )
        adapter.update(view, props)
        assertEquals("Navigate", view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_LABEL))
    }

    /**
     * FLUX-044 Testing Decision: "Each new primitive's parity test asserts the
     * a11y prop reaches the native view's accessibility element on both
     * backends." This is the Kotlin backend half: every FLUX-037..043
     * component adapter (layout Stack/Grid/Spacer/SafeArea + Toggle, overlay
     * Modal/Sheet/Dialog + Animate, form Switch/Checkbox/Slider/Picker/
     * DatePicker/TextArea, Gesture) must thread `applyAccessibility` so the
     * props reach its native view. FLUX-043 (theming) carries no component
     * and FLUX-039 (image caching) upgrades the pre-existing `Image`, so
     * neither contributes an adapter to this sweep.
     */
    @Test
    fun `every FLUX-037 to 043 adapter surfaces a11y props on its native view`() {
        val adapters =
            mapOf(
                "stack" to StackAdapter.create(),
                "grid" to GridAdapter.create(),
                "spacer" to SpacerAdapter.create(),
                "safearea" to SafeAreaAdapter.create(),
                "modal" to ModalAdapter.create(),
                "sheet" to SheetAdapter.create(),
                "dialog" to DialogAdapter.create(),
                "animate" to AnimateAdapter.create(),
                "switch" to SwitchAdapter.create(),
                "toggle" to ToggleAdapter.create(),
                "checkbox" to CheckboxAdapter.create(),
                "slider" to SliderAdapter.create(),
                "picker" to PickerAdapter.create(),
                "datepicker" to DatePickerAdapter.create(),
                "textarea" to TextAreaAdapter.create(),
                "gesture" to GestureAdapter.create(),
            )
        assertEquals(16, adapters.size, "the FLUX-037..043 sweep covers every component adapter")

        val props =
            propsOf(
                PropsIndex.A11Y_LABEL to FluxValue.Str("Flux a11y"),
                PropsIndex.A11Y_ROLE to FluxValue.Str("button"),
                PropsIndex.A11Y_FOCUS_ORDER to FluxValue.Str("2"),
            )
        adapters.forEach { (kind, adapter) ->
            val view = adapter.create(20u)
            adapter.update(view, props)
            assertEquals(
                "Flux a11y",
                view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_LABEL),
                "$kind adapter must thread the a11y label to its native view",
            )
            assertEquals(
                "button",
                view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_ROLE),
                "$kind adapter must thread the a11y role to its native view",
            )
            assertEquals(
                "2",
                view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_FOCUS_ORDER),
                "$kind adapter must thread the a11y focusOrder to its native view",
            )
        }
    }

    /**
     * The sweep's no-a11y counterpart: with the props absent the adapters stay
     * no-op (degrade to default, never throw — §3.5), mirroring the leaf
     * adapter contract above.
     */
    @Test
    fun `missing a11y props stay a no-op on FLUX-037 to 043 adapters`() {
        val adapters =
            listOf(
                StackAdapter.create(),
                GridAdapter.create(),
                SpacerAdapter.create(),
                SafeAreaAdapter.create(),
                ModalAdapter.create(),
                SheetAdapter.create(),
                DialogAdapter.create(),
                AnimateAdapter.create(),
                SwitchAdapter.create(),
                ToggleAdapter.create(),
                CheckboxAdapter.create(),
                SliderAdapter.create(),
                PickerAdapter.create(),
                DatePickerAdapter.create(),
                TextAreaAdapter.create(),
                GestureAdapter.create(),
            )
        adapters.forEach { adapter ->
            val view = adapter.create(21u)
            adapter.update(view, propsOf())
            assertNull(
                view.getProperty(FluxNativeView.PROP_ACCESSIBILITY_LABEL),
                "${adapter.kind} adapter must degrade to default when a11y props are absent",
            )
        }
    }
}
