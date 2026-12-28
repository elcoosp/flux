//  FrameDeserializerPatch.swift
//  Patch decoding for the Flux wire format (Appendix D §D.2), extracted from
//  `FrameDeserializer.swift` (FLUX-088 slice 42): the `Patch` union reader
//  and the per-node signal-dependency metadata section (FLUX-061). The
//  decoder facade lives in `FrameDeserializer.swift`.

extension FrameDeserializer {
    // MARK: - Patch

    /// Decodes a single `Patch` (Appendix D §D.2).
    static func decodePatch(_ r: inout ByteReader) throws -> Patch {
        let tag = try r.u8()
        switch tag {
        case 0x01:
            let id = try r.u32()
            return .replace(id: id, node: try decodeRequiredNode(&r))
        case 0x02:
            let id = try r.u32()
            let (changes, removals) = try decodePropDiff(&r)
            return .update(id: id, changes: changes, removals: removals)
        case 0x03:
            let parentId = try r.u32()
            let index = try r.u16()
            return .insert(parentId: parentId, index: index, node: try decodeRequiredNode(&r))
        case 0x04:
            return .remove(id: try r.u32())
        case 0x05:
            let parentId = try r.u32()
            let keyCount = try r.count("patch.reorder.keys")
            var keys: [UInt32] = []
            keys.reserveCapacity(Int(keyCount))
            for _ in 0..<keyCount { keys.append(try r.u32()) }
            return .reorder(parentId: parentId, keys: keys)
        case 0x06:
            let id = try r.u32()
            let closure = try decodeClosureRef(&r)
            return .handler(id: id, closure: closure)
        case 0x07:
            // `Reattach` (Appendix D §D.2, roadmap Phase 3): `old_id`, `new_id`,
            // then the new node shape to apply to the preserved instance.
            let oldId = try r.u32()
            let newId = try r.u32()
            return .reattach(old: oldId, new: newId, node: try decodeRequiredNode(&r))
        case let t:
            throw WireError.unknownTag(offset: r.offset - 1, tag: t)
        }
    }

    /// A node field that must decode: a `nil` (unknown-kind-skipped) node where
    /// the patch shape requires one is a malformed frame.
    private static func decodeRequiredNode(_ r: inout ByteReader) throws -> ShadowNode {
        guard let node = try decodeNode(&r) else {
            throw WireError.unknownTag(offset: r.offset, tag: 0)
        }
        return node
    }

    /// The `Patch::Update` props-diff section: `changes` (counted (index,
    /// value) pairs) then `removals` (counted indices).
    private static func decodePropDiff(
        _ r: inout ByteReader
    ) throws -> ([Prop], [UInt16]) {
        let changeCount = try r.count("propdiff.change_count")
        var changes: [Prop] = []
        changes.reserveCapacity(Int(changeCount))
        for _ in 0..<changeCount {
            let idx = try r.u16()
            let value = try decodeValue(&r)
            changes.append(Prop(index: idx, value: value))
        }
        let removalCount = try r.count("propdiff.removal_count")
        var removals: [UInt16] = []
        removals.reserveCapacity(Int(removalCount))
        for _ in 0..<removalCount {
            removals.append(try r.u16())
        }
        return (changes, removals)
    }
}
