//! Tests extracted from the parent module (see `#[cfg(test)] mod tests;`
//! in the parent file) to keep production files within the 300-line limit.

use super::*;

fn decode(bytes: &[u8]) -> ResumeFrame {
    ResumeFrame::from_bytes(bytes).expect("valid resume frame")
}

#[test]
fn suspension_then_completion_resumes_the_parked_handler() {
    let mut bridge = AsyncBridge::new();
    let parked = bridge.park(AwaitSuspendFrame::new(4, 77, 32)).unwrap();
    assert!(
        parked.is_none(),
        "no value yet, so the handler stays parked"
    );
    assert_eq!(bridge.parked_len(), 1);
    assert_eq!(bridge.resume_ip(77), Some(32));

    let bytes = bridge.settle(77, Value::Int(9)).expect("resumes");
    let frame = decode(&bytes);
    assert_eq!(frame.handler_id, 4);
    assert_eq!(frame.cell, 77);
    assert_eq!(frame.value, Value::Int(9));
    assert!(!frame.is_error);
    assert_eq!(bridge.parked_len(), 0, "the suspension is consumed");
}

#[test]
fn completion_before_suspension_still_resumes() {
    // A capability that resolves faster than the host reports its suspension
    // must not deadlock the handler.
    let mut bridge = AsyncBridge::new();
    assert!(bridge.settle(5, Value::Bool(true)).is_none());
    let bytes = bridge
        .park(AwaitSuspendFrame::new(2, 5, 16))
        .unwrap()
        .expect("the early value resumes the handler immediately");
    let frame = decode(&bytes);
    assert_eq!(frame.handler_id, 2);
    assert_eq!(frame.value, Value::Bool(true));
    assert_eq!(bridge.parked_len(), 0);
}

#[test]
fn error_completion_resumes_down_the_error_path() {
    let mut bridge = AsyncBridge::new();
    let _ = bridge.park(AwaitSuspendFrame::new(1, 3, 8)).unwrap();
    let bytes = bridge.settle_error(3, Value::Int(-1)).expect("resumes");
    assert!(decode(&bytes).is_error);
}

#[test]
fn a_cell_resumes_at_most_once() {
    let mut bridge = AsyncBridge::new();
    let _ = bridge.park(AwaitSuspendFrame::new(1, 3, 8)).unwrap();
    assert!(bridge.settle(3, Value::Null).is_some());
    assert!(
        bridge.settle(3, Value::Null).is_none(),
        "a second completion must not re-resume the same continuation"
    );
}

#[test]
fn independent_cells_do_not_cross_resume() {
    let mut bridge = AsyncBridge::new();
    let _ = bridge.park(AwaitSuspendFrame::new(1, 10, 4)).unwrap();
    let _ = bridge.park(AwaitSuspendFrame::new(2, 20, 8)).unwrap();
    let bytes = bridge.settle(20, Value::Int(1)).expect("resumes");
    assert_eq!(decode(&bytes).handler_id, 2);
    assert_eq!(bridge.parked_len(), 1, "cell 10 is still parked");
}

#[test]
fn wire_bytes_are_decoded_and_parked() {
    let mut bridge = AsyncBridge::new();
    let bytes = AwaitSuspendFrame::new(6, 60, 24).to_bytes();
    assert!(bridge.on_await_suspend(&bytes).expect("decodes").is_none());
    assert_eq!(bridge.resume_ip(60), Some(24));
}

#[test]
fn malformed_suspension_is_an_error_not_a_silent_drop() {
    let mut bridge = AsyncBridge::new();
    assert!(bridge.on_await_suspend(&[0, 1, 2]).is_err());
    assert_eq!(bridge.parked_len(), 0);
}

#[test]
fn clear_early_drops_stale_completions() {
    let mut bridge = AsyncBridge::new();
    // A completion arrives before any suspension is reported.
    assert!(bridge.settle(5, Value::Int(42)).is_none());
    assert_eq!(bridge.parked_len(), 0);
    // The stale `early` value is discarded on session end.
    bridge.clear_session();
    // A new session reporting the suspension must NOT resume from the
    // stale value.
    assert!(
        bridge
            .park(AwaitSuspendFrame::new(9, 5, 0))
            .unwrap()
            .is_none()
    );
    assert_eq!(bridge.parked_len(), 1);
}

/// Round-18: a second `AwaitSuspend` for a cell already parked under a
/// *different* handler must error, not silently overwrite the first
/// handler's `resume_ip` (which would deadlock that handler when the cell
/// eventually settles, since the emitted `Resume` would target the second).
/// Re-sending for the *same* handler is a legitimate retransmit and stays
/// idempotent.
#[test]
fn duplicate_park_for_a_different_handler_errors_not_overwrites() {
    let mut bridge = AsyncBridge::new();

    // First handler A parks on cell 5 with resume_ip 11.
    let first = bridge
        .park(AwaitSuspendFrame::new(10, 5, 11))
        .expect("first park ok");
    assert!(first.is_none(), "no early value yet, so A stays parked");
    assert_eq!(bridge.resume_ip(5), Some(11));

    // Handler B tries the same cell with a different resume_ip -> error,
    // and the original entry (handler A, resume_ip 11) is untouched.
    let collision = bridge.park(AwaitSuspendFrame::new(11, 5, 99));
    assert!(
        collision.is_err(),
        "a different handler on the same cell must be rejected, not silently overwrite"
    );
    assert_eq!(
        bridge.resume_ip(5),
        Some(11),
        "the original handler's resume_ip must be preserved after a rejected duplicate"
    );
    assert_eq!(
        bridge.parked_len(),
        1,
        "no entry was added by the rejected park"
    );

    // Same-handler retransmit is idempotent: Ok(None), entry unchanged.
    let retransmit = bridge
        .park(AwaitSuspendFrame::new(10, 5, 11))
        .expect("same-handler retransmit ok");
    assert!(retransmit.is_none(), "retransmit stays parked");
    assert_eq!(bridge.resume_ip(5), Some(11));
    assert_eq!(bridge.parked_len(), 1);
}
