//  NotesModule.swift
//  FLUX-046 — the reference wrapper: a user-authored native-module capability
//  that wraps a REAL platform SDK and performs a REAL, observable side effect.
//
//  The wrapped SDK is the platform file-system API (Foundation `FileManager` /
//  `Data.write`): `Notes.add(note)` appends one JSONL record to
//  `<dir>/flux-notes.jsonl` on disk and `Notes.count()` reads the file back.
//  The bytes persist across process restarts and across module instances — a
//  test can write with one instance and verify with a freshly constructed one —
//  which is exactly the "registered + called on both hosts asserts the real
//  native side-effect" contract the row pins (unlike the framework
//  `NativeModule` dev body, which only records the request into a signal).
//
//  It is a USER capability, not a framework one: its wire ids are derived from
//  its names via `deriveCapabilityId`/`deriveMethodId` (the reserved
//  `[USER_CAP_BASE, USER_CAP_END)` band), it is advertised in the `Hello`
//  handshake by the host that registers it, and every dispatch still passes the
//  FLUX-049 permission gate (the band requires the explicit `.native` grant).
//
//  String capability arguments arrive INTERNED (a wire `StringId`): the host
//  string table is per-frame and the capability contract carries no resolver,
//  so the persisted record carries the id; the adapter layer (which DOES hold
//  the frame table) resolves it to text. The disk write itself is the real SDK
//  side effect.

import Foundation

/// The FLUX-046 reference wrapper over the platform file SDK.
public struct NotesModule: Sendable {
    /// The directory the notes file lives in. The app shell passes the real
    /// Documents directory; tests pass a unique temp directory.
    public let directory: URL

    /// The capability name the `.flux` declaration uses — the derivation input.
    public let name: String = "Notes"

    /// Creates the module over `directory` (created on first write).
    public init(directory: URL) {
        self.directory = directory
    }

    /// The notes file: one JSON object per line, appended on every `add`.
    private var fileURL: URL { directory.appendingPathComponent("flux-notes.jsonl") }

    /// The derived wire id (`deriveCapabilityId("Notes") == 0x1B6A`).
    public var capabilityId: UInt32 { deriveCapabilityId(name) }

    /// The derived wire id for `method` (`deriveMethodId("add") == 0x1274`).
    public func methodId(_ method: String) -> UInt16 { deriveMethodId(method) }

    /// `Notes.add(note: String) -> Bool` — the REAL side effect: an append to
    /// disk carrying the note's interned string id.
    @discardableResult
    public func add(_ noteId: UInt32) -> Bool {
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            let line = jsonLine(noteId)
            if FileManager.default.fileExists(atPath: fileURL.path) {
                let handle = try FileHandle(forWritingTo: fileURL)
                _ = try handle.seekToEnd()
                try handle.write(contentsOf: Data((line + "\n").utf8))
                try handle.close()
            } else {
                try Data((line + "\n").utf8).write(to: fileURL)
            }
            return true
        } catch {
            return false
        }
    }

    /// `Notes.count() -> Int` — the REAL read-back: the persisted record count.
    public func count() -> Int {
        guard let data = try? Data(contentsOf: fileURL),
              let text = String(data: data, encoding: .utf8) else { return 0 }
        return text.split(separator: "\n", omittingEmptySubsequences: true).count
    }

    /// The registered `(capId, methodId, impl)` entries for the host registry.
    public func registryEntries() -> [(UInt32, UInt16, CapabilityImpl)] {
        [
            (capabilityId, methodId("add"), { [self] _, _, argument, signals in
                let noteId: UInt32
                switch argument {
                case .record(let fields):
                    guard case let .str(id) = fields.first?.value else {
                        throw VmError.typeMismatch(offset: 0)
                    }
                    noteId = id
                case .str(let id):
                    noteId = id
                default:
                    throw VmError.typeMismatch(offset: 0)
                }
                let cell = signals.allocateCell()
                signals.write(cell, FluxValue.bool(add(noteId)))
                return cell
            }),
            (capabilityId, methodId("count"), { [self] _, _, _, signals in
                let cell = signals.allocateCell()
                signals.write(cell, FluxValue.int(Int64(count())))
                return cell
            }),
        ]
    }

    /// The `(name, version, features)` triple the Hello handshake advertises.
    public func advertised() -> (String, UInt32, [String]) {
        (name, capabilityId, ["add", "count"])
    }

    /// The JSONL record shape: one object per line, carrying the note's
    /// interned string id (ADR-0028 interning boundary — see `registryEntries`).
    private func jsonLine(_ noteId: UInt32) -> String { "{\"note_id\":\(noteId)}" }
}
