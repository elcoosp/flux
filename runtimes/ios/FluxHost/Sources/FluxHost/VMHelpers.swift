//  VMHelpers.swift
//  Shared value helpers of the native Flux VM (Appendix E): type readers,
//  record field access and the arithmetic/jump primitives every opcode
//  family leans on.
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12); the bodies are verbatim. Members moved from `private` to
//  internal because the per-family steppers (`VMOps*.swift`) live in
//  sibling files and call them — internal is invisible outside the module,
//  so the public API surface is unchanged.

import Foundation

extension FluxBytecodeVM {
    /// IEEE-754 division: `x/0.0` is `±inf` (ADR-0023), never an error.
    /// Sign of the infinity follows XOR of operand signs, so `1.0 / -0.0 = -inf`
    /// and `-1.0 / -0.0 = +inf` (audit P3: the old `x >= 0.0` check ignored −0.0).
    static func fdiv(_ x: Double, _ y: Double) -> Double {
        if y == 0.0 {
            if x.isNaN || x == 0.0 { return Double.nan }
            return (x.sign == y.sign) ? Double.infinity : -Double.infinity
        }
        return x / y
    }

    static func truthy(_ v: FluxValue) -> Bool {
        switch v {
        case let .bool(b): b
        case let .int(i): i != 0
        default: false
        }
    }

    static func requireInt(_ v: FluxValue, at offset: Int) throws -> Int64 {
        guard case let .int(i) = v else { throw VmError.typeMismatch(offset: offset) }
        return i
    }

    static func requireFloat(_ v: FluxValue, at offset: Int) throws -> Double {
        guard case let .float(f) = v else { throw VmError.typeMismatch(offset: offset) }
        return f
    }

    static func requireBool(_ v: FluxValue, at offset: Int) throws -> Bool {
        guard case let .bool(b) = v else { throw VmError.typeMismatch(offset: offset) }
        return b
    }

    /// f64 → i64 with oracle-parity saturation (audit H1): NaN → 0, values
    /// outside Int64 range clamp to min/max. `Int64(v)` would trap.
    static func f64ToI64(_ v: Double) -> Int64 {
        if v.isNaN { return 0 }
        if v >= 9.223372036854776e18 { return Int64.max }
        if v <= -9.223372036854776e18 { return Int64.min }
        return Int64(v)
    }

    static func requireStr(_ v: FluxValue, at offset: Int) throws -> UInt32 {
        guard case let .str(id) = v else { throw VmError.typeMismatch(offset: offset) }
        return id
    }

    static func requireList(_ v: FluxValue, at offset: Int) throws -> [FluxValue] {
        guard case let .list(items) = v else { throw VmError.typeMismatch(offset: offset) }
        return items
    }

    static func requireRecord(_ v: FluxValue, at offset: Int) throws -> [(UInt16, FluxValue)] {
        guard case let .record(fields) = v else { throw VmError.typeMismatch(offset: offset) }
        return fields
    }

    /// Structural record equality: same field count, same prop indices in order,
    /// and equal values (recursively).
    static func recordsEqual(
        _ a: [(UInt16, FluxValue)],
        _ b: [(UInt16, FluxValue)]
    ) -> Bool {
        guard a.count == b.count else { return false }
        for (lhs, rhs) in zip(a, b) {
            guard lhs.0 == rhs.0, lhs.1 == rhs.1 else { return false }
        }
        return true
    }

    static func getField(_ obj: FluxValue, idx: Int, at offset: Int) throws -> FluxValue {
        if case .null = obj {
            throw VmError.nullDereference(offset: offset)
        }
        guard case let .record(fields) = obj else {
            throw VmError.typeMismatch(offset: offset)
        }
        // Records are keyed by their canonical `propIndex` (FNV-1a of the field
        // name, `propIndexForName`), matching the wire layout (Appendix C) and
        // the static seed path. Look the field up by key rather than position,
        // so a record built by VM opcodes (e.g. `tasks.append(Task(label:,
        // done:))`) uses the same indices the host reads by — otherwise readers
        // miss the field entirely (FLUX-072 #4).
        let key = UInt16(truncatingIfNeeded: idx)
        guard let field = fields.first(where: { $0.propIndex == key }) else {
            throw VmError.indexOutOfBounds(offset: offset)
        }
        return field.value
    }

