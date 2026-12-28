package dev.flux.app.native

import androidx.biometric.BiometricPrompt
import androidx.fragment.app.FragmentActivity
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.SignalStore
import dev.flux.host.vm.VmError
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH

/**
 * Cap 7 — Biometric (FLUX-088 slice 40): a genuine OS auth dialog via
 * `androidx.biometric.BiometricPrompt`, resolved asynchronously through the
 * ADR-0044 result-cell pattern (Pending cell → callback resolves). The dispatch
 * facade lives in `AndroidNativeCapabilityHost.kt`.
 */

/**
 * Biometric method dispatch: `authenticate` (method 1) shows the system prompt
 * and resolves the [cellId] result cell when the user completes it.
 */
internal fun AndroidNativeCapabilityHost.biometric(
    methodId: UShort,
    args: FluxValue,
    signals: SignalStore,
    cellId: UInt,
) {
    when (methodId) {
        1u.toUShort() -> {
            // Biometric.authenticate: a genuine OS auth dialog via BiometricPrompt.
            // Resolves the result cell asynchronously when the user completes it.
            val activity = currentActivity()
            if (activity == null) {
                // No foreground activity to host the prompt: degrade to a non-auth
                // result rather than a crash (ADR-0057).
                signals.write(cellId, FluxValue.BoolVal(false))
                return
            }
            signals.markPending(cellId)
            val promptInfo =
                BiometricPrompt.PromptInfo
                    .Builder()
                    .setTitle("Confirm it's you")
                    .setSubtitle("Authenticate to continue")
                    .setNegativeButtonText("Cancel")
                    .build()
            val prompt =
                BiometricPrompt(
                    activity,
                    mainExecutor,
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                            signals.resolveCell(cellId, FluxValue.BoolVal(true))
                        }

                        override fun onAuthenticationFailed() {
                            // A non-fatal failure (e.g. unrecognized fingerprint);
                            // the dialog stays up. We do not resolve here.
                        }

                        override fun onAuthenticationError(
                            errorCode: Int,
                            errString: CharSequence,
                        ) {
                            // User cancelled or a hard error: resolve definitively.
                            signals.resolveCell(cellId, FluxValue.BoolVal(false))
                        }
                    },
                )
            prompt.authenticate(promptInfo)
        }
        else -> throw VmError(TYPE_MISMATCH, 0u)
    }
}
