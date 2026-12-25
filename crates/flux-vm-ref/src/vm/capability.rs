//! The capability registry backing `CALL_CAP` (ADR-0045, unified sync/async
//! bridge) and the oracle's parity stubs. Split out of the former monolithic
//! `vm.rs` (FLUX-088); behavior is unchanged.

use flux_syntax::{SignalId, Value};

use super::signals::SignalStore;

/// A capability implementation invoked by `CALL_CAP` (ADR-0045, unified sync/async bridge).
///
/// The impl creates a result cell in `signals` and returns its [`SignalId`]:
/// - a **synchronous** method writes `Ready(value)` into the cell before returning;
/// - an **asynchronous** method leaves the cell `Pending`; the host resolves it later
///   (writing `Ready`/`Error`) which resumes any awaiting handler.
///
/// One signature serves both shapes; the VM never branches on sync-vs-async.
pub type CapabilityImpl =
    fn(cap_id: u32, method_id: u16, args: &Value, signals: &mut dyn SignalStore) -> SignalId;

/// A data-driven registry mapping `(capId, methodId)` pairs to their [`CapabilityImpl`].
///
/// Mirrors the host `CapabilityRegistry` tables (Registry.swift / CapabilityRegistry.kt);
/// the oracle uses [`CapabilityRegistry::with_parity_stubs`] so existing golden vectors (e.g.
/// `call_cap_basic`, cap 1/1 → signal 99) stay green under the v2 signal-id contract.
#[derive(Debug, Default)]
pub struct CapabilityRegistry {
    entries: Vec<(u32, u16, CapabilityImpl)>,
}

impl CapabilityRegistry {
    /// Looks up the implementation for `(cap_id, method_id)`, or `None` if unregistered
    /// (the oracle then faults with `TypeMismatch`, matching the "capability must exist" contract).
    #[must_use]
    pub fn lookup(&self, cap_id: u32, method_id: u16) -> Option<CapabilityImpl> {
        self.entries
            .iter()
            .rev()
            .find(|(c, m, _)| *c == cap_id && *m == method_id)
            .map(|(_, _, f)| *f)
    }

    /// The default oracle registry: the v1 parity stub `Camera.take` (cap 1, method 1)
    /// echoes `arg[0]` into signal 99 (already `Ready`) and returns 99.
    #[must_use]
    pub fn with_parity_stubs() -> Self {
        Self {
            entries: vec![
                (1, 1, parity_echo_99),
                // Reference async capability: returns a Pending cell (cap 2, method 99),
                // exercised by the suspend/resume bridge test.
                (2, 99, async_deferred),
            ],
        }
    }

    /// Creates an empty registry for tests that inject custom capability fakes (T-335.2).
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Registers a capability implementation for `(cap_id, method_id)`.
    ///
    /// Later registrations take precedence (mirrors the `lookup` reverse-order
    /// behavior), so fakes can shadow the parity stubs without removing them.
    pub fn register(&mut self, cap_id: u32, method_id: u16, impl_: CapabilityImpl) -> &mut Self {
        self.entries.push((cap_id, method_id, impl_));
        self
    }
}

/// v1 parity stub: `Camera.take(arg)` writes `arg[0]` into signal 99 and returns 99.
///
/// Golden `call_cap_basic` (capId=1, methodId=1) depends on this exact behavior; the
/// v2 change is that the result register receives the cell id (99) rather than the raw
/// arg, keeping the echo into signal 99 intact.
fn parity_echo_99(
    _cap_id: u32,
    _method_id: u16,
    args: &Value,
    signals: &mut dyn SignalStore,
) -> SignalId {
    let arg = match args {
        Value::Record(fields) if !fields.is_empty() => fields[0].1.clone(),
        _ => Value::Null,
    };
    signals.write(99, arg);
    // `write` resolves the cell to Ready; the returned id is the result cell.
    99
}

/// Reference async capability (cap 2, method 99): allocates a fresh result cell, marks it
/// `Pending`, and returns its id immediately. The host resolves it later via
/// `SignalStore::resolve_cell`, which resumes any awaiting handler (ADR-0045 §1). This is
/// the oracle's reference async method used to exercise the suspend/resume bridge.
fn async_deferred(
    _cap_id: u32,
    _method_id: u16,
    _args: &Value,
    signals: &mut dyn SignalStore,
) -> SignalId {
    let id = signals.allocate_cell();
    signals.mark_pending(id);
    id
}
