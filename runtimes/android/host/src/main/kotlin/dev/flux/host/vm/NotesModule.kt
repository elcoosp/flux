package dev.flux.host.vm

import java.io.File

/**
 * The FLUX-046 reference wrapper: a user-authored native-module capability
 * that wraps a REAL platform SDK and performs a REAL, observable side effect.
 *
 * The wrapped SDK is the platform file-system API (`java.io` /
 * `java.nio.file.Files`): `Notes.add(note)` appends one JSONL record to
 * `<dir>/flux-notes.jsonl` on disk and `Notes.count()` reads the file back.
 * The bytes persist across process restarts and across module instances — a
 * test can write with one instance and verify with a freshly constructed one
 * — which is exactly the "registered + called on both hosts asserts the real
 * native side-effect" contract the row pins (unlike the framework
 * `NativeModule` dev bodies, which only record the request into a signal).
 *
 * It is a USER capability, not a framework one: its wire ids are derived from
 * its names via [deriveCapabilityId]/[deriveMethodId] (the reserved
 * `[USER_CAP_BASE, USER_CAP_END)` band), it is advertised in the `Hello`
 * handshake by the host that registers it, and every dispatch still passes the
 * FLUX-049 permission gate (the band requires the explicit `.native` grant).
 *
 * @param dir the directory the notes file lives in. The app shell passes the
 *   real `context.filesDir`; tests pass a JUnit temp dir.
 */
public class NotesModule(
    private val dir: File,
) {
    /** The notes file: one JSON object per line, appended on every [add]. */
    private val file: File get() = File(dir, "flux-notes.jsonl")

    /** The capability name the `.flux` declaration uses — the derivation input. */
    public val name: String = "Notes"

    /** The derived wire id (`deriveCapabilityId("Notes") == 0x1B6A`). */
    public val capabilityId: UInt get() = deriveCapabilityId(name)

    /** The derived wire id for [method] (`deriveMethodId("add") == 0x1274`). */
    public fun methodId(method: String): UShort = deriveMethodId(method)

    /** `Notes.add(note: String) -> Bool` — the REAL side effect: an append to
     * disk carrying the note's interned string id. */
    public fun add(noteId: UInt): Boolean {
        dir.mkdirs()
        return try {
            file.appendText(jsonLine(noteId) + "\n", Charsets.UTF_8)
            true
        } catch (_: java.io.IOException) {
            false
        }
    }

    /** `Notes.count() -> Int` — the REAL read-back: the persisted record count. */
    public fun count(): Int = if (file.exists()) file.readLines().count { it.isNotBlank() } else 0

    /** The registered `(capId, methodId) -> impl` entries for the host registry. */
    public fun registryEntries(): List<Pair<CapabilityKey, CapabilityImpl>> =
        listOf(
            CapabilityKey(capabilityId, methodId("add")) to
                CapabilityImpl { args, signals ->
                    val noteId =
                        when (val a = args) {
                            is FluxValue.RecordVal -> (a.fields.firstOrNull()?.value as? FluxValue.StrVal)?.id
                            is FluxValue.StrVal -> a.id
                            else -> null
                        }
                    if (noteId == null) {
                        throw VmError(VmErrorKind.TYPE_MISMATCH, 0u)
                    }
                    // String capability arguments arrive INTERNED (a wire
                    // `StringId`, ADR-0028: the host string table is per-frame
                    // and the capability contract carries no resolver), so the
                    // persisted record carries the id; the adapter layer (which
                    // DOES hold the frame table) resolves it to text. The disk
                    // write itself is the real SDK side effect.
                    val cell = signals.allocateCell()
                    signals.write(cell, FluxValue.BoolVal(add(noteId)))
                    cell
                },
            CapabilityKey(capabilityId, methodId("count")) to
                CapabilityImpl { _args, signals ->
                    val cell = signals.allocateCell()
                    signals.write(cell, FluxValue.IntVal(count().toLong()))
                    cell
                },
        )

    /** The `(name, version, features)` triple the Hello handshake advertises. */
    public fun advertised(): Triple<String, UInt, List<String>> = Triple(name, capabilityId, listOf("add", "count"))

    /** The JSONL record shape: one object per line, carrying the note's
     * interned string id (ADR-0028 interning boundary — see [registryEntries]). */
    private fun jsonLine(noteId: UInt): String = "{\"note_id\":$noteId}"
}
