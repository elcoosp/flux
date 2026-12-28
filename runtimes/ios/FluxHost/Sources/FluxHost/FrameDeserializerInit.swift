//  FrameDeserializerInit.swift
//  Init frame decoding for the Flux wire format (Appendix D),
//  extracted from `FrameDeserializer.swift` (FLUX-088 slice 42). The
//  facade that dispatches to it lives in `FrameDeserializer.swift`.
//  The per-section readers (extra nodes, state seeds, source map, string
//  table, component names, signal-meta tail) are separate functions so every
//  function stays ≤40 lines (AGENTS.md §1.2).

extension FrameDeserializer {
    static func decodeInit(_ r: inout ByteReader, version: UInt8) throws -> FluxFrame {
        // Payload begins after the 6-byte header (magic + version + kind).
        let seq = try r.u32()
        guard let root = try decodeNode(&r) else {
            throw WireError.unknownTag(offset: r.offset, tag: 0)
        }
        // Appendix D §D.12.2: `root` is followed by a `u32` count then every
        // descendant node, flat. Register each in the node table.
        let nodes = try decodeInitExtraNodes(&r, root: root)
        let state = try decodeInitState(&r)
        let files = try decodeInitSourceMap(&r)
        let strings = try decodeInitStrings(&r)
        let componentNames = try decodeInitComponentNames(&r)
        // Handler (closure) section (Appendix D §D.12, Gap G1).
        let handlers = try decodeHandlerSection(&r)
        let signalMeta = try decodeInitSignalMeta(&r)
        return FluxFrame(
            version: version,
            seq: seq,
            flags: FrameKind.initByte,
            root: root,
            nodes: nodes,
            patches: [],
            handlers: handlers,
            strings: strings,
            state: state,
            files: files,
            componentNames: componentNames,
            signalMeta: signalMeta
        )
    }

    /// The flat `u32`-counted descendant-node section following `root`
    /// (Appendix D §D.12.2); unknown-kind nodes are skipped gracefully
    /// (Audit D9).
    private static func decodeInitExtraNodes(
        _ r: inout ByteReader,
        root: ShadowNode
    ) throws -> [UInt32: ShadowNode] {
        var nodes: [UInt32: ShadowNode] = [root.id: root]
        let extraCount = try r.u32()
        for _ in 0..<extraCount {
            if let node = try decodeNode(&r) {
                nodes[node.id] = node
            }
        }
        return nodes
    }

    /// The `state_seed` section: `u16` count of (u32 signalId, value).
    private static func decodeInitState(_ r: inout ByteReader) throws -> [StateCell] {
        let seedCount = try r.count("init.seed")
        var state: [StateCell] = []
        for _ in 0..<seedCount {
            let signalId = try r.u32()
            let value = try decodeValue(&r)
            state.append(StateCell(signalId: signalId, value: value))
        }
        return state
    }

    /// The `source_map` section: `u16` count of (u32 fileId, u16 len + utf8 path).
    private static func decodeInitSourceMap(_ r: inout ByteReader) throws -> [FileEntry] {
        let smCount = try r.count("init.srcmap")
        var files: [FileEntry] = []
        for _ in 0..<smCount {
            let fileId = try r.u32()
            let len = try r.count("init.srcmap.path.len")
            let path = try r.utf8(Int(len))
            files.append(FileEntry(fileId: fileId, path: path))
        }
        return files
    }

    /// The `string_count` section (a `u32` — Appendix D §D.12.2). These are
    /// prop string literals only — NOT component names (those follow in
    /// `component_names`).
    private static func decodeInitStrings(_ r: inout ByteReader) throws -> [StringEntry] {
        let strCount = try r.u32()
        var strings: [StringEntry] = []
        for _ in 0..<strCount {
            strings.append(try decodeStringEntry(&r))
        }
        return strings
    }

    /// The `component_names` section: `u16` count, then per entry
    /// `(u32 cid, u16 name_len, utf8 name)`.
    private static func decodeInitComponentNames(_ r: inout ByteReader) throws -> [StringEntry] {
        let compCount = try r.count("init.component_names.count")
        var componentNames: [StringEntry] = []
        for _ in 0..<compCount {
            let cid = try r.u32()
            let nameLen = Int(try r.count("init.component_names.name_len"))
            let name = try r.utf8(nameLen)
            componentNames.append(StringEntry(stringId: cid, value: name))
        }
        return componentNames
    }

    /// The ADR-0027 (FA-IRWIRE) optional `signal_meta` tail, gated by a 1-byte
    /// presence marker so back-compatible decoders skip it.
    private static func decodeInitSignalMeta(
        _ r: inout ByteReader
    ) throws -> [UInt32: NodeSignalMeta] {
        var signalMeta: [UInt32: NodeSignalMeta] = [:]
        if r.remaining > 0 {
            let marker = try r.u8()
            if marker == 1 {
                signalMeta = try decodeSignalMetaSection(&r)
            }
        }
        return signalMeta
    }
}