    static func setField(_ obj: inout FluxValue, idx: Int, value: FluxValue, at offset: Int) throws {
        if case .null = obj {
            throw VmError.nullDereference(offset: offset)
        }
        guard case var .record(fields) = obj else {
            throw VmError.typeMismatch(offset: offset)
        }
        // Upsert by canonical `propIndex` key (see `getField`). `ALLOC_RECORD`
        // only reserves capacity; the first `SET_FIELD` for a key creates it.
        let key = UInt16(truncatingIfNeeded: idx)
        if let i = fields.firstIndex(where: { $0.propIndex == key }) {
            fields[i].value = value
        } else {
            fields.append((propIndex: key, value: value))
        }
        obj = .record(fields)
    }

    /// Resolves a relative jump offset (relative to the *next* instruction) to a
    /// program index, or `IndexOutOfBounds` if it lands outside the program.
    static func jumpTarget(
        _ instr: Instruction,
        nextIP: Int,
        offsets: [Int],
        delta: Int32
    ) throws -> Int {
        guard nextIP < offsets.count else {
            throw VmError.indexOutOfBounds(offset: instr.offset)
        }
        let base = Int64(offsets[nextIP])
        let target = base + Int64(delta)
        guard let t = UInt32(exactly: target),
              let index = offsets.firstIndex(of: Int(t)) else {
            throw VmError.indexOutOfBounds(offset: instr.offset)
        }
        return index
    }
}

/// Renders `value` as the text `TO_STRING` (0xD0, ADR-0043) produces.
///
/// The rendering is a cross-runtime contract: the Rust oracle, this VM and the
/// Kotlin VM must produce byte-identical text for the same value, because a
/// node's materialised props are compared against the release codegen output in
/// the parity suite. An integral `Float` keeps one fractional digit (`1.0`), and
/// a `Str` resolves through `table` (falling back to its id when the table has
/// no entry, which only happens outside a live frame).
func renderForToString(_ value: FluxValue, table: any StringResolver) -> String {
    switch value {
    case let .int(i):
        return String(i)
    case let .float(f):
        return f.isFinite && f == f.rounded() ? String(format: "%.1f", f) : String(f)
    case let .bool(b):
        return b ? "true" : "false"
    case let .str(id):
        return table.lookup(id) ?? String(id)
    case let .handlerRef(id):
        return "handler(\(id))"
    case let .list(items):
        return "[" + items.map { renderForToString($0, table: table) }.joined(separator: ", ") + "]"
    case let .record(fields):
        let rendered = fields.map { "\($0.propIndex): \(renderForToString($0.value, table: table))" }
        return "{" + rendered.joined(separator: ", ") + "}"
    case .null:
        return "null"
    }
}

/// Returns the decimal digit count of a non-negative integer (0 has 1 digit),
/// matching the oracle's `ilog10 + 1` computation used for `STR_LEN`.
func digitCount(_ n: UInt32) -> Int {
    if n == 0 { return 1 }
    var n = n
    var count = 0
    while n > 0 {
        n /= 10
        count += 1
    }
    return count
}

/// Wrapping signed division, matching Rust's `wrapping_div` (the only
/// overflow case is `Int64.min / -1`, which yields `Int64.min`).
func wrappingDiv(_ x: Int64, _ y: Int64) -> Int64 {
    if x == .min, y == -1 { return .min }
    return x / y
}

/// Wrapping signed remainder, matching Rust's `wrapping_rem`.
func wrappingRem(_ x: Int64, _ y: Int64) -> Int64 {
    if x == .min, y == -1 { return 0 }
    return x % y
}
