//! Wire-client unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;
use flux_ir_serde::TelemetryEvent;
use flux_syntax::{NodeId, SignalId, Value};

fn sample_frame() -> Vec<u8> {
    let events = vec![
        TelemetryEvent::VmStep {
            bytecode_offset: 12,
            opcode: 0x05,
            registers: Box::new([const { Value::Null }; 16]),
            gas_remaining: 100,
        },
        TelemetryEvent::SignalWrite {
            signal_id: SignalId::from(1u32),
            old_value: Value::Null,
            new_value: Value::Int(7),
            triggered_effect_ids: vec![],
        },
        TelemetryEvent::ViewMutation {
            node_id: NodeId::from(3u32),
            native_view_id: 0,
            parent_id: NodeId::from(0u32),
            mutation_kind: 0,
            frame: None,
            component_name: "Test".to_string(),
        },
    ];
    let enriched: Vec<EnrichedTelemetryEvent> = events.into_iter().map(enrich_telemetry).collect();
    EnrichedTelemetryFrame {
        version: flux_ir_serde::PROTOCOL_VERSION,
        event_count: enriched.len() as u16,
        events: enriched,
    }
    .to_bytes()
}

#[test]
fn ingest_message_feeds_state() {
    let state = DevToolsState::new();
    let bytes = sample_frame();
    let msg = Message::Binary(bytes.into());
    let n = ingest_message(&state, &msg);
    assert_eq!(n, 3);
    assert_eq!(state.timeline_len(), 3);
    assert_eq!(state.vm_state().bytecode_offset, Some(12));
}

#[test]
fn ingest_ignores_non_binary() {
    let state = DevToolsState::new();
    assert_eq!(ingest_message(&state, &Message::Text("ping".into())), 0);
    assert_eq!(state.timeline_len(), 0);
}

#[test]
fn encode_command_is_decodable() {
    let bytes = encode_command(
        9,
        DebugCommand::SetBreakpoint {
            bytecode_offset: 512,
        },
    );
    let decoded = DebugCommandFrame::from_bytes(&bytes).expect("command decodes");
    assert_eq!(decoded.command_id, 9);
    assert_eq!(
        decoded.command,
        DebugCommand::SetBreakpoint {
            bytecode_offset: 512
        }
    );
}

#[test]
fn ingest_network_frame_feeds_network_log() {
    // FLUX-060: an enriched telemetry frame carrying a NetworkRequest +
    // NetworkResponse must reach DevToolsState's network log via the single
    // ingest path, so the network inspector shows real HTTP traffic.
    let events = vec![
        TelemetryEvent::NetworkRequest {
            request_id: 4,
            method: "GET".to_string(),
            url: "https://api.example.com/ping".to_string(),
            body: None,
            capability_id: 14,
        },
        TelemetryEvent::NetworkResponse {
            request_id: 4,
            status_code: 200,
            latency_ms: 31,
            body: Some("pong".to_string()),
            result_kind: 1,
        },
    ];
    let enriched: Vec<EnrichedTelemetryEvent> = events.into_iter().map(enrich_telemetry).collect();
    let frame = EnrichedTelemetryFrame {
        version: flux_ir_serde::PROTOCOL_VERSION,
        event_count: enriched.len() as u16,
        events: enriched,
    }
    .to_bytes();

    let state = DevToolsState::new();
    let n = ingest_message(&state, &Message::Binary(frame.into()));
    assert_eq!(n, 2);
    let snap = state.network_snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].method, "GET");
    assert_eq!(snap[0].status_code, Some(200));
    assert_eq!(snap[0].latency_ms, Some(31));
}

/// Proves the DevTools data path end-to-end without a display: a local
/// WebSocket server emits one enriched telemetry frame; the client connects
/// and the ingest loop feeds it into `DevToolsState`. This is the headless
/// equivalent of launching the app against a running dev server (PRD-P
/// "ship it, not scaffold it" — the connect + ingest path is verified).
#[tokio::test]
async fn ingest_loop_pulls_from_live_server() {
    use futures_util::SinkExt;
    use futures_util::StreamExt;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    // Build one enriched telemetry frame (mirrors what the dev server sends).
    let events = vec![TelemetryEvent::SignalWrite {
        signal_id: SignalId::from(7u32),
        old_value: Value::Null,
        new_value: Value::Int(3),
        triggered_effect_ids: vec![],
    }];
    let enriched: Vec<EnrichedTelemetryEvent> = events.into_iter().map(enrich_telemetry).collect();
    let frame = EnrichedTelemetryFrame {
        version: flux_ir_serde::PROTOCOL_VERSION,
        event_count: enriched.len() as u16,
        events: enriched,
    }
    .to_bytes();

    // Start a server that sends the frame then closes.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (sock, _) = listener.accept().await.expect("accept");
        let ws = accept_async(sock).await.expect("accept ws");
        let (mut w, _) = ws.split();
        w.send(tokio_tungstenite::tungstenite::Message::Binary(
            frame.into(),
        ))
        .await
        .expect("send frame");
    });

    // Connect the real client and run the ingest loop.
    let state = Arc::new(DevToolsState::new());
    let stream = connect(&addr.to_string()).await.expect("client connect");
    let ingest = state.clone();
    let handle = tokio::spawn(async move {
        let _ = run_ingest_loop(stream, ingest).await;
    });
    // Give the loop a moment to receive and apply the frame.
    for _ in 0..50 {
        if state.timeline_len() >= 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    handle.abort();
    assert!(
        state.timeline_len() >= 1,
        "DevTools must ingest the frame the server sent"
    );
    assert_eq!(state.vm_state().bytecode_offset, None);
}

