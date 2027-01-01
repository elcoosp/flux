package dev.flux.app

import android.app.Application
import android.content.pm.ApplicationInfo

/** Application singleton for the Flux host (FLUX-035). */
class FluxApp : Application() {
    override fun onCreate() {
        super.onCreate()
        // FLUX-035: release-only crash reporting. The debug/release split rides
        // ApplicationInfo.FLAG_DEBUGGABLE — the runtime equivalent of
        // BuildConfig.DEBUG (AGP 8+ does not generate BuildConfig with the
        // frozen manifest's buildFeatures.buildConfig=false) — resolved by the
        // shell and enforced inside CrashReporter.install(), mirroring the iOS
        // reporter's #if !DEBUG gate so dev telemetry (ADR-0040) and release
        // crash reporting never mix.
        CrashReporter.install(isReleaseBuild = isReleaseBuild())
    }

    /** A debuggable build is a dev build: no release-path crash reporting. */
    private fun isReleaseBuild(): Boolean =
        (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) == 0
}
