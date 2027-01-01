package dev.flux.app

import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import java.lang.Thread

/**
 * FLUX-035 — the Android release crash reporter's split, wiring, and forced-crash
 * behavior, on the plain JVM (AGENTS.md §1.1): the reporter's debug/release split
 * is a resolved flag (`isReleaseBuild`), so the whole contract is testable without
 * Android framework stubs.
 *
 * The row's acceptance criterion (docs/issues/FLUX-035-release-crash-reporting.md,
 * Testing Decisions): "A forced release-path crash (test build) produces a report
 * carrying the component id / source reference." This suite forces the crash
 * through the real installed `Thread.setDefaultUncaughtExceptionHandler` handler
 * and asserts the recorded `FluxError` — the Android mirror of the iOS
 * `CrashReporterReleaseTests.swift` release-path suite — plus the split decision
 * ("no dev telemetry leak"): a debuggable build must refuse the install entirely.
 */
class CrashReporterReleaseTest {
    /** Records the crash log the handler emits (the injected Log.e sink). */
    private val logCalls = mutableListOf<Pair<String, String>>()

    /** The crash the previous handler received, for the chaining assertion. */
    private var chained: Throwable? = null

    /** How many times the previous handler fired, for the idempotence assertion. */
    private var chainCalls = 0

    /** A recording stand-in for whatever handler preceded [CrashReporter]. */
    private val chainEnd: Thread.UncaughtExceptionHandler =
        object : Thread.UncaughtExceptionHandler {
            override fun uncaughtException(
                thread: Thread,
                throwable: Throwable,
            ) {
                chainCalls += 1
                chained = throwable
            }
        }

    @BeforeEach
    fun isolateJvmHandler() {
        CrashReporter.uninstall()
        Thread.setDefaultUncaughtExceptionHandler(null)
        logCalls.clear()
        chained = null
        chainCalls = 0
    }

    @AfterEach
    fun restoreJvmHandler() {
        CrashReporter.uninstall()
        Thread.setDefaultUncaughtExceptionHandler(null)
    }

    private fun recordLog(
        tag: String,
        message: String,
    ) {
        logCalls += tag to message
    }

    /** Forces the throwable through whatever handler is currently installed. */
    private fun forceCrash(throwable: Throwable) {
        val handler = checkNotNull(Thread.getDefaultUncaughtExceptionHandler())
        handler.uncaughtException(Thread.currentThread(), throwable)
    }

    @Test
    fun `a release build wires the real global uncaught-exception handler`() {
        Thread.setDefaultUncaughtExceptionHandler(chainEnd)

        CrashReporter.install(isReleaseBuild = true, log = ::recordLog)

        assertTrue(
            CrashReporter.isInstalled,
            "install must set the launch-wiring seam (the isInstalled analogue of the iOS reporter)",
        )
        assertTrue(
            Thread.getDefaultUncaughtExceptionHandler() !== chainEnd,
            "install must replace the previous default handler while wired",
        )
    }

    @Test
    fun `a forced release-path crash records a FluxError carrying the source references`() {
        // FLUX-035 Testing Decisions: "A forced release-path crash (test build)
        // produces a report carrying the component id / source reference."
        Thread.setDefaultUncaughtExceptionHandler(chainEnd)
        CrashReporter.install(isReleaseBuild = true, log = ::recordLog)
        val crash = RuntimeException("counter render fault")

        forceCrash(crash)

        val report = checkNotNull(CrashReporter.lastCrash)
        assertEquals(FluxErrorKind.RUNTIME, report.kind, "a release crash is a runtime-kind FluxError")
        assertEquals("counter render fault", report.message, "the report carries the crash message")
        assertTrue(
            report.callSites.any { it.contains("CrashReporterReleaseTest") },
            "the stack trace must ride along as the source references",
        )
        assertNull(report.span, "a raw release crash has no wire span")
        assertNull(report.excerpt, "a raw release crash has no server excerpt")
        assertSame(crash, chained, "the previous handler must still receive the crash (chained)")
    }

    @Test
    fun `the crash log rides the injected sink`() {
        Thread.setDefaultUncaughtExceptionHandler(chainEnd)
        CrashReporter.install(isReleaseBuild = true, log = ::recordLog)

        forceCrash(RuntimeException("counter render fault"))

        assertEquals(
            listOf("FluxCrash" to "RuntimeError: counter render fault"),
            logCalls,
            "the handler logs the FluxError summary under the crash tag via the injected sink",
        )
    }

    @Test
    fun `a debuggable build refuses the install so dev telemetry never mixes`() {
        Thread.setDefaultUncaughtExceptionHandler(chainEnd)
        // `lastCrash` is process-global singleton state that a previous test's
        // release-path report may legitimately still hold; the split assertion
        // is that THIS debug crash does not change it (identity, not nullity).
        val before = CrashReporter.lastCrash

        CrashReporter.install(isReleaseBuild = false, log = ::recordLog)

        assertFalse(CrashReporter.isInstalled, "the debug guard must refuse the install")
        assertSame(
            chainEnd,
            Thread.getDefaultUncaughtExceptionHandler(),
            "the JVM default handler must be untouched in a debuggable build",
        )

        forceCrash(RuntimeException("debug crash must not be recorded"))

        assertSame(
            before,
            CrashReporter.lastCrash,
            "no release report may be recorded in a debuggable build (the ADR-0040 split)",
        )
        assertTrue(logCalls.isEmpty(), "no crash log may fire in a debuggable build")
    }

    @Test
    fun `install is idempotent so a second call cannot double-chain`() {
        Thread.setDefaultUncaughtExceptionHandler(chainEnd)
        CrashReporter.install(isReleaseBuild = true, log = ::recordLog)

        CrashReporter.install(isReleaseBuild = true, log = ::recordLog)
        forceCrash(RuntimeException("once"))

        assertEquals(1, chainCalls, "the previous handler must chain exactly once per crash")
    }

    @Test
    fun `uninstall restores the handler the reporter replaced`() {
        Thread.setDefaultUncaughtExceptionHandler(chainEnd)
        CrashReporter.install(isReleaseBuild = true, log = ::recordLog)

        CrashReporter.uninstall()

        assertFalse(CrashReporter.isInstalled, "uninstall clears the wiring seam")
        assertSame(
            chainEnd,
            Thread.getDefaultUncaughtExceptionHandler(),
            "the handler replaced at install time must be restored",
        )
    }

    @Test
    fun `a throwable without a message falls back to its class name`() {
        Thread.setDefaultUncaughtExceptionHandler(chainEnd)
        CrashReporter.install(isReleaseBuild = true, log = ::recordLog)

        forceCrash(RuntimeException())

        assertEquals(
            "RuntimeException",
            checkNotNull(CrashReporter.lastCrash).message,
            "a message-less crash reports the simple class name instead of null",
        )
    }
}
