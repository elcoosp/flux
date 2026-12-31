//! Generated dev-host native glue, derived from the authoritative Flux tables
//! (FLUX-078).
//!
//! Adding a built-in primitive, VM opcode, or capability today touches up to
//! *three* hand-maintained copies (the Rust table, the Kotlin host, the Swift
//! host) — the FLUX-040 / FLUX-076 (primitives) and FLUX-053 / FLUX-072 (opcodes)
//! class of silent on-device drift. This module is the **generator**: it emits
//! the exact registry/table text the two dev-host kits check in, from the single
//! source of truth ([`crate::primitives::HOST_ADAPTERS`],
//! [`flux_syntax::opcode::Opcode::ALL`], [`flux_types::capabilities::CAPABILITY_IDL`]).
//!
//! It does **not** write the kit files at build time (the native dirs are
//! parallel-owned and cannot be safely recompiled from this Rust crate). Instead
//! it is the reference output that the [`flux_parity`] guards parse the checked-in
//! kits against: if a host drifts from what this generator would emit, the guard
//! fails in CI before the drift ever reaches a device. The generator itself is
//! unit-tested for byte-stability here.
//!
//! # Stability
//!
//! The emitted strings are part of the on-disk contract with the checked-in
//! kits. Do not "simplify" the formatting without also updating the kits and the
//! parity test. The tests in this file freeze every emitted block against the
//! current kit text, so a format change is a deliberate, reviewed edit — not a
//! rename.

use std::fmt::Write as _;

use flux_syntax::opcode::Opcode;
use flux_types::capabilities::CAPABILITY_IDL;

use crate::primitives::HostAdapterSpec;

/// Emits the iOS `AdapterKit.AdapterRegistry` `byName` block (the map values),
/// one `"Name": { AnyFluxAdapter(XxxAdapter(executor: $0)) },` line per adapter.
///
/// The opening `self.byName = [` and closing `]` are emitted by the caller
/// (the kit); this returns only the indented entries so the guard can compare
/// them line-by-line.
#[must_use]
pub fn ios_adapter_registry_entries() -> String {
    let mut out = String::new();
    for spec in HostAdapterSpec::all() {
        if let Some(swift) = spec.swift_adapter {
            let _ = writeln!(
                out,
                "            \"{name}\": {{ AnyFluxAdapter({swift}(executor: $0)) }},",
                name = spec.flux_name,
                swift = swift,
            );
        }
    }
    out
}

/// Emits the Kotlin `FluxUiKit.adapters` map entries, one
/// `XxxAdapter.KIND to FluxAdapterFactory(XxxAdapter::create),` line per adapter.
#[must_use]
pub fn kotlin_adapter_registry_entries() -> String {
    let mut out = String::new();
    for spec in HostAdapterSpec::all() {
        if let Some(kotlin) = spec.kotlin_adapter {
            let _ = writeln!(
                out,
                "            {kotlin}.KIND to FluxAdapterFactory({kotlin}::create),",
                kotlin = kotlin,
            );
        }
    }
    out
}

/// Emits the Swift `OpCodes` enum cases (`case addI64 = 0x20,`), one per opcode
/// in [`Opcode::ALL`] ascending byte order — the value half only, so the guard
/// can compare against the checked-in enum body.
#[must_use]
pub fn swift_opcode_cases() -> String {
    let mut out = String::new();
    for op in Opcode::ALL {
        let _ = writeln!(
            out,
            "    case {snake} = 0x{byte:02X},",
            snake = snake(op),
            byte = op.to_byte()
        );
    }
    out
}

/// Emits the Kotlin `Opcode` enum entries (`ADD_I64(0x20, 3),`), one per opcode —
/// byte and operand length. `operand_len` is taken from the Rust
/// [`Opcode::operand_len`] so the two hosts can never disagree on width.
#[must_use]
pub fn kotlin_opcode_cases() -> String {
    let mut out = String::new();
    for op in Opcode::ALL {
        let _ = writeln!(
            out,
            "    {mnemonic}(0x{byte:02X}, {width}),",
            mnemonic = op.mnemonic(),
            byte = op.to_byte(),
            width = op.operand_len(),
        );
    }
    out
}

/// Emits the Swift `Opcode.operandLen` switch arms (`case .addI64: 3,`), one per
/// opcode, mirroring [`Opcode::operand_len`].
#[must_use]
pub fn swift_opcode_operand_lens() -> String {
    let mut out = String::new();
    for op in Opcode::ALL {
        let _ = writeln!(
            out,
            "        case .{snake}: {width},",
            snake = snake(op),
            width = op.operand_len()
        );
    }
    out
}

/// Emits the Swift `Opcode.mnemonic` switch arms (`case .addI64: "ADD_I64",`),
/// one per opcode, mirroring [`Opcode::mnemonic`].
#[must_use]
pub fn swift_opcode_mnemonics() -> String {
    let mut out = String::new();
    for op in Opcode::ALL {
        let _ = writeln!(
            out,
            "        case .{snake}: \"{mnemonic}\",",
            snake = snake(op),
            mnemonic = op.mnemonic(),
        );
    }
    out
}

/// Emits the `(capId, methodId, "CapName.method", is_async)` rows the capability
/// registries are keyed on, one per method in [`CAPABILITY_IDL`]. The host
/// `CapabilityRegistry` entries (Kotlin `CapabilityKey(cap, method)` / iOS
/// `(cap, method, …)`) are hand-written closure bodies, but the `(cap, method)`
/// key rows are mechanical and must stay in lockstep with the IDL — this emits
/// the canonical key list the parity guard checks. The fourth column carries
/// the FLUX-070 sync/async binding (ADR-0045 §3): the same flag that decides
/// the dev-mode `AWAIT` emission, now part of the generated registry surface
/// so a native table cannot drift from the IDL on sync-vs-async either.
#[must_use]
pub fn capability_keys() -> Vec<(u32, u16, String, bool)> {
    let mut keys = Vec::new();
    for cap in CAPABILITY_IDL {
        for method in cap.methods {
            keys.push((
                cap.id,
                method.id,
                format!("{}.{}", cap.name, method.name),
                method.is_async,
            ));
        }
    }
    keys
}

/// The snake_case Swift spelling of an opcode (`AddI64` → `addI64`).
fn snake(op: Opcode) -> String {
    let name = op.mnemonic().to_ascii_lowercase();
    // mnemonic is SCREAMING_SNAKE (ADD_I64); Swift enum cases are camelCase
    // with the leading segment lowercased. Split on '_', lowercase the first
    // segment, keep the rest Title-cased to match the checked-in `OpCodes.swift`.
    let mut parts = name.split('_');
    let first = parts.next().unwrap_or("");
    let mut s = first.to_string();
    for p in parts {
        let mut c = p.chars();
        if let Some(head) = c.next() {
            s.push(head.to_ascii_uppercase());
            s.extend(c);
        }
    }
    s
}

#[cfg(test)]
mod tests;
