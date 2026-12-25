package dev.flux.host.vm

import dev.flux.host.testkit.IsaConformance
import dev.flux.host.vm.FluxValue.Field
import org.json.JSONObject
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * T-316.3 (audit P2.27): the shared JSON→record fixture
 * `tests/isa-vectors/json_object.json` is the cross-runtime contract for
 * `Http.getJson` / `postJson` response parsing.
 *
 * Contract: each member KEY maps to the canonical `prop_index_for_name(key)`
 * record index (Appendix C / AGENTS.md §3.2) and the member VALUE to the field
 * value, so a `.flux` handler's `GET_FIELD` — which compiles exactly that
 * canonical index (flux-ir/src/lower/bytecode.rs) — reads `resp.fieldName`
 * directly off a parsed response. Fixture fields are sorted ascending by
 * index, and this parser sorts the same way, so the record layout is
 * byte-identical with the iOS parser (`FluxValueJsonParser.swift`).
 */
class FluxValueJsonObjectFixtureTest {
    @Test
    fun `json object parses to a record keyed by canonical prop indices`() {
        val fixtureFile = IsaConformance.vectorDir().resolve("json_object.json")
        assertTrue(fixtureFile.isFile, "shared fixture must exist at tests/isa-vectors/json_object.json")
        val root = JSONObject(fixtureFile.readText())

        val expectedFields = root.getJSONArray("expected_fields").let { arr ->
            (0 until arr.length()).map { i ->
                val entry = arr.getJSONObject(i)
                val valueSpec = entry.getJSONObject("value")
                val fieldValue =
                    when (val ty = valueSpec.getString("type")) {
                        "Int" -> FluxValue.IntVal(valueSpec.getLong("value"))
                        "Str" -> FluxValue.StrVal(valueSpec.getLong("value").toUInt())
                        else -> throw IllegalStateException("fixture value type $ty not covered by this assertion")
                    }
                Field(entry.getInt("prop_index").toUShort(), fieldValue)
            }
        }

        val parsed = FluxValueJson.parse(root.getString("json_text"))
        assertEquals(
            FluxValue.RecordVal(expectedFields),
            parsed,
            "JSON members must key record fields by canonical prop_index_for_name, values by member value",
        )
    }
}
