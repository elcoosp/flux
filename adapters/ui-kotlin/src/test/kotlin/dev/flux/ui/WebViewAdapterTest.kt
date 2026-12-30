package dev.flux.ui

import java.lang.ref.WeakReference
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test

/**
 * Parity test for [WebViewAdapter] (FLUX-048): `update` must record the `src`
 * prop onto the [FluxNativeView] so the runtime mounts a sandboxed web view,
 * and must clear it on a missing/empty `src`. The prop index is derived by name
 * (FNV-1a, AGENTS.md §3.2) — never hardcoded.
 */
class WebViewAdapterTest {
    private val srcIndex = PropsIndex.propIndexForName("src")

    @Test
    fun `records resolved src onto the view`() {
        val adapter = WebViewAdapter.create()
        val view = adapter.create(1u)
        adapter.update(view, stringProps(srcIndex, "https://example.com"))
        assertEquals("https://example.com", view.getProperty(WebViewAdapter.PROP_SRC))
        assertEquals(true, view.getProperty(WebViewAdapter.PROP_HAS_SRC))
    }

    @Test
    fun `clears src when missing or empty`() {
        val adapter = WebViewAdapter.create()
        val view = adapter.create(2u)
        // Set, then clear.
        adapter.update(view, stringProps(srcIndex, "https://example.com"))
        adapter.update(view, Props.EMPTY)
        assertNull(view.getProperty(WebViewAdapter.PROP_SRC))
        assertEquals(false, view.getProperty(WebViewAdapter.PROP_HAS_SRC))
    }
}

// ── FLUX-048: the onMessage message-bridge callback identity ─────────────────

@Test
fun `bindHandler records the onMessage identity and node id`() {
    val adapter = WebViewAdapter.create()
    val view = adapter.create(5u)
    val props = propsOf(PropsIndex.WEBVIEW_ON_MESSAGE to FluxValue.HandlerRef(77u))
    adapter.bindHandler(view, props, WeakReference(null), 5u)
    assertEquals(77u, view.getProperty(WebViewAdapter.PROP_ON_MESSAGE_HANDLER))
    assertEquals(5u, view.getProperty(FluxNativeView.PROP_NODE_ID))
}

@Test
fun `destroy clears the onMessage identity`() {
    val adapter = WebViewAdapter.create()
    val view = adapter.create(6u)
    val props = propsOf(PropsIndex.WEBVIEW_ON_MESSAGE to FluxValue.HandlerRef(77u))
    adapter.bindHandler(view, props, WeakReference(null), 6u)
    adapter.destroy(view)
    assertEquals(0u, view.getProperty(WebViewAdapter.PROP_ON_MESSAGE_HANDLER))
    assertNull(view.getProperty(WebViewAdapter.PROP_EXECUTOR))
}
