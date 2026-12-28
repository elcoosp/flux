//  IOSNativeCapabilityHostFiles.swift
//  Cap 9 — FileSystem for the iOS capability host (FLUX-088 slice 45):
//  read / write / delete under the app's Documents directory, with the write
//  payload coercion factored into its own helper so every function stays ≤40
//  lines (AGENTS.md §1.2). The dispatch facade lives in
//  `IOSNativeCapabilityHost.swift`.

import Foundation
import FluxHost

extension IOSNativeCapabilityHost {
    /// Atomic write of the record's `data` payload to the `path` field's
    /// document-relative url; the well-known file-system signal carries the
    /// written content id (Audit H6: the real payload, not a DEBUG
    /// description).
    func fileSystemWrite(_ argument: FluxValue, _ signals: inout SignalStore) throws -> FluxValue {
        guard case let .record(fields) = argument, fields.count >= 2 else {
            throw VmError.typeMismatch(offset: 0)
        }
        let pathIdx = propIndexForName("path")
        let dataIdx = propIndexForName("data")
        guard let pathField = fields.first(where: { $0.propIndex == pathIdx }),
              let dataField = fields.first(where: { $0.propIndex == dataIdx }) else {
            throw VmError.typeMismatch(offset: 0)
        }
        guard case let .str(pathId) = pathField.value,
              let path = resolve(pathId) else {
            throw VmError.typeMismatch(offset: 0)
        }
        let data = try coerceDataPayload(dataField.value)
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent(path)
        do {
            try data.write(to: url, atomically: true, encoding: .utf8)
            // Well-known file-system signal 900_000 + pathId carries the written content.
            let sig = fileSignalID(pathId)
            signals.write(sig, .str(pathId))
            return .bool(true)
        } catch {
            return .bool(false)
        }
    }

    /// Reads the `path` field's document-relative file as UTF-8 text, interning
    /// the content; an unreadable file resolves to the empty string.
    func fileSystemRead(_ argument: FluxValue, _ signals: inout SignalStore) throws -> FluxValue {
        guard case let .record(fields) = argument, !fields.isEmpty else {
            throw VmError.typeMismatch(offset: 0)
        }
        let pathIdx = propIndexForName("path")
        guard let pathField = fields.first(where: { $0.propIndex == pathIdx }),
              case let .str(pathId) = pathField.value,
              let path = resolve(pathId) else {
            throw VmError.typeMismatch(offset: 0)
        }
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent(path)
        guard let content = try? String(contentsOf: url, encoding: .utf8) else {
            return .str(intern(""))
        }
        let contentId = intern(content)
        return .str(contentId)
    }

    /// Deletes the `path` field's document-relative file.
    func fileSystemDelete(_ argument: FluxValue, _ signals: inout SignalStore) throws -> FluxValue {
        guard case let .record(fields) = argument, !fields.isEmpty else {
            throw VmError.typeMismatch(offset: 0)
        }
        let pathIdx = propIndexForName("path")
        guard let pathField = fields.first(where: { $0.propIndex == pathIdx }),
              case let .str(pathId) = pathField.value,
              let path = resolve(pathId) else {
            throw VmError.typeMismatch(offset: 0)
        }
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent(path)
        do {
            try FileManager.default.removeItem(at: url)
            return .bool(true)
        } catch {
            return .bool(false)
        }
    }

    /// Audit H6: the `data` payload coercion — a `str` id resolves through the
    /// live table; scalars render verbatim; `null` writes the empty string; any
    /// other shape is a type mismatch.
    private func coerceDataPayload(_ value: FluxValue) throws -> String {
        switch value {
        case .str(let sid):
            return resolve(sid) ?? ""
        case .int(let i):
            return String(i)
        case .float(let f):
            return String(f)
        case .bool(let b):
            return b ? "true" : "false"
        case .null:
            return ""
        default:
            throw VmError.typeMismatch(offset: 0)
        }
    }
}
