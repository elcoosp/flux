//! The `Hello` handshake for one client session: version + capability
//! validation, the `Init` reply, and the interned-string echo.

use std::sync::Arc;

use crate::error::Diagnostic;
use crate::server::Shared;

/// The result of one `Hello` handshake attempt: the reply frame (if any) and,
/// when the host was ACCEPTED, the server-assigned per-connection id every
/// DevTools-bound frame from this connection is tagged with (ADR-0062).
pub(super) struct HelloOutcome {
    pub(super) reply: Option<Vec<u8>>,
    pub(super) host_id: Option<u32>,
}

/// The reply half of a rejected handshake: the `Error` frame (or `None` when
/// the pipeline died) with no host id — the connection closes unrewarded.
fn rejected_outcome(reply: Option<Vec<u8>>) -> HelloOutcome {
    HelloOutcome {
        reply,
        host_id: None,
    }
}

pub(super) async fn handle_hello(bytes: &[u8], shared: &Arc<Shared>) -> HelloOutcome {
    use flux_ir_serde::{FRAME_INIT, Frame};
    let Some(hello) = Frame::from_hello_bytes(bytes) else {
        let shared = Arc::clone(shared);
        return rejected_outcome(
            blocking(move || shared.pipeline.lock().error_frame(&malformed_hello())).await,
        );
    };
    // Validate the pairing token (Appendix D §D.12.1, `flux dev --token`). When the
    // server requires a token, the host must present the exact same one; a missing
    // or mismatched token is rejected before any capability/compile work runs. An
    // unconfigured server (no token) accepts any host, preserving the open
    // localhost dev loop.
    if let Some(expected) = shared.auth_token.as_deref() {
        if !constant_time_token_eq(expected, hello.token.as_deref()) {
            return token_mismatch_outcome(shared, &hello).await;
        }
    }
    // Validate the host advertises every capability the compiled tree
    // CALL_CAPs (spec §D.12.1 / §24.4). A missing method surfaces as a clear
    // `Error` frame here, not as a silent VM fault at the first call.
    if let Some(reply) = capability_gate(shared, &hello).await {
        return rejected_outcome(Some(reply));
    }
    // Compile the reply FIRST and announce only when the handshake is actually
    // accepted (`Init`): audit C7's "only an Init reply means accepted" also
    // governs the DevTools announce, and a per-id announce map (ADR-0062) would
    // otherwise cache a phantom identity for a host that is about to be closed.
    let reply = {
        let shared = Arc::clone(shared);
        blocking(move || init_reply(&shared)).await.flatten()
    };
    if reply.as_ref().and_then(|b| b.get(5)) != Some(&FRAME_INIT) {
        return rejected_outcome(reply);
    }
    accepted_outcome(shared, &hello, reply)
}

