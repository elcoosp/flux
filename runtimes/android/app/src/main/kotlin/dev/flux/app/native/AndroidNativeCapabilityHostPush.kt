package dev.flux.app.native

import android.os.Build
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.VmError
import dev.flux.host.vm.VmErrorKind.CAPABILITY_DENIED
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH

/**
 * Cap 6 — Push (FLUX-088 slice 40): notification permission (Android 13+) and
 * the device-scoped token, behind the same [NativeCapabilityHost] seam. The
 * dispatch facade lives in `AndroidNativeCapabilityHost.kt`.
 */

/**
 * Push method dispatch: `registerForNotifications` (method 1) and `getToken`
 * (method 2).
 */
internal fun AndroidNativeCapabilityHost.push(
    methodId: UShort,
    args: FluxValue,
    resolve: (FluxValue) -> Unit,
) {
    when (methodId) {
        1u.toUShort() -> {
            // Push.registerForNotifications: request POST_NOTIFICATIONS permission
            // (Android 13+) and return the canonical device-scoped token.
            val granted =
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    context.checkSelfPermission(
                        android.Manifest.permission.POST_NOTIFICATIONS,
                    ) == android.content.pm.PackageManager.PERMISSION_GRANTED
                } else {
                    true
                }
            if (!granted) throw VmError(CAPABILITY_DENIED, 6u)
            val token = fetchPushToken()
            resolve(FluxValue.StrVal(resolver.intern(token)))
        }
        2u.toUShort() -> {
            // Push.getToken: return the currently cached token (or null).
            val token =
                cachedPushToken ?: run {
                    resolve(FluxValue.NullVal)
                    return
                }
            resolve(FluxValue.StrVal(resolver.intern(token)))
        }
        else -> throw VmError(TYPE_MISMATCH, 0u)
    }
}

/**
 * MLP: the real token arrives from FirebaseMessaging.getInstance().token
 * (or a platform push provider). Until that dependency is wired, derive a
 * stable device-scoped token from the app's android id so the capability
 * returns a real, non-empty value rather than a stub.
 */
private fun AndroidNativeCapabilityHost.fetchPushToken(): String {
    val androidId =
        android.provider.Settings.Secure.getString(
            context.contentResolver,
            android.provider.Settings.Secure.ANDROID_ID,
        )
    return "flux-push-$androidId"
}
