//! `Init` (full-tree) frame (Appendix D §D.12.2) — D.12 header shape with
//! `seq` at offset 6, plus the flat node table, state seed, source map,
//! string table, component names, handler section (Gap G1) and the
//! ADR-0027 signal-meta trailer. FLUX-088 split of former `frame.rs`.

use super::core::{decode_closures, read_frame_type, write_closures, write_magic_version};
use super::str::try_encode_str;
use super::{Frame, FrameKind, PROTOCOL_VERSION};
use crate::wire::{
    NodeSignalMeta, Reader, WireError, Writer, decode_node, decode_signal_meta_section,
    decode_string_entry, decode_value, encode_node, encode_signal_meta_section,
    encode_string_entry, encode_value,
};
use flux_ir::ClosureIR;
use flux_syntax::{ComponentId, FileId, NodeRef, SignalId, StringId, StringTable, Value};

/// A decoded `Init` (full-tree) frame (Appendix D §D.12.2).
#[derive(Clone, Debug)]
pub struct InitFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Frame kind (always `Init`).
    pub kind: FrameKind,
    /// The full root node of the reactive tree.
    pub root: NodeRef,
    /// The remaining nodes of the reactive tree, flat after `root` (Appendix
    /// D §D.12.2: "Children are referenced by id; the runtime resolves them
    /// from `root + extraNodes`"). The dev server flattens the whole arena into
    /// `root` followed by every descendant, so a host rebuilds the full node
    /// table and renders the tree without a second round-trip.
    pub extra_nodes: Vec<NodeRef>,
    /// Initial signal-graph values.
    pub state_seed: Vec<(SignalId, Value)>,
    /// Source-file path mappings.
    pub source_map: Vec<(FileId, String)>,
    /// The string table the tree resolves against.
    pub string_table: StringTable,
    /// Component-name interning: `(ComponentId, name)` pairs shipped so a host
    /// can resolve each node's adapter from its `ComponentId` (Appendix D §D.9).
    /// Emitted as string-table entries keyed by the `ComponentId` (so the wire
    /// `id` equals the node's `component_id`), distinct from literal-string ids.
    pub component_names: Vec<(ComponentId, String)>,
    /// Handler closures shipped with the tree (Gap G1). Empty when the tree
    /// carries no handlers.
    pub closures: Vec<ClosureIR>,
    /// ADR-0027 (FA-IRWIRE) per-node signal-graph metadata (T13/T14), present
    /// only when the frame carries `FLAG_NODE_HAS_SIGNAL_DEPS`. Empty
    /// otherwise (back-compatible decode).
    pub signal_meta: Vec<NodeSignalMeta>,
}

impl Frame {
    /// Builds an `Init` (full-tree) frame (Appendix D §D.12.2).
    #[must_use]
    #[allow(clippy::too_many_arguments)] // mirrors the 8 wire sections of D.12.2 in field order
    pub fn init(
        root: &NodeRef,
        extra_nodes: &[NodeRef],
        state_seed: &[(SignalId, Value)],
        source_map: &[(FileId, String)],
        table: &StringTable,
        component_names: &[(ComponentId, String)],
        closures: &[ClosureIR],
        signal_meta: &[NodeSignalMeta],
    ) -> InitFrame {
        InitFrame {
            version: PROTOCOL_VERSION,
            seq: 0,
            kind: FrameKind::Init,
            root: root.clone(),
            extra_nodes: extra_nodes.to_vec(),
            state_seed: state_seed.to_vec(),
            source_map: source_map.to_vec(),
            string_table: table.clone(),
            component_names: component_names.to_vec(),
            closures: closures.to_vec(),
            signal_meta: signal_meta.to_vec(),
        }
    }

