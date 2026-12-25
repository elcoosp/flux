package dev.flux.host.vm

import dev.flux.host.vm.FluxValue.BoolVal
import dev.flux.host.vm.FluxValue.Field
import dev.flux.host.vm.FluxValue.FloatVal
import dev.flux.host.vm.FluxValue.IntVal
import dev.flux.host.vm.FluxValue.ListVal
import dev.flux.host.vm.FluxValue.NullVal
import dev.flux.host.vm.FluxValue.RecordVal
import dev.flux.host.vm.FluxValue.StrVal
import dev.flux.ui.PropsIndex
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONException

/**
 * JSON → [FluxValue] parser (FLUX-047 `Http.getJson` / `postJson` response
 * parsing), built on the `org.json` library (runs on the plain JVM, so the
 * `:host` suite stays Android-free).
 *
 * Mapping (mirrors the iOS `JSONSerialization`-backed parser):
 * - JSON object  → [RecordVal] whose field indices are the canonical
 *   `prop_index_for_name(key)` of each member KEY (Appendix C / AGENTS.md §3.2),
 *   the same index a compiled `GET_FIELD` reads by — so a `.flux` handler reads
 *   `resp.fieldName` off an `Http.getJson` response without a re-keying step.
 *   Fields are sorted ascending by index so the record layout is deterministic
 *   and byte-identical with the iOS parser (org.json preserves document order,
 *   Foundation's `JSONSerialization` does not).
 * - JSON array   → [ListVal].
 * - string       → [StrVal] carrying the *interned* id (use the executor's
 *   `StringResolver.intern` so the id matches the live wire string table). A
 *   bare fallback FNV-1a interner is supplied for test/dev paths without a
 *   resolver.
 * - number       → [IntVal] when integral, otherwise [FloatVal].
 * - boolean      → [BoolVal].
 * - null         → [NullVal].
 *
 * A parse failure yields [NullVal] — a network fault must never crash the host;
 * the `.flux` handler can branch on the null.
 */
public object FluxValueJson {
    /** FNV-1a-32 interim interner for dev/test paths without a live resolver. */
    private fun fnv1a(text: String): UInt {
        var hash: UInt = 0x811c9dc5u
        for (b in text.encodeToByteArray()) {
            hash = (hash xor b.toUInt()) * 0x01000193u
        }
        return hash and 0x0FFFFFFFu
    }

    /**
     * Parses [text] as JSON, returning a [FluxValue]; [NullVal] on any error.
     * - [intern] maps a string to an interned [UInt] id for [StrVal] leaves;
     *   default is a local FNV-1a interner (sufficient for equality checks in
     *   tests and dev rendering where the id need not match the wire table).
     */
    public fun parse(text: String, intern: (String) -> UInt = ::fnv1a): FluxValue =
        try {
            parseValue(JSONObject(text), intern)
        } catch (e: JSONException) {
            // `text` may be a bare array/value; retry as an array, then scalar.
            try {
                parseValue(JSONArray(text), intern)
            } catch (_: JSONException) {
                NullVal
            }
        }

    private fun parseValue(any: Any?, intern: (String) -> UInt): FluxValue =
        when (any) {
            null -> NullVal
            is JSONObject -> {
                val fields = mutableListOf<Field>()
                val keys = any.keys()
                while (keys.hasNext()) {
                    val key = keys.next()
                    // Audit P2.27: the member KEY supplies the canonical record
                    // index (`prop_index_for_name`, Appendix C) and the member
                    // VALUE the field value. GET_FIELD compiles exactly this
                    // index (flux-ir/src/lower/bytecode.rs), so a positional or
                    // document-order index made `resp.a` reads miss the field.
                    fields.add(Field(PropsIndex.propIndexForName(key), parseValue(any.get(key), intern)))
                }
                fields.sortBy { it.index }
                RecordVal(fields)
            }
            is JSONArray -> {
                val items = ArrayList<FluxValue>(any.length())
                for (i in 0 until any.length()) items.add(parseValue(any.get(i), intern))
                ListVal(items)
            }
            is String -> StrVal(intern(any))
            is Boolean -> BoolVal(any)
            is Int -> IntVal(any.toLong())
            is Long -> IntVal(any)
            is Double -> FloatVal(any)
            is Float -> FloatVal(any.toDouble())
            else -> NullVal
        }
}
