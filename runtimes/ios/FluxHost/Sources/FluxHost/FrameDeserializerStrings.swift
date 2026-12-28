//  FrameDeserializerStrings.swift
//  String-table / file / span entry decoding for the Flux wire format
//  (Appendix D §D.6 + §D.7), extracted from `FrameDeserializer.swift`
//  (FLUX-088 slice 42). The decoder facade lives in
//  `FrameDeserializer.swift`.

extension FrameDeserializer {
    // MARK: - String / File / Span

    static func decodeStringEntry(_ r: inout ByteReader) throws -> StringEntry {
        let stringId = try r.u32()
        let len = try r.count("string.len")
        let value = try r.utf8(Int(len))
        return StringEntry(stringId: stringId, value: value)
    }

    static func decodeFileEntry(_ r: inout ByteReader) throws -> FileEntry {
        let fileId = try r.u32()
        let len = try r.count("srcmap.path.len")
        let path = try r.utf8(Int(len))
        return FileEntry(fileId: fileId, path: path)
    }

    static func decodeSpan(_ r: inout ByteReader) throws -> FluxSpan {
        let fileId = try r.u32()
        let start = try r.u32()
        let end = try r.u32()
        return FluxSpan(fileId: fileId, start: start, end: end)
    }
}