    /// Decodes an `Init` frame.
    pub fn from_init_bytes(bytes: &[u8]) -> Result<InitFrame, WireError> {
        let (version, kind, payload) = read_frame_type(bytes)?;
        if kind != FrameKind::Init {
            return Err(WireError::InvalidTag {
                tag: 0,
                context: "frame.kind.init",
                at: 5,
            });
        }
        let mut r = Reader::with_version(payload, version);
        let seq = r.u32("init.seq")?;
        let root = decode_node(&mut r)?;
        // Appendix D §D.12.2: `root` is followed by a `u32` count then every
        // descendant node, flat. The host rebuilds the full node table from these
        // so it can resolve the root's child ids without a second round-trip.
        let extra_count = r.u32("init.extra_count")? as usize;
        r.ensure_capacity(extra_count, "init.extra_count")?;
        let mut extra_nodes = Vec::with_capacity(extra_count);
        for _ in 0..extra_count {
            extra_nodes.push(decode_node(&mut r)?);
        }
        let seed_count = r.count("init.seed")?;
        // Round-21 adversarial: `state_seed` was the one Init section without a
        // capacity guard — a single flipped byte in the seed count drove
        // `Vec::with_capacity(count)` to attempt a ~57 GB allocation and abort
        // the process (allocation failure, not a catchable panic). Every seed
        // entry costs ≥5 wire bytes (sig u32 + value tag), so the existing
        // `ensure_capacity` bound rejects it as truncated.
        r.ensure_capacity(seed_count as usize, "init.seed")?;
        let mut state_seed = Vec::with_capacity(seed_count as usize);
        for _ in 0..seed_count {
            let sig = SignalId::from(r.u32("init.seed.sig")?);
            let val = decode_value(&mut r)?;
            state_seed.push((sig, val));
        }
        let sm_count = r.count("init.srcmap")? as usize;
        r.ensure_capacity(sm_count, "init.srcmap")?;
        let mut source_map = Vec::with_capacity(sm_count);
        for _ in 0..sm_count {
            let fid = FileId::from(r.u32("init.srcmap.file")?);
            let len = r.count("init.srcmap.path.len")? as usize;
            let raw = r.bytes(len, "init.srcmap.path")?;
            let path = std::str::from_utf8(raw).map(str::to_owned).map_err(|_| {
                WireError::InvalidUtf8 {
                    context: "init.srcmap.path",
                    at: r.pos(),
                }
            })?;
            source_map.push((fid, path));
        }
        // D.12.2: `string_count` is a u32.
        let str_count = r.u32("init.string_count")? as usize;
        r.ensure_capacity(str_count, "init.string_count")?;
        let mut entries: Vec<(StringId, String)> = Vec::with_capacity(str_count);
        for _ in 0..str_count {
            entries.push(decode_string_entry(&mut r)?);
        }
        entries.sort_by_key(|(id, _)| *id);
        let mut string_table = StringTable::new();
        for (_, text) in &entries {
            string_table.intern(text);
        }
        // Appendix D §D.9: component-name interning, separate `u16` count then
        // `(u32 ComponentId, utf8 name)` pairs. Mirrors the encoder exactly so
        // the two id spaces never collide on the wire.
        let component_count = r.count("init.component_names.count")? as usize;
        r.ensure_capacity(component_count, "init.component_names")?;
        let mut component_names = Vec::with_capacity(component_count);
        for _ in 0..component_count {
            let cid: ComponentId = r.u32("init.component_names.cid")?;
            let name_len = r.count("init.component_names.name_len")? as usize;
            let name_bytes = r.bytes(name_len, "init.component_names.name")?;
            let name =
                String::from_utf8(name_bytes.to_vec()).map_err(|_| WireError::InvalidTag {
                    tag: 0,
                    context: "init.component_names.name",
                    at: r.pos(),
                })?;
            component_names.push((cid, name));
        }
        // D.12 handler section (Gap G1): a shared bytecode blob followed by a
        // `HandlerDef` stream; each `ClosureRef` indexes the blob.
        let closures = decode_closures(&mut r)?;
        // ADR-0027 (FA-IRWIRE): trailing `signal_meta` section. A 1-byte
        // presence marker ends the Init payload so old decoders (which would
        // otherwise misread the bytes as the next field) know whether the
        // section follows. Back-compatible: absent ⇒ empty `signal_meta`.
        let signal_meta = if r.remaining() > 0 && r.u8("init.signal_meta.present")? != 0 {
            decode_signal_meta_section(&mut r)?
        } else {
            Vec::new()
        };
        Ok(InitFrame {
            version,
            seq,
            kind,
            root,
            extra_nodes,
            state_seed,
            source_map,
            string_table,
            component_names,
            closures,
            signal_meta,
        })
    }
}

