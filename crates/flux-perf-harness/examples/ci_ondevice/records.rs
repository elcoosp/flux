//! MetricRecord collection loading for `ci_ondevice`.
//!
//! Split out of the former single-file example (FLUX-088): this module owns
//! the one parsing responsibility — turning a collected records file into
//! [`MetricRecord`]s. It accepts either a single JSON array of records or
//! newline-delimited JSON objects (one per line, as the host tests print),
//! and tolerates the host `RENDER_PERF … json={…}` printer lines by
//! extracting the first balanced `{…}` payload.

use std::fs;

use flux_perf_harness::metric::MetricRecord;

/// Reads `MetricRecord` JSON from `path`. Accepts either a single JSON array of
/// records or newline-delimited JSON objects (one per line, as the host tests
/// print). Returns every record found.
pub(crate) fn load_records(path: &str) -> Result<Vec<MetricRecord>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("reading {path}: {e}"))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    // Try a JSON array first; fall back to newline-delimited objects.
    if let Ok(records) = serde_json::from_str::<Vec<MetricRecord>>(trimmed) {
        return Ok(records);
    }
    let mut out = Vec::new();
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // Tolerate the host `RENDER_PERF … json={…}` print form by extracting the
        // first balanced `{…}` payload.
        let payload = if let Some(start) = line.find('{') {
            let rest = &line[start..];
            match extract_balanced(rest) {
                Some(p) => p,
                None => line.to_string(),
            }
        } else {
            line.to_string()
        };
        match serde_json::from_str::<MetricRecord>(payload.as_str()) {
            Ok(r) => out.push(r),
            Err(e) => return Err(format!("parsing record from {path}: {e}")),
        }
    }
    Ok(out)
}

/// Extracts the first balanced `{…}` substring from `s` (ignoring string content
/// so embedded braces inside JSON strings don't confuse the scan).
fn extract_balanced(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut end = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' => in_str = !in_str,
            b'{' if !in_str => {
                depth += 1;
            }
            b'}' if !in_str => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    end.map(|e| s[..e].to_string())
}
