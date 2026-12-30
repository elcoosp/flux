package dev.flux.app

import dev.flux.app.native.FluxWebJsBridge
import dev.flux.app.native.WebHostHandle
import dev.flux.app.native.WebHostViews
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Test

/**
 * FLUX-048 — the WebView escape hatch's bridge callback + live-view registry,
 * on the plain JVM (AGENTS.md §1.1): the `@JavascriptInterface` dispatch path
 * ([FluxWebJsBridge]) and the [WebHostViews] registry the WebView capability
 * ops resolve against. The real `android.webkit` glue compiles in CI
 * (`:app:test` / `assembleDebug`); the renderer mounts it through
 * `RenderWebHost` (`ShadowTreeRendererLeaves.kt`).
 */
class WebHostBridgeTest {
    /** The issue's Testing Decisions pin: "a JVM test asserts the bridge callback fires." */
    @Test
    fun `web message bridge dispatches the bound onMessage handler with the payload`() {
        var received: Triple<UInt, UInt, String>? = null
        val bridge =
            FluxWebJsBridge(9u, 7u) { nodeId, handlerId, message ->
                received = Triple(nodeId, handlerId, message)
            }

        bridge.postMessage("hello from page")

        assertEquals(Triple(9u, 7u, "hello from page"), received, "node id, handler id, and the exact message must reach the dispatch callback")
    }

    @Test
    fun `webhost views registry resolves the most recently mounted handle`() {
        val first = RecordingHandle()
        val second = RecordingHandle()
        WebHostViews.register(1u, first)
        WebHostViews.register(2u, second)

        try {
            assertSame(second, WebHostViews.primary(), "the most recently mounted webview is primary")
        } finally {
            WebHostViews.unregister(1u)
            WebHostViews.unregister(2u)
        }
    }

    @Test
    fun `unregistering the primary webview leaves no live handle`() {
        val handle = RecordingHandle()
        WebHostViews.register(3u, handle)

        WebHostViews.unregister(3u)

        assertNull(WebHostViews.primary(), "with no mounted WebHost the capability ops must find no handle")
    }

    /** Minimal [WebHostHandle] double — no android.webkit surface needed. */
    private class RecordingHandle : WebHostHandle {
        override fun load(src: String) = Unit

        override fun evaluateJs(
            script: String,
            onResult: (String?) -> Unit,
        ) = Unit

        override fun postMessageToPage(message: String) = Unit
    }
}
