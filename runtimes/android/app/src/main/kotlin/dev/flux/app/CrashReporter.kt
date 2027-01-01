package dev.flux.app

import android.util.Log

/**
 * FLUX-035 (LANE-R, Phase 8) — release crash reporting (Kotlin reporter).
 *
 * A host-native (no webview) reporter that maps a release crash back to the
 * generated component/source where possible, feeding the same [FluxError]
 * shape PRD-K established. RELEASE-ONLY: the shell resolves the build's debug
 * state (`BuildConfig.DEBUG`'s runtime equivalent —
 * [android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE], since AGP no longer
 * generates BuildConfig with the frozen manifest's
 * `buildFeatures.buildConfig = false`) and passes it to [install]; a
 * debuggable build refuses, so dev telemetry (ADR-0040) and release crash
 * reporting never mix — the runtime mirror of the iOS reporter's `#if !DEBUG`
 * gate.
 *
 * ADR-0049 does not apply (new Android-native type).
 *
 * The installed `Thread.setDefaultUncaughtExceptionHandler` captures the stack
 * trace into [lastCrash]'s call sites and chains to the previous handler so a
 * crash still reaches the platform; the crash log rides the injected [install]
 * `log` sink (default: logcat, injected so plain-JVM tests observe the report
 * without touching the Android stubs). Resolving the top frame to a generated
 * component id via the embedded source map is the follow-up beyond this row's
 * native-host scope (the issue's "where possible" clause). The shape and the
 * launch wiring are the shipped contract.
 */
public object CrashReporter {
    /** The tag the crash log rides under (release logcat only). */
    private const val CRASH_LOG_TAG = "FluxCrash"

    /** The most recent crash, if any, for display/telemetry. */
    public var lastCrash: FluxError? = null
        private set

    /**
     * Whether the global uncaught-exception handler is wired in this process.
     *
     * The launch-wiring seam (FLUX-035): `FluxApp.onCreate` sets this by
     * calling [install] before any runtime work starts, so a test can assert
     * the registration actually happened rather than trusting the call site's
     * presence.
     */
    public var isInstalled: Boolean = false
        private set

    /** The handler [install] replaced, restored by [uninstall]. */
    private var replacedHandler: Thread.UncaughtExceptionHandler? = null

    /** Records a crash as a [FluxError]. Invoked from the installed handler. */
    public fun report(
        message: String,
        callSites: List<String> = emptyList(),
    ) {
        lastCrash = FluxError(FluxErrorKind.RUNTIME, message, callSites = callSites)
    }

    /**
     * Installs the global uncaught-exception handler for a release build.
     *
     * The shell resolves the debug/release split (`FluxApp.onCreate` reads
     * `ApplicationInfo.FLAG_DEBUGGABLE`) and passes it as [isReleaseBuild]; a
     * debuggable build refuses, keeping dev telemetry (ADR-0040) separate from
     * release crash reporting. The crash log rides [log] (default: logcat).
     * Chains to the handler present before installation so the crash still
     * reaches the platform. Idempotent; safe to call once at launch.
     */
    public fun install(
        isReleaseBuild: Boolean,
        log: (tag: String, message: String) -> Unit = ::logToLogcat,
    ) {
        if (!isReleaseBuild || isInstalled) return
        replacedHandler = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
            report(
                message = throwable.message ?: throwable.javaClass.simpleName,
                callSites = throwable.stackTraceToString().lineSequence().toList(),
            )
            // The report was set one line above; a null here would be a
            // broken invariant, not a handled case.
            log(CRASH_LOG_TAG, checkNotNull(lastCrash).summary)
            replacedHandler?.uncaughtException(thread, throwable)
        }
        isInstalled = true
    }

    /** Removes the handler installed by [install], restoring the replaced one. */
    public fun uninstall() {
        if (!isInstalled) return
        Thread.setDefaultUncaughtExceptionHandler(replacedHandler)
        replacedHandler = null
        isInstalled = false
    }

    /** The platform sink: release crash summaries go to logcat (error level). */
    private fun logToLogcat(
        tag: String,
        message: String,
    ) {
        Log.e(tag, message)
    }
}
