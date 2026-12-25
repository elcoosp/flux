//  FluxValueJsonObjectFixtureTests.swift
//  T-316.3 (audit P2.27): the shared JSON→record fixture
//  `tests/isa-vectors/json_object.json` is the cross-runtime contract for
//  `Http.getJson` response parsing.
//
//  Contract: each member KEY maps to the canonical `prop_index_for_name(key)`
//  record index (Appendix C / AGENTS.md §3.2) and the member VALUE to the
//  field value, so a `.flux` handler's `GET_FIELD` — which compiles exactly
//  that canonical index — reads `resp.fieldName` directly off a parsed
//  response. Fixture fields are sorted ascending by index, and this parser
//  sorts the same way, so the record layout is deterministic despite
//  Foundation's unordered dictionaries and byte-identical with the Kotlin
//  parser (`FluxValueJson.kt`).

import XCTest

@testable import FluxHost

final class FluxValueJsonObjectFixtureTests: XCTestCase {
    /// Locates `tests/isa-vectors/` the same way `ISAConformanceTests` does:
    /// explicit `FLUX_ISA_VECTORS` override, then `SRCROOT`, then walking up
    /// from the test bundle.
    private func fixtureDirectory() throws -> URL {
        let env = ProcessInfo.processInfo.environment
        var seeds: [String] = []
        if let override = env["FLUX_ISA_VECTORS"] { seeds.append(override) }
        if let srcroot = env["SRCROOT"] { seeds.append(srcroot) }
        seeds.append(Bundle(for: FluxValueJsonObjectFixtureTests.self).bundleURL.path)

        for seed in seeds {
            var dir = URL(fileURLWithPath: seed)
            for _ in 0..<7 {
                let candidate = dir.appendingPathComponent("tests/isa-vectors")
                if FileManager.default.fileExists(atPath: candidate.path) {
                    return candidate
                }
                dir = dir.deletingLastPathComponent()
            }
        }
        throw XCTSkip("tests/isa-vectors not found; set FLUX_ISA_VECTORS to the directory")
    }

    func testJsonObjectParsesToCanonicalPropIndexRecord() throws {
        let fixtureURL = try fixtureDirectory().appendingPathComponent("json_object.json")
        let data = try Data(contentsOf: fixtureURL)
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        let jsonText = try XCTUnwrap(root["json_text"] as? String)
        let entries = try XCTUnwrap(root["expected_fields"] as? [[String: Any]])

        var expectedFields: [(UInt16, FluxValue)] = []
        expectedFields.reserveCapacity(entries.count)
        for entry in entries {
            let index = try XCTUnwrap(entry["prop_index"] as? NSNumber).uint16Value
            let valueSpec = try XCTUnwrap(entry["value"] as? [String: Any])
            let value: FluxValue
            switch valueSpec["type"] as? String {
            case "Int":
                value = .int(try XCTUnwrap(valueSpec["value"] as? NSNumber).int64Value)
            case "Str":
                value = .str(try XCTUnwrap(valueSpec["value"] as? NSNumber).uint32Value)
            default:
                XCTFail("fixture value type \(valueSpec["type"] as? String ?? "?") not covered by this assertion")
                value = .null
            }
            expectedFields.append((index, value))
        }

        let parsed = FluxValueJsonParser.parse(jsonText)
        XCTAssertEqual(
            FluxValue.record(expectedFields),
            parsed,
            "JSON members must key record fields by canonical prop_index_for_name, values by member value"
        )
    }
}
