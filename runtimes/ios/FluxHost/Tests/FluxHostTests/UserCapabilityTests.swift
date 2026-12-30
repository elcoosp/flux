//  UserCapabilityTests.swift
//  FLUX-046 — the Swift user-capability derivation + reference wrapper tests.
//
//  Mirrors the Kotlin `UserCapabilityIdsTest` / `UserCapabilityNotesModuleTest`
//  and the Rust oracle gate
//  (`crates/flux-vm-ref/tests/user_capability_dispatch.rs`): the derivation
//  must reproduce the compiler's `derive_capability_id`/`derive_method_id`
//  byte-for-byte (the same fixture vectors are pinned in all three layers —
//  if one drifts, all three fail together), and the reference wrapper must
//  perform the REAL file side effect the row pins.

import XCTest
@testable import FluxHost

final class UserCapabilityIdsTests: XCTestCase {
    func testDerivationMatchesCompilerFixtureVectors() {
        XCTAssertEqual(deriveCapabilityId("Notes"), 0x1B6A, "cap id for the Notes wrapper")
        XCTAssertEqual(deriveMethodId("add"), 0x1274, "method id for Notes.add")
    }

    func testDerivationIsDeterministicAndLandsInReservedBand() {
        XCTAssertEqual(deriveCapabilityId("Notes"), deriveCapabilityId("Notes"))
        XCTAssertEqual(deriveMethodId("add"), deriveMethodId("add"))
        let derived = (1 ... 64).map { deriveCapabilityId("module\($0)") }
        XCTAssertTrue(
            derived.allSatisfy { $0 >= USER_CAP_BASE && $0 < USER_CAP_END },
            "every derived id must land in [0x1000, 0x2000)"
        )
        XCTAssertFalse(derived.contains(1), "user ids never collide with framework id 1")
    }

    func testUserBandRequiresTheExplicitNativeGrant() {
        let notes = deriveCapabilityId("Notes")
        XCTAssertTrue(isUserCapabilityId(notes), "the derived id is a user-capability id")
        XCTAssertEqual(
            requiredPermission(capID: notes, methodID: deriveMethodId("add")),
            PermissionKind.nativeModule,
            "a user capability must gate on .native — the escape hatch never bypasses the gate"
        )
        XCTAssertNil(
            requiredPermission(capID: 0xDEAD_BEEF, methodID: 0),
            "ids outside both bands stay ungated-by-table (the VM faults them as denied)"
        )
    }
}

final class UserCapabilityNotesModuleTests: XCTestCase {
    /// A real temp directory; the notes file inside it is the side effect.
    private func tempDir() throws -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("flux-flux046-notes-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    func testAddWritesRealBytesThatAFreshInstanceReadsBack() throws {
        let dir = try tempDir()
        let writer = NotesModule(directory: dir)
        XCTAssertEqual(writer.count(), 0, "a fresh module starts empty")
        XCTAssertTrue(writer.add(0x1234), "Notes.add returns success on a real append")
        XCTAssertTrue(writer.add(0x5678))

        // The REAL side effect: the file exists on disk and carries the notes
        // (string capability args arrive interned — ADR-0028 — so the record
        // carries the wire string id the call actually transported).
        let file = dir.appendingPathComponent("flux-notes.jsonl")
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path))
        let data = try Data(contentsOf: file)
        XCTAssertGreaterThan(data.count, 0, "the append wrote real bytes")
        let raw = String(data: data, encoding: .utf8) ?? ""
        XCTAssertTrue(raw.contains("\"note_id\":4660"), "the record carries the note id: \(raw)")
        XCTAssertTrue(raw.contains("\"note_id\":22136"), "the second record carries its id: \(raw)")

        // A freshly constructed module (the persisted-data contract) reads them.
        let reader = NotesModule(directory: dir)
        XCTAssertEqual(reader.count(), 2, "count() reads the persisted records back")
    }

    func testRegistryEntriesResolveUnderTheDerivedUserBandIds() throws {
        let notes = NotesModule(directory: try tempDir())
        let registry = CapabilityRegistry(entries: notes.registryEntries())
        XCTAssertNotNil(
            registry.lookup(notes.capabilityId, notes.methodId("add")),
            "the wrapper registers `add` under deriveCapabilityId(\"Notes\")"
        )
        XCTAssertNotNil(
            registry.lookup(notes.capabilityId, notes.methodId("count")),
            "the wrapper registers `count` under its derived method id"
        )
    }

    func testAdvertisedTripleCarriesTheDerivedId() throws {
        let notes = NotesModule(directory: try tempDir())
        let (name, version, features) = notes.advertised()
        XCTAssertEqual(name, "Notes")
        XCTAssertEqual(version, notes.capabilityId)
        XCTAssertEqual(features, ["add", "count"])
    }

    func testHelloAdvertisementIncludesTheRegisteredUserModule() throws {
        let notes = NotesModule(directory: try tempDir())
        let bytes = HelloFrame.bytes(
            platform: "ios",
            device: "test",
            token: nil,
            userModules: [notes.advertised()]
        )

        // Parse the Hello frame just far enough to count caps and find the
        // user triple: magic(4) | version(1) | kind(1) | platform(len+bytes)
        // | device(len+bytes) | cap_count(u16 LE) | cap triples.
        var data = bytes
        func readU32() -> UInt32 {
            let v = data.prefix(4).reduce(0) { ($0 << 8) | UInt32($1) } // big shift, then swap
            _ = v
            let bytes4 = Array(data.prefix(4))
            data = data.dropFirst(4)
            return UInt32(bytes4[0])
                | (UInt32(bytes4[1]) << 8)
                | (UInt32(bytes4[2]) << 16)
                | (UInt32(bytes4[3]) << 24)
        }
        func readU8() -> UInt8 {
            let b = data.first ?? 0
            data = data.dropFirst()
            return b
        }
        func readU16() -> Int {
            let lo = Int(readU8())
            let hi = Int(readU8())
            return lo | (hi << 8)
        }
        func readString() -> String {
            let len = readU32()
            let bytes4 = Array(data.prefix(Int(len)))
            data = data.dropFirst(Int(len))
            return String(bytes: bytes4, encoding: .utf8) ?? ""
        }
        _ = readU32() // magic
        _ = readU8() // version
        _ = readU8() // kind
        _ = readString() // platform
        _ = readString() // device
        let capCount = readU16()
        XCTAssertGreaterThan(
            capCount, 15,
            "the framework table (15) plus the user module: \(capCount)"
        )

        var found = false
        for _ in 0 ..< capCount {
            let name = readString()
            let version = readU32()
            let featureCount = readU16()
            let features = (0 ..< featureCount).map { _ in readString() }
            if name == "Notes" {
                found = true
                XCTAssertEqual(version, notes.capabilityId, "the user module advertises its DERIVED id")
                XCTAssertEqual(features, ["add", "count"])
            }
        }
        XCTAssertTrue(found, "the Hello frame must advertise the registered user module")
    }
}
