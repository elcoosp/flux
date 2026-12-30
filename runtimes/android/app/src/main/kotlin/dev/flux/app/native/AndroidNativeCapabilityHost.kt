package dev.flux.app.native

import android.content.Context
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.NativeCapabilityHost
import dev.flux.host.vm.SignalStore
import dev.flux.host.vm.StringResolver
import dev.flux.host.vm.TableStringResolver
import dev.flux.host.vm.VmError
import dev.flux.host.vm.VmErrorKind.CAPABILITY_DENIED
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import androidx.fragment.app.FragmentActivity

/**
 * The real device-OS implementation of [NativeCapabilityHost] (FLUX-045). Unlike
 * the headless [dev.flux.host.vm.DevNativeCapabilityHost], this class holds the
 * genuine Android framework calls behind the same capability seam, so the six
 * concrete capabilities (Push / Biometric / Background / FileSystem / DeepLink /
 * Sensors, ids 6..=11) perform actual device work when dispatched from the
 * running app.
 *
 * It MUST live in `runtimes/android/app` (not the pure-JVM `:host` module) because
 * it imports `androidx.*` — the `:host` unit tests run without an emulator and are
 * forbidden from touching the framework (AGENTS.md §3.5 / FLUX-045 scope).
 *
 * Real OS surfaces used here (user-exempted androidx additions, 2026-08-30):
 * - Biometric: `androidx.biometric.BiometricPrompt` (a genuine OS auth dialog).
 * - Background: `androidx.work.WorkManager` (modern, battery-friendly scheduler).
 *
 * Biometric is asynchronous (user-interactive), so it follows the ADR-0044
 * result-cell pattern: [call] allocates a Pending cell, returns its id, and the
 * prompt's callback later resolves it via [SignalStore.resolveCell].
 *
 * Split into single-responsibility modules (FLUX-088 slice 40): this file is
 * the dispatch facade — the class state ([context], [mainExecutor], [resolver],
 * [cachedPushToken]), the [NativeCapabilityHost] entry points and the two
 * shared helpers — while each capability family lives in its own
 * `AndroidNativeCapabilityHost{Push,Biometric,Background,Files,System}.kt`
 * extension module.
 *
 * @property context the host activity/application context used for framework calls.
 * @property mainExecutor the executor BiometricPrompt uses for its callbacks.
 */
public class AndroidNativeCapabilityHost(
    internal val context: Context,
    internal val mainExecutor: Executor = Executors.newSingleThreadExecutor(),
) : NativeCapabilityHost {
    internal val resolver: StringResolver = TableStringResolver(emptyMap())

    /** The currently cached push token (cap 6), or null before the first fetch. */
    internal var cachedPushToken: String? = null

    /** Resolves an interned capability-argument string id to text. The app
     * shell wires this to the executor's live frame table after construction
     * (see [FluxSession]); when unwired (headless builds) string-taking
     * capability bodies degrade to a typed denial rather than guessing text. */
    public var argTextResolver: ((UInt) -> String?)? = null

    override fun handles(
        capId: UInt,
        methodId: UShort,
    ): Boolean = capId in 6u..11u ||
        // FLUX-048: all three WebView ops perform real android.webkit work
        // against the live webview mounted by the renderer (WebHostViews).
        (capId == 12u && methodId >= 1u.toUShort() && methodId <= 3u.toUShort())

    override fun call(
        capId: UInt,
        methodId: UShort,
        args: FluxValue,
        signals: SignalStore,
    ): UInt {
        // Allocate a result cell; per-cap methods either write it synchronously
        // (resolve()) or, for async caps like Biometric, mark it Pending and let a
        // callback resolve it later (ADR-0044). A denied permission yields a typed
        // [VmError] (CAPABILITY_DENIED, ADR-0057); any other framework failure is
        // surfaced as a typed denial rather than an unchecked exception into the VM.
        val id = signals.allocateCell()
        val resolve: (FluxValue) -> Unit = { signals.write(id, it) }
        try {
            when (capId) {
                6u -> push(methodId, args, resolve)
                7u -> biometric(methodId, args, signals, id)
                8u -> background(methodId, args, resolve)
                9u -> fileSystem(methodId, args, resolve)
                10u -> deepLink(methodId, args, resolve)
                11u -> sensors(methodId, args, resolve)
                12u -> web(methodId, args, signals, id)
                else -> throw VmError(TYPE_MISMATCH, 0u)
            }
        } catch (e: VmError) {
            throw e
        } catch (_: Exception) {
            throw VmError(CAPABILITY_DENIED, capId)
        }
        return id
    }

    /** Reads the interned path/url string from a record argument field 0. */
    internal fun pathOf(args: FluxValue): String? {
        val rec = args as? FluxValue.RecordVal ?: return null
        val v = rec.fields.firstOrNull()?.value ?: return null
        return if (v is FluxValue.StrVal) resolver.resolve(v.id) else null
    }

    /** Resolves the current foreground activity, or null if none is available. */
    internal fun currentActivity(): FragmentActivity? = ActivityTracker.current() as? FragmentActivity
}