/// Compares the presented pairing token to the expected one in constant time
/// (audit fix): string equality short-circuits at the first differing byte,
/// which over a LAN lets an attacker recover the token prefix byte-by-byte
/// via timing. A fixed-length XOR-sum over the two byte slices compares
/// everything (short-circuiting on *length* only, which is not secret — the
/// token length is fixed by the CLI parser). A missing presentation is a
/// mismatch. No new dependency required.
fn constant_time_token_eq(expected: &str, presented: Option<&str>) -> bool {
    let Some(presented) = presented else {
        return false;
    };
    let a = presented.as_bytes();
    let b = expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// The diagnostic shipped when a host's pairing token is missing or wrong.
fn token_mismatch_diagnostic() -> Diagnostic {
    Diagnostic::new(
        "handshake rejected: pairing token missing or incorrect — \
         start the dev server with the same `--token` you configured \
         the host with (or remove `--token` for an open localhost session)"
            .to_owned(),
        None,
    )
}

/// The rejected outcome for a token mismatch: logs the identity and ships the
/// token diagnostic as the `Error` reply.
async fn token_mismatch_outcome(
    shared: &Arc<Shared>,
    hello: &flux_ir_serde::HelloFrame,
) -> HelloOutcome {
    tracing::warn!(
        platform = %hello.platform,
        device = %hello.device,
        "host handshake rejected: pairing token mismatch"
    );
    let diagnostic = token_mismatch_diagnostic();
    let shared = Arc::clone(shared);
    rejected_outcome(blocking(move || shared.pipeline.lock().error_frame(&diagnostic)).await)
}

/// The capability half of the handshake: returns the `Error` reply when the
/// host fails to advertise a capability the tree CALL_CAPs, or `None` when
/// the advertisement satisfies the requirement (or the pipeline died).
async fn capability_gate(
    shared: &Arc<Shared>,
    hello: &flux_ir_serde::HelloFrame,
) -> Option<Vec<u8>> {
    let shared_req = Arc::clone(shared);
    let required = blocking(move || shared_req.pipeline.lock().required_capabilities()).await;
    let missing = match required {
        Some(required) => missing_capabilities(&hello.capabilities, &required),
        None => return None,
    };
    if missing.is_empty() {
        return None;
    }
    let diagnostic = capability_mismatch(hello, &missing);
    tracing::warn!(
        platform = %hello.platform,
        device = %hello.device,
        missing = ?missing,
        "host handshake rejected: missing required capabilities"
    );
    let shared = Arc::clone(shared);
    blocking(move || shared.pipeline.lock().error_frame(&diagnostic)).await
}

/// The accepted-handshake tail: logs the handshake, assigns the stable
/// per-connection id and announces the tagged identity to every connected
/// DevTools client so the UI can show *which* device is streaming (iOS
/// Simulator vs Android phone, etc.) and attribute every subsequent telemetry
/// frame to this connection (ADR-0062 / FLUX-061).
fn accepted_outcome(
    shared: &Arc<Shared>,
    hello: &flux_ir_serde::HelloFrame,
    reply: Option<Vec<u8>>,
) -> HelloOutcome {
    tracing::info!(
        platform = %hello.platform,
        device = %hello.device,
        version = hello.version,
        capabilities = hello.capabilities.len(),
        "host handshake"
    );
    let host_id = shared.next_host_id();
    let announce = flux_ir_serde::TaggedHostAnnounceFrame {
        version: flux_ir_serde::PROTOCOL_VERSION,
        host_id,
        platform: hello.platform.clone(),
        device: hello.device.clone(),
        capabilities: hello.capabilities.clone(),
    };
    shared.devtools_router.lock().announce_host(&announce);
    HelloOutcome {
        reply,
        host_id: Some(host_id),
    }
}

/// The `(capability, method)` names a host fails to advertise but the tree
/// requires, in stable sorted order.
pub(super) fn missing_capabilities(
    advertised: &[(String, u32, Vec<String>)],
    required: &[(u32, u16)],
) -> Vec<(String, String)> {
    let mut missing = Vec::new();
    for &(cap_id, method_id) in required {
        let Some((cap_name, method_name)) =
            crate::capability_manifest::CapabilityIdl::names_for(cap_id, method_id)
        else {
            // Unknown id: cannot be satisfied by any host. Report it plainly so
            // the author learns the id is not part of the MLP manifest.
            missing.push(("unknown".to_owned(), format!("{cap_id}.{method_id}")));
            continue;
        };
        if !crate::capability_manifest::is_satisfied(advertised, cap_name, method_name) {
            missing.push((cap_name.to_owned(), method_name.to_owned()));
        }
    }
    missing.sort_unstable();
    missing
}

/// Builds the diagnostic for a host that omits required capabilities.
pub(super) fn capability_mismatch(
    hello: &flux_ir_serde::HelloFrame,
    missing: &[(String, String)],
) -> crate::error::Diagnostic {
    let list: Vec<String> = missing
        .iter()
        .map(|(cap, method)| format!("{cap}.{method}"))
        .collect();
    crate::error::Diagnostic::new(
        format!(
            "host {} ({}) is missing required capabilities: {} — \
             hint: the app's .flux tree CALL_CAPs these, but the host only advertises {}. \
             Rebuild the host against the current stdlib/capabilities.flux, or add the \
             missing capability to the host build",
            hello.platform,
            hello.device,
            list.join(", "),
            advertised_summary(&hello.capabilities),
        ),
        None,
    )
}

/// One-line summary of what a host advertised, used in the mismatch hint.
pub(super) fn advertised_summary(advertised: &[(String, u32, Vec<String>)]) -> String {
    if advertised.is_empty() {
        return "nothing".to_owned();
    }
    advertised
        .iter()
        .map(|(name, _v, feats)| {
            if feats.is_empty() {
                name.clone()
            } else {
                format!("{name}({})", feats.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Runs `work` on Tokio's blocking pool, returning `None` if the pool task was
/// cancelled (server shutdown).
pub(super) async fn blocking<T, F>(work: F) -> Option<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::debug!(%error, "blocking pipeline task did not complete");
            None
        }
    }
}

/// Builds the handshake reply: the retained tree's `Init`, or an `Error` frame
/// when the project does not currently compile (spec §D.12.2 / §D.12.3).
pub(super) fn init_reply(shared: &Arc<Shared>) -> Option<Vec<u8>> {
    let mut pipeline = shared.pipeline.lock();
    if !pipeline.has_tree() {
        if let Err(diagnostic) = pipeline.compile() {
            return Some(pipeline.error_frame(&diagnostic));
        }
    }
    pipeline.init_frame()
}

/// The diagnostic shipped when a host frame claims to be `Hello` but does not
/// decode at this protocol version.
pub(super) fn malformed_hello() -> Diagnostic {
    Diagnostic::new(
        format!(
            "malformed handshake frame: expected a Hello frame at protocol version {} \
             — hint: rebuild the host app against this dev server",
            flux_ir_serde::PROTOCOL_VERSION
        ),
        None,
    )
}
