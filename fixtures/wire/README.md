# Wire fixtures (FLUX-083, ADR-0059)

Binary wire frames shared across the three host decoders (Rust `flux-ir-serde`,
Kotlin `FrameDeserializer`, Swift `FrameDeserializer`), so they stay in
lockstep on both the **`PROTOCOL_VERSION` fail-closed** path (FLUX-050 /
ADR-0056) and the **v2 → v3 decoder fallback** path (ADR-0059).

## Fixture set

| File | Protocol | Purpose |
|---|---|---|
| `init_v2.bin`             | 2 | Legacy full-tree Init; decoder v2 fallback coverage |
| `delta_v2.bin`            | 2 | Legacy patch delta; decoder v2 fallback coverage |
| `init_v3.bin`             | 3 | Current full-tree Init (u32 length prefixes) |
| `delta_v3.bin`            | 3 | Current patch delta |
| `unsupported-version.bin` | 4 | Fail-closed version rejection |

The v2 and v3 pairs share **identical structural content** — the only
differences are the header version byte and the widened `u32` length prefixes
introduced by ADR-0059. Any unexpected byte divergence between v2 and v3
pairs indicates encoder drift.

## Regenerating

```sh
cargo run -p flux-ir-serde --example dump_fixtures
```

## Running the gate (T-507)

```sh
bash scripts/wire-fixtures-gate.sh
```

runs the fixtures through every decoder whose toolchain is present and skips
the missing ones (the minimal-runner mode). The release gate runs the same
script with `--require-all`, which **fails closed**: every decoder leg must
run — a skip (e.g. a toolchain that vanished from the runner image) is a gate
failure, not a pass. That is the machine-enforced form of the T-507 exit
criterion, "the three-decoder gate runs without skips", and it is wired into
`release-gate.yml` as the `wire-fixture-gate` job (macOS runner: Rust +
Kotlin/Gradle + Swift/Xcode all present).

The decoder probes are overridable for hermetic environments via
`FLUX_GATE_CARGO`, `FLUX_GATE_GRADLE`, and `FLUX_GATE_XCODEBUILD` (absolute
tool paths). The fail-closed decision itself is unit-tested in
`crates/flux-ir-serde/tests/wire_fixtures_gate.rs`.