impl InitFrame {
    /// Fallible convenience: encodes to a fresh `Vec<u8>`.
    ///
    /// # Errors
    ///
    /// See [`Self::try_encode_into`].
    pub fn try_to_bytes(&self) -> Result<Vec<u8>, WireError> {
        let mut buf = Vec::new();
        self.try_encode_into(&mut buf)?;
        Ok(buf)
    }

    /// Encodes the `Init` frame per Appendix D §D.1 + §D.12.2 + §D.12 handler section.
    ///
    /// Panics on encoder overflow. Prefer [`Self::try_to_bytes`] in production.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.try_to_bytes()
            .expect("frame.init.to_bytes: value exceeds wire length limits")
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// The dev server emits an `Init` when a host (re)connects; reusing one
    /// scratch buffer avoids a fresh heap allocation per connection (OPT-B),
    /// and keeps `to_bytes` semantically identical for callers/tests.
    /// Fallible frame encoder. Returns [`WireError::LengthExceedsU16`] when a
    /// length-prefixed section exceeds the wire format's `u16` width.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::LengthExceedsU16`] on any oversized prop value,
    /// state seed, source path, interned string, component name, handler
    /// bytecode blob, closure excerpt, or signal-meta section.
    pub fn try_encode_into(&self, buf: &mut Vec<u8>) -> Result<(), WireError> {
        let mut w = Writer::from_vec(std::mem::take(buf));
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.seq);
        encode_node(&mut w, &self.root)?;
        // Appendix D §D.12.2: the full tree is `root` followed by every
        // descendant, flat, so the host rebuilds the complete node table from
        // one frame. A `u32` count prefixes the extras.
        // Checked (audit H14): v3 already widened this prefix; the count
        // itself is u32 in both v2 and v3, so a silent `as u32` would only
        // trigger on >4 GiB of descendants — still, keep the encoder total.
        w.u32_len_checked(self.extra_nodes.len(), "frame.extra_nodes")?;
        for node in &self.extra_nodes {
            encode_node(&mut w, node)?;
        }
        w.count_prefix(self.state_seed.len(), "frame.state_seed")?;
        for (sig, val) in &self.state_seed {
            w.u32(*sig);
            encode_value(&mut w, val)?;
        }
        w.count_prefix(self.source_map.len(), "frame.source_map")?;
        for (fid, path) in &self.source_map {
            w.u32(*fid);
            try_encode_str(&mut w, path)?;
        }
        let entries: Vec<(StringId, String)> = self
            .string_table
            .iter()
            .map(|(id, text)| (id, text.to_owned()))
            .collect();
        // D.12.2: `string_count` is a u32.
        w.u32_len_checked(entries.len(), "frame.string_count")?;
        for (id, text) in &entries {
            encode_string_entry(&mut w, *id, text)?;
        }
        w.count_prefix(self.component_names.len(), "frame.component_names")?;
        for (cid, name) in &self.component_names {
            w.u32(*cid);
            try_encode_str(&mut w, name)?;
        }
        write_closures(&mut w, &self.closures)?;
        if !self.signal_meta.is_empty() {
            w.u8(1);
            encode_signal_meta_section(&mut w, &self.signal_meta)?;
        } else {
            w.u8(0);
        }
        *buf = w.into_vec();
        Ok(())
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// Panics on encoder overflow — prefer [`Self::try_encode_into`] in
    /// production paths. The dev server migrated to the fallible API so a
    /// user-authored program too large for the wire format surfaces as a
    /// typed `Error` frame instead of killing the pipeline thread (audit H14).
    pub fn encode_into(&self, buf: &mut Vec<u8>) {
        self.try_encode_into(buf)
            .expect("frame.init.encode: value exceeds wire length limits");
    }
}
