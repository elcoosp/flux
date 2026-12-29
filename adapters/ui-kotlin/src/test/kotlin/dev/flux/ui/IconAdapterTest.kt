package dev.flux.ui

import java.lang.ref.WeakReference
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test

class IconAdapterTest {
    @Test
    fun `icon adapter writes name and optionals on update`() {
        val adapter = IconAdapter.create()
        val view = adapter.create(10u)
        adapter.update(
            view,
            propsOf(
                PropsIndex.ICON_NAME to FluxValue.Str("star"),
                PropsIndex.ICON_SIZE to FluxValue.Float(24.0),
                PropsIndex.ICON_LABEL to FluxValue.Str("Favorite"),
            ),
        )
        assertEquals("star", view.getProperty(IconAdapter.PROP_NAME))
        assertEquals(true, view.getProperty(IconAdapter.PROP_HAS_NAME))
        assertEquals(24.0, view.getProperty(IconAdapter.PROP_SIZE))
        assertEquals("Favorite", view.getProperty(IconAdapter.PROP_LABEL))
    }

    @Test
    fun `icon adapter writes the tint on update`() {
        val adapter = IconAdapter.create()
        val view = adapter.create(11u)
        val color = FluxColor(1.0, 0.0, 0.0, 1.0)
        adapter.update(
            view,
            propsOf(
                PropsIndex.ICON_NAME to FluxValue.Str("star"),
                PropsIndex.ICON_COLOR to color.toRecord(),
            ),
        )
        assertEquals(color, view.getProperty(IconAdapter.PROP_COLOR))
    }

    @Test
    fun `icon adapter degrades safely on missing name`() {
        val adapter = IconAdapter.create()
        val view = adapter.create(12u)
        // First set a real glyph, then simulate the prop being removed: the
        // adapter must clear it so the host shows its default glyph (Appendix F
        // degrade-to-default, never a crash).
        adapter.update(view, stringProps(PropsIndex.ICON_NAME, "star"))
        assertEquals("star", view.getProperty(IconAdapter.PROP_NAME))

        adapter.update(view, Props.EMPTY)
        assertNull(view.getProperty(IconAdapter.PROP_NAME))
        assertEquals(false, view.getProperty(IconAdapter.PROP_HAS_NAME))
    }

    @Test
    fun `icon adapter is a leaf with no handler binding`() {
        val adapter = IconAdapter.create()
        val view = adapter.create(13u)
        adapter.setChildren(view, listOf(99u), listOf(adapter.create(99u)))
        assertEquals(0, view.childCount(), "Icon must not adopt children")
        val executor = FluxExecutorFake()
        adapter.bindHandler(view, Props.EMPTY, WeakReference(executor), 14u)
        assertEquals(0, executor.events.size, "Icon has no handlers")
        adapter.destroy(view)
        assertNull(view.getProperty(IconAdapter.PROP_NAME))
    }

    @Test
    fun `destroy clears the glyph to break retain cycle`() {
        val adapter = IconAdapter.create()
        val view = adapter.create(15u)
        adapter.update(view, stringProps(PropsIndex.ICON_NAME, "star"))
        adapter.destroy(view)
        assertNull(view.getProperty(IconAdapter.PROP_NAME))
        assertEquals(false, view.getProperty(IconAdapter.PROP_HAS_NAME))
    }

    @Test
    fun `icon kind is registered in the kit factory map`() {
        val factory = FluxUiKit.factoryFor(IconAdapter.KIND)
        assertFalse(factory == null, "icon kind must be registered")
        val first = FluxUiKit.adapterFor(IconAdapter.KIND)
        val second = FluxUiKit.adapterFor(IconAdapter.KIND)
        assertFalse(first === second, "each resolve must build a fresh adapter (FLUX-007)")
        assertEquals("icon", first?.kind)
    }
}
