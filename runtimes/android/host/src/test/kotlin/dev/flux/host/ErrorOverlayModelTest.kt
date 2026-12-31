package dev.flux.host

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * FLUX-028 — the on-device error overlay renders the message, the highlighted
 * `.flux` range and the dispatch stack for a [FluxError] with a known span.
 *
 * The `Composable` in the `:app` module is a thin renderer over
 * [ErrorOverlayModel], so the row's acceptance assertion ("inject a `FluxError`
 * with a known `Span`, assert the overlay renders the message + highlighted
 * range + non-empty stack") is pinned here on the plain JVM, exactly as the
 * issue prescribes. The iOS mirror (`FluxHost.FluxErrorOverlayModel`,
 * `runtimes/ios/Tests/ErrorOverlayTests.swift`) renders the same strings for
 * the same fixture, so the two hosts cannot drift apart.
 *
 * The fixture is the shape `FluxExecutor.vmFaultError` produces for a VM fault
 * in a handler whose wire `ClosureRef` carried a span and an ADR-0057 excerpt.
 */
class ErrorOverlayModelTest {
    private val vmFault =
        FluxError(
            kind = FluxErrorKind.VM,
            message = "TYPE_MISMATCH during handler #7 — at: Text(count)",
            span = SourceSpan(fileId = 3u, line = 12u, col = 5u),
            excerpt = FluxErrorExcerpt(path = "src/Counter.flux", line = 12u, col = 5u, snippet = "    Text(count)"),
            callSites = listOf("Counter.onClick @src/Counter.flux:12", "dispatch(handler #7)"),
        )

    @Test
    fun `renders the message, the highlighted range and the stack`() {
        val model = vmFault.toOverlayModel()

        assertEquals("TYPE_MISMATCH during handler #7 — at: Text(count)", model.message)
        // The server-computed excerpt wins over the bare span: it carries the
        // resolved path and a real line:col, not the wire byte offsets.
        assertEquals("src/Counter.flux:12:5", model.location)
        assertEquals("    Text(count)", model.snippet?.line)
        // Column 5 is 1-based, so the caret sits under its 4th character.
        assertEquals("    ^", model.snippet?.caret)
        assertTrue(model.callSites.isNotEmpty())
        assertEquals(listOf("Counter.onClick @src/Counter.flux:12", "dispatch(handler #7)"), model.callSites)
    }

    @Test
    fun `falls back to the bare span when the server shipped no excerpt`() {
        val model = vmFault.copy(excerpt = null).toOverlayModel()

        assertEquals("file 3:12:5", model.location)
        assertNull(model.snippet)
    }

    @Test
    fun `a fault without a span shows no location`() {
        val model = vmFault.copy(span = null, excerpt = null).toOverlayModel()

        assertNull(model.location)
        assertNull(model.snippet)
    }

    @Test
    fun `clamps the caret to the snippet when the column runs past the line`() {
        val beyond = FluxErrorExcerpt(path = "src/Counter.flux", line = 12u, col = 40u, snippet = "Text(count)")
        val model = vmFault.copy(excerpt = beyond).toOverlayModel()

        // Still a visible marker, parked under the line's last character (`)`).
        assertEquals("          ^", model.snippet?.caret)
    }

    @Test
    fun `a zero column renders the snippet without a caret`() {
        val unknown = FluxErrorExcerpt(path = "src/Counter.flux", line = 12u, col = 0u, snippet = "Text(count)")
        val model = vmFault.copy(excerpt = unknown).toOverlayModel()

        assertEquals("Text(count)", model.snippet?.line)
        assertNull(model.snippet?.caret)
    }

    @Test
    fun `titles the card by kind and marks compile faults fatal`() {
        assertEquals("Flux VM fault", vmFault.toOverlayModel().title)
        assertEquals("VmError", vmFault.toOverlayModel().kindLabel)
        assertFalse(vmFault.toOverlayModel().isFatal)

        for (kind in listOf(FluxErrorKind.COMPILE, FluxErrorKind.PARSE, FluxErrorKind.TYPE, FluxErrorKind.SERVER)) {
            val model = vmFault.copy(kind = kind).toOverlayModel()
            assertTrue(model.isFatal, "$kind must replace the tree")
            assertEquals("Flux compile error", model.title)
        }
    }
}
