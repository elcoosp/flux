package dev.flux.host.vm

import dev.flux.host.signal.SignalGraph
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

/**
 * FLUX-048 — the WebView (cap 12) bridge seam.
 *
 * All three WebView ops route through the injectable [NativeCapabilityHost]
 * exactly like the FLUX-045 concrete capabilities: the dev registry delegates,
 * [DevNativeCapabilityHost] echoes deterministically on the plain JVM, and the
 * app shell performs the real WKWebView / android.webkit calls. These tests pin
 * the routing + the headless echo contract (no emulator).
 */
class WebHostBridgeTest {
    /** Records every routed call and echoes the args back as the result cell. */
    private class RecordingNativeHost : NativeCapabilityHost {
        val calls = mutableListOf<Triple<UInt, UShort, FluxValue>>()

        override fun handles(
            capId: UInt,
            methodId: UShort,
        ): Boolean = capId == 12u

        override fun call(
            capId: UInt,
            methodId: UShort,
            args: FluxValue,
            signals: SignalStore,
        ): UInt {
            calls.add(Triple(capId, methodId, args))
            val id = signals.allocateCell()
            signals.write(id, args)
            return id
        }
    }

    /** A one-field record carrying a string id — the shape CALL_CAP args take. */
    private fun strRecord(id: UInt): FluxValue =
        FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(id))))

    @Test
    fun `webview evaluate routes through the injected native-capability seam`() {
        val host = RecordingNativeHost()
        val registry = CapabilityRegistry.makeDev(nativeHost = host)
        val signals = SignalGraph()
        val args = strRecord(77u)

        val cellId = registry.lookup(12u, 2u.toUShort())!!.call(args, signals)

        assertEquals(1, host.calls.size, "evaluate must reach the injected host exactly once")
        assertEquals(12u, host.calls[0].first, "routed cap id")
        assertEquals(2u.toUShort(), host.calls[0].second, "routed method id")
        assertEquals(args, host.calls[0].third, "the dispatched script must reach the host verbatim")
        assertEquals(args, signals.read(cellId), "the recording host's result cell echoes the args")
    }

    @Test
    fun `webview sendMessage routes through the injected native-capability seam`() {
        val host = RecordingNativeHost()
        val registry = CapabilityRegistry.makeDev(nativeHost = host)
        val signals = SignalGraph()
        val args = strRecord(78u)

        val cellId = registry.lookup(12u, 3u.toUShort())!!.call(args, signals)

        assertEquals(1, host.calls.size, "sendMessage must reach the injected host exactly once")
        assertEquals(3u.toUShort(), host.calls[0].second, "routed method id")
        assertEquals(args, signals.read(cellId), "the recording host's result cell echoes the args")
    }

    @Test
    fun `webview load routes through the injected native-capability seam`() {
        val host = RecordingNativeHost()
        val registry = CapabilityRegistry.makeDev(nativeHost = host)
        val signals = SignalGraph()
        val args = strRecord(79u)

        val cellId = registry.lookup(12u, 1u.toUShort())!!.call(args, signals)

        assertEquals(1u.toUShort(), host.calls[0].second, "routed method id")
        assertEquals(args, signals.read(cellId), "the recording host's result cell echoes the args")
    }

    @Test
    fun `dev echo for webview load keeps the signal-82 contract`() {
        val signals = SignalGraph()
        val args = strRecord(80u)

        val cellId = CapabilityRegistry.DEV.lookup(12u, 1u.toUShort())!!.call(args, signals)

        assertEquals(82u, cellId, "WebView.load dev echo returns the signal-82 cell id")
        assertEquals(
            FluxValue.StrVal(80u),
            signals.read(82u),
            "the requested src lands in signal 82 (headless load contract)",
        )
    }

    @Test
    fun `dev echo for webview evaluate surfaces the dispatched script`() {
        val signals = SignalGraph()

        val cellId = CapabilityRegistry.DEV.lookup(12u, 2u.toUShort())!!.call(strRecord(240u), signals)

        assertEquals(
            FluxValue.StrVal(240u),
            signals.read(cellId),
            "the headless echo resolves the cell with the exact dispatched script id",
        )
    }

    @Test
    fun `dev echo for webview sendMessage resolves posted`() {
        val signals = SignalGraph()

        val cellId = CapabilityRegistry.DEV.lookup(12u, 3u.toUShort())!!.call(strRecord(241u), signals)

        assertEquals(
            FluxValue.BoolVal(true),
            signals.read(cellId),
            "the headless echo resolves the cell with posted=true",
        )
    }

    @Test
    fun `dev echo rejects a webview evaluate without a string argument`() {
        val signals = SignalGraph()
        val noArgs = FluxValue.RecordVal(emptyList())

        val result =
            runCatching {
                CapabilityRegistry.DEV.lookup(12u, 2u.toUShort())!!.call(noArgs, signals)
            }

        val error = result.exceptionOrNull() as? VmError
        assertEquals(VmErrorKind.TYPE_MISMATCH, error?.kind, "a type-mismatched evaluate must raise the typed TYPE_MISMATCH VmError")
    }
}
