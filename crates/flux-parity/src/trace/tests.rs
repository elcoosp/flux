//! Trace-diff unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;

#[test]
fn phase_parsing_bounds() {
    assert_eq!(Phase::new(1), Some(Phase(1)));
    assert_eq!(Phase::new(3), Some(Phase(3)));
    assert_eq!(Phase::new(0), None);
    assert_eq!(Phase::new(4), None);
    assert_eq!("2".parse::<Phase>().unwrap(), Phase(2));
    assert!("9".parse::<Phase>().is_err());
}

#[test]
fn phase_from_filename_variants() {
    assert_eq!(
        phase_from_filename(Path::new("counter_1000.p1.jsonl")),
        Some(Phase(1))
    );
    assert_eq!(
        phase_from_filename(Path::new("a/b/noop_dispatch.p3.jsonl")),
        Some(Phase(3))
    );
    assert_eq!(phase_from_filename(Path::new("scenario.jsonl")), None);
    assert_eq!(phase_from_filename(Path::new("x.p9.jsonl")), None);
}

#[test]
fn canonicalizes_key_order_and_span() {
    let f = Frame::canonicalize(
            1,
            r#"{"phase":1,"event":"mark","span":"flux://m#L1","kind":"state","node":"n1","signal":"s1"}"#,
        )
        .unwrap();
    // Keys are sorted; span is dropped because it is platform-specific.
    assert_eq!(
        f.canonical,
        r#"{"event":"mark","kind":"state","node":"n1","phase":1,"signal":"s1"}"#
    );
}

#[test]
fn identical_traces_compare_equal() {
    let a = load_trace_str(
        "{\"event\":\"mark\",\"node\":\"n1\"}\n{\"event\":\"mark\",\"node\":\"n2\"}\n",
    )
    .unwrap();
    let b = load_trace_str(
        "{\"node\":\"n1\",\"event\":\"mark\"}\n{\"node\":\"n2\",\"event\":\"mark\"}\n",
    )
    .unwrap();
    assert!(compare(&a, &b).is_ok());
}

#[test]
fn differing_value_diverges() {
    let a = load_trace_str("{\"event\":\"mark\",\"node\":\"n1\"}").unwrap();
    let b = load_trace_str("{\"event\":\"mark\",\"node\":\"n2\"}").unwrap();
    let err = compare(&a, &b).unwrap_err();
    assert_eq!(err.left_line, 1);
    assert_eq!(err.left.as_deref(), Some(r#"{"event":"mark","node":"n1"}"#));
    assert_eq!(
        err.right.as_deref(),
        Some(r#"{"event":"mark","node":"n2"}"#)
    );
}

#[test]
fn length_mismatch_diverges() {
    let a = load_trace_str("{\"event\":\"a\"}\n{\"event\":\"b\"}").unwrap();
    let b = load_trace_str("{\"event\":\"a\"}").unwrap();
    let err = compare(&a, &b).unwrap_err();
    assert_eq!(err.left_line, 2);
    assert_eq!(err.right, None);
}

#[test]
fn empty_right_trace_renders_divergence_without_panicking() {
    // Audit fix: `Divergence::render` computed `right.len() - 1`, which
    // underflowed on an EMPTY right trace — `diff_traces` on
    // `x.jsonl empty.jsonl` panicked (usize overflow / index OOB) instead
    // of reporting the divergence.
    let left = load_trace_str(
        "{\"event\":\"mark\",\"node\":\"n1\"}\n{\"event\":\"mark\",\"node\":\"n2\"}\n",
    )
    .unwrap();
    let right = load_trace_str("").unwrap();
    let err = compare(&left, &right).unwrap_err();
    // Must produce a report, not panic.
    let report = err.render(&left, &right);
    assert!(
        report.contains("trace divergence at line 1"),
        "report must name the divergence line: {report}"
    );
    assert!(
        report.contains("<end of trace>"),
        "empty right trace must render as `<end of trace>`: {report}"
    );

    // The full file-based path (`flux trace diff`) surfaces the same
    // divergence as a `TraceError::Divergence`, not a panic.
    let dir = std::env::temp_dir();
    let left_path = dir.join(format!("flux_trace_left_{}.jsonl", std::process::id()));
    let right_path = dir.join(format!("flux_trace_empty_{}.jsonl", std::process::id()));
    std::fs::write(&left_path, "{\"event\":\"mark\",\"node\":\"n1\"}\n").unwrap();
    std::fs::write(&right_path, "").unwrap();
    let result = diff_traces(&left_path, &right_path);
    assert!(
        matches!(result, Err(TraceError::Divergence(_))),
        "empty right trace must yield a divergence, got {result:?}"
    );
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("trace divergence"),
        "rendered report must be carried in the error: {msg}"
    );
    let _ = std::fs::remove_file(&left_path);
    let _ = std::fs::remove_file(&right_path);
}
