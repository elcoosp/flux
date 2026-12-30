//  FluxExecutorFrames.swift
//  Frame intake for the executor (FLUX-088 slice 41): decoding a raw wire
//  frame (`applyFrame`), routing one received frame (`handleFrame`) and
//  applying a decoded frame to the shadow tree (`apply`). The executor state
//  root lives in `FluxExecutor.swift`; the dispatch pipeline lives in
//  `FluxExecutorDispatch.swift` / `FluxExecutorEvents.swift`.

import Foundation

extension FluxExecutor {
    /// Applies a raw wire frame (decoding it first) and drives the reconciler.
    /// Convenience for the transport path: the app shell hands received bytes to
    /// this method instead of importing the decoder directly.
    /// - Throws: `WireError` on malformed input (the fault is also captured into
    ///   `lastError` so the UI can surface it).
    @discardableResult
    public func applyFrame(_ bytes: Data) throws -> [UInt32] {
        #if DEBUG
        // FLUX_FRAME_DUMP: writes the received frame bytes to a file for offline
        // inspection. Set the env var to a directory path before app launch.
        if let dumpDir = ProcessInfo.processInfo.environment["FLUX_FRAME_DUMP"] {
            let seq = frameSequenceNumber
            frameSequenceNumber += 1
            let path = (dumpDir as NSString).appendingPathComponent("frame_\(seq)_init.bin")
            do {
                try (bytes as Data).write(to: URL(fileURLWithPath: path))
                NSLog("[FluxRT] frame dump written to %@ (%d bytes)", path, bytes.count)
            } catch {
                NSLog("[FluxRT] frame dump FAILED: %@", error.localizedDescription)
            }
        }
        #endif
        let frame = try FrameDeserializer.decode([UInt8](bytes))
        return apply(frame)
    }

    /// Routes one received wire frame to the right consumer.
    ///
    /// A `StringInterned` reply (frame kind 0x08, brittleness 4c) is a no-op
    /// under the current local-interning model: the host never sends an
    /// `InternString` request, so a reply is unexpected and is dropped without
    /// reaching the tree. Any other frame kind is decoded and applied to the
    /// shadow tree.
    /// - Parameter data: the raw frame bytes from the transport.
    public func handleFrame(_ data: Data) {
        let bytes = [UInt8](data)
        #if DEBUG
        let kind: UInt8 = bytes.count > 5 ? bytes[5] : 0
        NSLog("[FluxRT] handleFrame: \(bytes.count) bytes, kind=\(kind)")
        #endif
        // FLUX-062: a DevTools command (`0x11`) rides the same socket as the
        // tree frames but is NOT one — `FrameDeserializer.decode` rejects it as
        // an unknown kind, which used to raise a WIRE banner on every debugger
        // command. Route it to the VM execution gate instead; it can never
        // touch the shadow tree.
        if isDebugCommandFrame(bytes) {
            applyDebugCommand(bytes)
            return
        }
        // A `StringInterned` reply (0x08) is irrelevant under local interning —
        // the host never issued an `InternString` request. Drop it so it cannot
        // disturb the live tree; every other frame is decoded + applied below.
        if bytes.count >= 6, bytes[5] == frameKindStringInterned {
            return
        }
        do {
            _ = try applyFrame(data)
        } catch {
            // Audit H5: silent catch hid malformed frames in Release.
            lastError = VmError(kind: .invalidDispatch, offset: 0)
            let fluxErr = FluxError(
                message: "malformed frame: \(error.localizedDescription)",
                kind: .invalidFrame,
                span: nil
            )
            onError?(fluxErr)
        }
    }

