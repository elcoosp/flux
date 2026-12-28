package dev.flux.app.native

import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.VmError
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH

/**
 * Cap 8 — Background (FLUX-088 slice 40): real `androidx.work.WorkManager`
 * scheduling behind the [NativeCapabilityHost] seam — enqueue a job that runs
 * while the app is closed, cancel it by id. The dispatch facade lives in
 * `AndroidNativeCapabilityHost.kt`.
 */

/**
 * Background method dispatch: `schedule` (method 1) enqueues a real WorkManager
 * job and returns the work request id; `cancel` (method 2) cancels by id.
 */
internal fun AndroidNativeCapabilityHost.background(
    methodId: UShort,
    args: FluxValue,
    resolve: (FluxValue) -> Unit,
) {
    when (methodId) {
        1u.toUShort() -> {
            // Background.schedule: enqueue a real WorkManager job. `args` carries the
            // task payload; the worker runs it in the background even when the app
            // is closed. Returns the work request id.
            val rec = args as? FluxValue.RecordVal ?: throw VmError(TYPE_MISMATCH, 0u)
            val payload = rec.fields.firstOrNull()?.value
            val text =
                when (payload) {
                    is FluxValue.StrVal -> resolver.resolve(payload.id)
                    is FluxValue.IntVal -> payload.value.toString()
                    is FluxValue.BoolVal -> payload.value.toString()
                    null -> ""
                    else -> throw VmError(TYPE_MISMATCH, 0u)
                }
            val workId = FluxBackgroundWorker.schedule(context, text)
            resolve(FluxValue.StrVal(resolver.intern(workId)))
        }
        2u.toUShort() -> {
            // Background.cancel: cancel a previously scheduled job by id.
            val rec = args as? FluxValue.RecordVal ?: throw VmError(TYPE_MISMATCH, 0u)
            val idVal = rec.fields.firstOrNull()?.value
            val workId =
                when (idVal) {
                    is FluxValue.StrVal -> resolver.resolve(idVal.id)
                    is FluxValue.IntVal -> idVal.value.toString()
                    else -> null
                }
            if (workId != null) FluxBackgroundWorker.cancel(context, workId)
            resolve(FluxValue.BoolVal(workId != null))
        }
        else -> throw VmError(TYPE_MISMATCH, 0u)
    }
}