// ── FLUX-061 multi-device tagged frames (ADR-0062) ──────────────────────────
//
// The row's Testing Decision: "A test with two mock hosts asserts both
// streams are rendered independently." The mock hosts here are the two real
// server frame encodings (`0x14` TaggedHostAnnounce + `0x13` TaggedTelemetry,
// ADR-0062) driven through the real decode/ingest seam — no display.

use flux_ir_serde::{TaggedHostAnnounceFrame, TaggedTelemetryFrame};

/// Two hosts announcing the SAME identity (two identical simulators) with
/// distinct server-assigned ids must yield two independent sessions — the
/// identity alone cannot disambiguate them, the id can.
#[test]
fn tagged_announces_keep_same_identity_hosts_distinct() {
    let state = DevToolsState::new();
    for (id, platform, device) in [(7u32, "ios", "iPhone17,1"), (9u32, "ios", "iPhone17,1")] {
        let announce = TaggedHostAnnounceFrame {
            version: flux_ir_serde::PROTOCOL_VERSION,
            host_id: id,
            platform: platform.to_string(),
            device: device.to_string(),
            capabilities: Vec::new(),
        };
        let msg = Message::Binary(announce.to_bytes().into());
        ingest_message(&state, &msg);
    }
    assert_eq!(state.host_keys().len(), 2, "one session per connection");
}

/// Interleaved tagged telemetry must land in its own host's session — the
/// FLUX-061 keying "by the `EnrichedTelemetryEvent` source", replacing the
/// most-recent-announce approximation. The third event arrives on host 7
/// AFTER host 9 streamed: attribution must not follow the announcer.
#[test]
fn tagged_telemetry_routes_to_its_own_host_session() {
    let state = DevToolsState::new();
    let announce = |id: u32| {
        TaggedHostAnnounceFrame {
            version: flux_ir_serde::PROTOCOL_VERSION,
            host_id: id,
            platform: "ios".to_string(),
            device: "iPhone17,1".to_string(),
            capabilities: Vec::new(),
        }
        .to_bytes()
    };
    let tagged = |id: u32, event: EnrichedTelemetryEvent| {
        TaggedTelemetryFrame {
            version: flux_ir_serde::PROTOCOL_VERSION,
            host_id: id,
            event_count: 1,
            events: vec![event],
        }
        .to_bytes()
    };
    let vm_step = |offset: u32| EnrichedTelemetryEvent::VmStep {
        bytecode_offset: offset,
        opcode: 0x01,
        registers: Box::new([const { Value::Null }; 16]),
        gas_remaining: 500,
        source_span: None,
    };
    let signal_write = |sig: u32| EnrichedTelemetryEvent::SignalWrite {
        signal_id: SignalId::from(sig),
        old_value: Value::Null,
        new_value: Value::Int(1),
        triggered_effect_ids: vec![],
        source_span: None,
    };

    ingest_message(&state, &Message::Binary(announce(7).into()));
    ingest_message(&state, &Message::Binary(announce(9).into()));
    ingest_message(&state, &Message::Binary(tagged(7, signal_write(1)).into()));
    ingest_message(&state, &Message::Binary(tagged(9, signal_write(2)).into()));
    ingest_message(&state, &Message::Binary(tagged(7, vm_step(77)).into()));

    assert_eq!(state.host_keys().len(), 2);
    let key_7 = state
        .host_keys()
        .into_iter()
        .find(|k| k.id == Some(7))
        .expect("session for host id 7");
    let key_9 = state
        .host_keys()
        .into_iter()
        .find(|k| k.id == Some(9))
        .expect("session for host id 9");
    let session_7 = state.session_state(&key_7).expect("session 7");
    let session_9 = state.session_state(&key_9).expect("session 9");
    assert_eq!(session_7.timeline_len(), 2, "host 7's two events");
    assert_eq!(session_9.timeline_len(), 1, "host 9's one event");
    // The VmStep went to host 7 even though host 9 announced/streamed last.
    assert_eq!(session_7.vm_state().bytecode_offset, Some(77));
    assert_eq!(session_9.vm_state().bytecode_offset, None);
    // Same identity on both connections: labels stay disambiguated by id.
    assert_ne!(key_7.label(), key_9.label());
}
