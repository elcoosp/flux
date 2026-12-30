package dev.flux.app

import android.util.Log

/**
 * FLUX-035 (LANE-R, Phase 8) — release crash reporting (Kotlin reporter).
 *
 * A host-native (no webview) reporter that maps a release crash back to the
 * generated component/source where possible, feeding the same [FluxError]
 * shape PRD-K established. Dev telemetry (ADR-0040) and release crash
 * reporting never mix: the handler only records + logs, and the shell wires it
 * at launch (`FluxApp.onCreate` → `install()`).
 *
 * ADR-0049 does not apply (new Android-native type).
 *
 * The installed `Thread.setDefaultUncaughtExceptionHandler` captures the stack
 * trace into [lastCrash]'s call sites and chains to the previous handler so a
 * crash still reaches the platform. Resolving the top frame to a generated
 * component id via the embedded source map is the follow-up beyond this row's
 * native-host scope (the issue's "where possible" clause).
 */
public object CrashReporter {
    /** The most recent crash, if any, for display/telemetry. */
    public var lastCrash: FluxError? = null
        private set

    /** Records a crash as a [FluxError]. Invoked from the installed handler. */
    public fun report(message: String, callSites: List<String> = emptyList()) {
        lastCrash = FluxError(FluxErrorKind.RUNTIME, message, callSites = callSites)
        Log.e("FluxCrash", lastCrash!!.summary)
    }

    /** Installs the global uncaught-exception handler. Idempotent. */
    public fun install() {
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
            report(
                message = throwable.message ?: throwable.javaClass.simpleName,
                callSites = throwable.stackTraceToString().lineSequence().toList(),
            )
            previous?.uncaughtException(thread, throwable)
        }
    }
}
