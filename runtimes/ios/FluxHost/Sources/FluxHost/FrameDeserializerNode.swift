//  FrameDeserializerNode.swift
//  Node/child decoding for the Flux wire format (Appendix D §D.9), extracted
//  from `FrameDeserializer.swift` (FLUX-088 slice 42): the `ShadowNode`
//  reader, the child-entry union and the truncation-tolerant body skipper the
//  MLP host uses for unknown extras. The decoder facade lives in
//  `FrameDeserializer.swift`.

extension FrameDeserializer {
    // MARK: - Node

    /// Decodes a `Node` (Appendix D §D.3).
    /// Audit D9: diagnostic counter for nodes skipped due to unknown kind.
    nonisolated(unsafe) private static var nodesSkipped: Int = 0

    /// Audit D9: returns the count of nodes skipped since last reset.
    nonisolated(unsafe) static func skippedNodeCount() -> Int { nodesSkipped }

    /// Audit D9: resets the skipped-node counter (tests).
    nonisolated(unsafe) static func resetSkippedNodeCount() { nodesSkipped = 0 }

    static func decodeNode(_ r: inout ByteReader) throws -> ShadowNode? {
        let id = try r.u32()
        let rawKind = try r.u8()
        // The kind byte packs the `NodeKind` in the low 5 bits (0x1F) and the
        // `@pure` flag in bit 0x20 (Appendix D §D.3). Mask them apart so a pure
        // node resolves to a valid kind instead of throwing `unknownTag`.
        let kindByte = rawKind & 0x1F
        let isPure = (rawKind & 0x20) != 0
        guard let kind = NodeKind(rawValue: kindByte) else {
            // Audit D9: unknown kind — skip this node gracefully and count it.
            // Consume the rest of the node's fields (mirrors Android's fallback).
            _ = try? skipNodeBody(&r)
            nodesSkipped += 1
            return nil
        }
        let componentId = try r.u32()
        let props = try decodeNodeProps(&r)
        let (childCount, children) = try decodeNodeChildren(&r)
        let (handlerCount, handlers) = try decodeNodeHandlers(&r)
        let span = try decodeSpan(&r)
        return ShadowNode(
            id: id,
            kind: kind,
            componentId: componentId,
            props: Array(props),
            childCount: childCount,
            children: Array(children),
            handlerCount: handlerCount,
            handlers: Array(handlers),
            span: span,
            isPure: isPure
        )
    }

    /// The `props` section: `u16` count of (u16 propIndex, Value).
    private static func decodeNodeProps(
        _ r: inout ByteReader
    ) throws -> ContiguousArray<Prop> {
        let propCount = try r.count("node.props.count")
        var props = ContiguousArray<Prop>()
        props.reserveCapacity(Int(propCount))
        for _ in 0..<propCount {
            let idx = try r.u16()
            let value = try decodeValue(&r)
            props.append(Prop(index: idx, value: value))
        }
        return props
    }

    /// The `children` section: `u16` count of child entries, with its count
    /// carried alongside (the `ShadowNode` records both).
    private static func decodeNodeChildren(
        _ r: inout ByteReader
    ) throws -> (UInt16, ContiguousArray<Child>) {
        let childCount = try r.count("node.child_count")
        var children = ContiguousArray<Child>()
        children.reserveCapacity(Int(childCount))
        for _ in 0..<childCount {
            children.append(try decodeChild(&r))
        }
        return (childCount, children)
    }

    /// The `handlers` section: `u16` count of u32 handler ids, with its count
    /// carried alongside.
    private static func decodeNodeHandlers(
        _ r: inout ByteReader
    ) throws -> (UInt16, ContiguousArray<UInt32>) {
        let handlerCount = try r.count("node.handler_count")
        var handlers = ContiguousArray<UInt32>()
        handlers.reserveCapacity(Int(handlerCount))
        for _ in 0..<handlerCount {
            handlers.append(try r.u32())
        }
        return (handlerCount, handlers)
    }

    /// Audit D9: best-effort skip of a node body when the kind is unknown.
    private static func skipNodeBody(_ r: inout ByteReader) throws {
        _ = try r.u32() // componentId
        let propCount = try r.count("node.props.count")
        for _ in 0..<propCount {
            _ = try r.u16() // idx
            _ = try decodeValue(&r)
        }
        let childCount = try r.count("node.child_count")
        for _ in 0..<childCount {
            _ = try decodeChild(&r)
        }
        let handlerCount = try r.count("node.handler_count")
        for _ in 0..<handlerCount { _ = try r.u32() }
        _ = try decodeSpan(&r)
    }

    /// Decodes a `Child` (Appendix D §D.4).
    static func decodeChild(_ r: inout ByteReader) throws -> Child {
        let tag = try r.u8()
        switch tag {
        case 0x01:
            return .node(try r.u32())
        case 0x02:
            let itemCount = try r.count("child.splice.count")
            var items = ContiguousArray<(key: UInt64, node: UInt32)>()
            items.reserveCapacity(Int(itemCount))
            for _ in 0..<itemCount {
                let key = try r.u64()
                let node = try r.u32()
                items.append((key: key, node: node))
            }
            return .splice(itemCount: itemCount, items: Array(items))
        case let t:
            throw WireError.unknownTag(offset: r.offset - 1, tag: t)
        }
    }
}