    /// Applies an Init/full frame: seeds state, builds the string table, builds
    /// the view tree.
    /// - Returns: the node ids built or updated.
    @discardableResult
    func apply(_ frame: FluxFrame) -> [UInt32] {
        // Housekeeping frames (`Heartbeat`/`InternString`/`StringInterned`)
        // carry no tree data. Ignore them without disturbing the live tree or
        // wiping a previously-displayed fault (a heartbeat must never clear an
        // error banner).
        guard !frame.isControl else { return [] }
        // A server `Error` frame reports a failed recompile. Surface it as a
        // banner and keep the last good tree on screen; do not reconcile an
        // empty payload (that would blank the UI). Appendix E §E.6.
        if let serverError = frame.error {
            #if DEBUG
            NSLog("[FluxRT] apply: SERVER ERROR frame: \(serverError.message)")
            #endif
            self.serverError = serverError
            return []
        }
        lastError = nil
        serverError = nil
        sourcePaths = Dictionary(uniqueKeysWithValues: frame.files.map { ($0.fileId, $0.path) })
        for cell in frame.state { graph.seed(cell.signalId, cell.value) }
        for str in frame.strings { table.store(id: str.stringId, value: str.value) }
        if let root = frame.root {
            currentNodes = frame.nodes
            currentRootId = root.id
        } else if let liveRoot = currentRootId {
            absorbReplacedNodes(from: frame)
        }
        registerFrameHandlers(frame)
        // Drive the reconciler unconditionally: a full frame (root != nil)
        // rebuilds the tree, while a patch frame (root == nil) applies only its
        // patches. The reconciler no-ops the tree build when root is absent.
        let report = reconciler.apply(frame)
        #if DEBUG
        NSLog("[FluxRT] apply: rootId=\(currentRootId.map { String($0) } ?? "nil") rootViewBuilt=\(reconciler.rootView != nil) built=\(report.built.count) updated=\(report.updated.count)")
        #endif
        // Signal the host that a new/updated native tree is ready to mount.
        onTreeChanged?()
        return report.built + report.updated
    }

    /// A patch frame (root == nil) may still replace the root node — this
    /// happens whenever node ids are not stable across edits (the differ
    /// then emits a `Replace` of the whole tree). The differ's
    /// `emit_replace` puts the *new* node's id in `Patch::Replace.id`, so
    /// the old root id is gone after application. Retarget `currentRootId`
    /// (and merge every replaced/inserted node into `currentNodes`) to the
    /// replaced/inserted node that is not a child of any other
    /// replaced/inserted node — that is the new root. `currentNodes` must
    /// carry the *whole* new subtree (not just the root) so the
    /// dirty-set reconcile on a later tap (`reconcileDirty`) can walk it
    /// and re-materialise the changed node; otherwise the tap would write
    /// the signal but nothing would re-render (FR hot-reload + tap).
    private func absorbReplacedNodes(from frame: FluxFrame) {
        var candidateRoots: Set<UInt32> = []
        var childIds: Set<UInt32> = []
        var replacedNodes: [UInt32: ShadowNode] = [:]
        for patch in frame.patches {
            switch patch {
            case let .replace(_, node), let .insert(_, _, node):
                candidateRoots.insert(node.id)
                replacedNodes[node.id] = node
                for child in node.children {
                    if case let .node(cid) = child { childIds.insert(cid) }
                }
            default:
                break
            }
        }
        // Every replaced/inserted node enters `currentNodes` so the tap path
        // has a complete tree to reconcile against.
        for (nid, node) in replacedNodes {
            currentNodes[nid] = node
        }
        if let newRoot = candidateRoots.subtracting(childIds).first {
            currentRootId = newRoot
        }
    }

    /// Registers every handler carried by the frame so native controls can
    /// fire them later (G1 — logic hot-swap). The handler section on the wire
    /// ships each handler's bytecode alongside its id; without it a decoded
    /// `HandlerDef` has no body to run, so we register only those that carry
    /// one and surface the gap through `lastError` when a control fires an
    /// unregistered id.
    private func registerFrameHandlers(_ frame: FluxFrame) {
        for def in frame.handlers {
            if let bytecode = def.bytecode {
                registerHandler(def.handlerId, closure: def.closure, bytecode: bytecode)
            }
        }
    }
}
