package dev.flux.app.native

import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.VmError
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH
import java.io.File

/**
 * Cap 9 — FileSystem (FLUX-088 slice 40): read / write / delete under the
 * app's private files dir, behind the [NativeCapabilityHost] seam. The dispatch
 * facade lives in `AndroidNativeCapabilityHost.kt`.
 */

/**
 * FileSystem method dispatch: `readAsString` (1), `writeAsString` (2, atomic
 * write with parent-dir creation) and `delete` (3).
 */
internal fun AndroidNativeCapabilityHost.fileSystem(
    methodId: UShort,
    args: FluxValue,
    resolve: (FluxValue) -> Unit,
) {
    when (methodId) {
        1u.toUShort() -> {
            // readAsString: read a file under the app's private files dir.
            val path = pathOf(args) ?: throw VmError(TYPE_MISMATCH, 0u)
            val file = File(context.filesDir, path)
            if (!file.exists()) {
                resolve(FluxValue.NullVal)
                return
            }
            resolve(FluxValue.StrVal(resolver.intern(file.readText())))
        }
        2u.toUShort() -> {
            // writeAsString: atomically write a file under the app's private files dir.
            val rec = args as? FluxValue.RecordVal ?: throw VmError(TYPE_MISMATCH, 0u)
            val path =
                (rec.fields.firstOrNull()?.value as? FluxValue.StrVal)?.let { resolver.resolve(it.id) }
                    ?: throw VmError(TYPE_MISMATCH, 0u)
            val content = rec.fields.getOrNull(1)?.value
            val text =
                when (content) {
                    is FluxValue.StrVal -> resolver.resolve(content.id)
                    is FluxValue.IntVal -> content.value.toString()
                    is FluxValue.BoolVal -> content.value.toString()
                    else -> throw VmError(TYPE_MISMATCH, 0u)
                }
            val file = File(context.filesDir, path)
            file.parentFile?.mkdirs()
            file.writeText(text)
            resolve(FluxValue.StrVal(resolver.intern(text)))
        }
        3u.toUShort() -> {
            // delete: remove a file under the app's private files dir.
            val path = pathOf(args) ?: throw VmError(TYPE_MISMATCH, 0u)
            val file = File(context.filesDir, path)
            val removed = file.exists() && file.delete()
            resolve(FluxValue.BoolVal(removed))
        }
        else -> throw VmError(TYPE_MISMATCH, 0u)
    }
}
