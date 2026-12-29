---
id: FLUX-034
status: done
lane: LANE-R
phase: "Phase 8"
blocked_by:
  - FLUX-023
labels:
  - dx
  - test
  - ecosystem
source: CHANGELOG.md §PRD-R (deferred: "the headless .flux app testing framework (reusing flux-parity)")
related_adrs: []
---

# FLUX-034: Headless `.flux` app testing framework (reusing flux-parity)

- **Lane:** LANE-R (Phase 8)
- **Depends on:** FLUX-023 (dev/release parity harness)
- **Source:** `CHANGELOG.md` §PRD-R deferred + roadmap §9

## Problem Statement

Roadmap §9 wants "a testing framework for `.flux` apps: component-level tests that
run against the dev VM headlessly." There is a parity harness (`flux-parity`) but
no user-facing app-test API.

## Solution

Expose a user-facing test API on top of `flux-parity`: render a component against
the reference VM headlessly, assert on its shadow tree / emitted signals. Ship as
`flux test` (or a `#[flux_test]` harness) reusing `flux-parity`'s trace diffing.

## Implementation Decisions

- Reuses `flux-parity` (no new VM); the dev VM is the oracle.
- Assertions read the shadow tree / signal graph, not pixels.

## Testing Decisions

- A sample `.flux` component test asserts a signal updates after a synthetic tap.

## Out of Scope

- The package registry (already shipped in PRD-R), crash reporting (FLUX-035).

## Status (2026-12-29) — `flux test` shipped, the row is fully landed

The library half (this file's original closure) shipped as
`flux_parity::harness` but the row's headline deliverable — "Ship as
`flux test`" — was still missing: the CLI had no `test` subcommand, and the
harness's `run_tap` required caller-supplied ISA bytes because the harness
discarded the lowered IR (its "no `.flux → ISA` lowering pass yet" comment was
stale — `flux-ir` has compiled every handler body to Appendix-E bytecode since
the audit fixes).

This session closed both halves:

- **`flux test` CLI** (`crates/flux-cli/src/test.rs` + `Command::Test`): runs
  `<root>/tests/<stem>.test.flux` + `<stem>.test.json` pairs (or explicit
  paths), prints `PASS`/`FAIL` per test plus a summary, exits non-zero when
  any test fails. The spec declares taps (`node`/`verb`/`times`) and
  expectations (signal-name → value, shadow-tree `contains`/`count`).
- **Real tap seam** (`flux_parity::ComponentUnderTest::tap`): the harness now
  keeps the lowered IR and a signal store seeded from the real `state_seed`;
  a tap resolves the verb through the real canonical
  `flux_ir::prop_index_for_name` mapping, finds the node's
  `Value::HandlerRef` prop, and dispatches the REAL compiled handler bytecode
  on the reference VM — no hand-written ISA anywhere. `signal(name)` resolves
  user-written names through the new `LoweredIr::signal_decls`.
- **`LoweredIr::signal_decls`** (`crates/flux-ir`): the lowering now ships the
  named `state`/`derived` declarations alongside `state_seed`, threaded
  through the dev-server merge, so signal-name resolution has a single
  authority (the lowering) instead of positional AST reconstruction.
- Example: `examples/counter-test/` — `cargo run -p flux-cli -- test --root
  examples/counter-test` → `PASS counter`.
- Verification: `cargo test -p flux-cli --test test_command --test
  flux_test_failure_paths` (13 tests: the acceptance row — one tap updates
  `count` 0→1 through the real CLI — plus multi-tap state threading, string
  signals via the real string table, shadow-tree assertions, default
  discovery, and the failure paths: mismatch exits non-zero with reasons,
  missing/malformed spec, verbless node, nothing-to-run); `cargo test -p
  flux-parity --test headless_app_test` (8 tests, 4 new tap tests through the
  real lowering); `cargo test -p flux-ir --test lower signal_decls`.
