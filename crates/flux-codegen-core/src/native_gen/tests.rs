//! `native_gen` unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;

#[test]
fn ios_adapter_entries_match_checked_in_kit() {
    // Frozen against runtimes/ios/.../AdapterKit.swift:367-398.
    let got = ios_adapter_registry_entries();
    assert!(got.contains("\"Text\": { AnyFluxAdapter(TextAdapter(executor: $0)) },"));
    assert!(got.contains("\"Toggle\": { AnyFluxAdapter(ToggleAdapter(executor: $0)) },"));
    assert!(got.contains("\"Gesture\": { AnyFluxAdapter(GestureAdapter(executor: $0)) },"));
    // Count lines == number of adapters that have a Swift adapter registered.
    let lines = got.lines().filter(|l| l.contains("AnyFluxAdapter")).count();
    let swift_count = HostAdapterSpec::all()
        .iter()
        .filter(|s| s.swift_adapter.is_some())
        .count();
    assert_eq!(lines, swift_count);
}

#[test]
fn kotlin_adapter_entries_match_checked_in_kit() {
    // Frozen against adapters/ui-kotlin/.../FluxUiKit.kt:22-54.
    let got = kotlin_adapter_registry_entries();
    assert!(got.contains("TextAdapter.KIND to FluxAdapterFactory(TextAdapter::create),"));
    assert!(got.contains("ToggleAdapter.KIND to FluxAdapterFactory(ToggleAdapter::create),"));
    assert!(got.contains("GestureAdapter.KIND to FluxAdapterFactory(GestureAdapter::create),"));
    let lines = got
        .lines()
        .filter(|l| l.contains("FluxAdapterFactory"))
        .count();
    assert_eq!(lines, HostAdapterSpec::all().len());
}

#[test]
fn swift_opcode_cases_match_checked_in_enum() {
    // Frozen against runtimes/ios/.../OpCodes.swift:14-96 (subset).
    let got = swift_opcode_cases();
    assert!(got.contains("    case halt = 0x00,"));
    assert!(got.contains("    case addI64 = 0x20,"));
    assert!(got.contains("    case callCap = 0x90,"));
    assert!(got.contains("    case isNull = 0xD1,"));
    assert!(got.contains("    case await = 0xE0,"));
    // Every opcode in the Rust table is present.
    for op in Opcode::ALL {
        assert!(
            got.contains(&format!(
                "case {snake} = 0x{byte:02X},",
                snake = snake(op),
                byte = op.to_byte()
            )),
            "missing swift opcode case for {op:?}"
        );
    }
}

#[test]
fn kotlin_opcode_cases_match_checked_in_enum() {
    // Frozen against runtimes/android/.../vm/Opcode.kt:15-107 (subset).
    let got = kotlin_opcode_cases();
    assert!(got.contains("    HALT(0x00, 0),"));
    assert!(got.contains("    ADD_I64(0x20, 3),"));
    assert!(got.contains("    CALL_CAP(0x90, 8),"));
    assert!(got.contains("    IS_NULL(0xD1, 2),"));
    for op in Opcode::ALL {
        assert!(
            got.contains(&format!(
                "    {m}(0x{b:02X}, {w}),",
                m = op.mnemonic(),
                b = op.to_byte(),
                w = op.operand_len()
            )),
            "missing kotlin opcode case for {op:?}"
        );
    }
}

#[test]
fn swift_opcode_widths_match_rust() {
    // Every Swift operandLen arm must equal the Rust `operand_len`.
    let got = swift_opcode_operand_lens();
    for op in Opcode::ALL {
        assert!(
            got.contains(&format!(
                "case .{s}: {w},",
                s = snake(op),
                w = op.operand_len()
            )),
            "missing swift width arm for {op:?}"
        );
    }
}

#[test]
fn swift_opcode_mnemonics_match_rust() {
    let got = swift_opcode_mnemonics();
    for op in Opcode::ALL {
        assert!(
            got.contains(&format!(
                "case .{s}: \"{m}\",",
                s = snake(op),
                m = op.mnemonic()
            )),
            "missing swift mnemonic arm for {op:?}"
        );
    }
}

#[test]
fn capability_keys_cover_idl() {
    // Frozen against flux-types/.../capabilities.rs CAPABILITY_IDL.
    let keys = capability_keys();
    assert!(keys.contains(&(3, 1, "RouterNav.navigate".to_string(), false)));
    assert!(keys.contains(&(1, 1, "Camera.takePicture".to_string(), true)));
    assert!(keys.contains(&(14, 1, "Http.fetch".to_string(), true)));
    assert!(keys.contains(&(15, 4, "Persist.delete".to_string(), false)));
    // FLUX-078: the dev-reference async capability (2, 99) must be declared
    // deterministically so both hosts agree with the server.
    assert!(keys.contains(&(2, 99, "Storage.devReferenceAsync".to_string(), true)));
    // Count == total method count.
    let total: usize = CAPABILITY_IDL.iter().map(|c| c.methods.len()).sum();
    assert_eq!(keys.len(), total);
    // FLUX-070: the sync/async column mirrors the IDL exactly — every async
    // method row agrees with `MethodIdl.is_async`, so a native registry keyed
    // on this list cannot drift from the manifest on sync-vs-async either.
    for (cap_id, method_id, _name, is_async) in &keys {
        let (cap, method) = flux_types::CapabilityIdl::names_for(*cap_id, *method_id)
            .unwrap_or_else(|| panic!("({cap_id}, {method_id}) is in the manifest"));
        assert_eq!(
            flux_types::CapabilityIdl::method_is_async(cap, method),
            Some(*is_async),
            "{cap}.{method} async flag must round-trip through the key list"
        );
    }
}

#[test]
fn opcode_all_includes_list_and_is_null() {
    // Guards against the FLUX-072 / FLUX-053 class of drift: `Opcode::ALL`
    // (the canonical opcode contract) silently omitting opcodes that the Rust
    // VM and both host VMs already implement. If any variant exists but is
    // absent from `ALL`, the native glue generator emits a table that
    // diverges from the hosts.
    let all: std::collections::BTreeSet<Opcode> = Opcode::ALL.iter().copied().collect();
    for op in [
        Opcode::ListInsert,
        Opcode::ListRemove,
        Opcode::ListClear,
        Opcode::ListRemoveItem,
        Opcode::IsNull,
    ] {
        assert!(all.contains(&op), "Opcode::ALL is missing {op:?}");
    }
}
