//! Debug-bridge unit tests, moved verbatim from the monolith (FLUX-088).

use flux_ir_serde::{TaggedHostAnnounceFrame, TaggedTelemetryFrame, TelemetryEvent};
use futures_util::StreamExt;
use tokio::sync::mpsc;

use super::*;
use flux_ir_serde::PROTOCOL_VERSION;

fn sample_event() -> TelemetryEvent {
    TelemetryEvent::VmStep {
        bytecode_offset: 0,
        opcode: 0x01,
        registers: Box::new([const { flux_syntax::Value::Null }; 16]),
        gas_remaining: 1000,
    }
}

#[test]
fn enrich_unknown_ids_yields_none() {
    let map = SourceMap::default();
    let enriched = enrich(&sample_event(), &map);
    match enriched {
        EnrichedTelemetryEvent::VmStep { source_span, .. } => assert_eq!(source_span, None),
        _ => panic!("expected VmStep"),
    }
}

#[test]
fn router_broadcasts_to_subscribers() {
    let (host_tx, _host_rx) = mpsc::channel(1024);
    let mut router = DevToolsRouter::new(SourceMap::default(), host_tx);
    let mut rx = router.subscribe_devtools();
    assert_eq!(router.route_telemetry(&sample_event(), Some(5)), 1);
    // The subscriber received the enriched event, tagged with its host id.
    let (host_id, got) = rx.try_recv().expect("event should be delivered");
    assert_eq!(host_id, 5, "the originating host id travels with the event");
    match got {
        EnrichedTelemetryEvent::VmStep {
            bytecode_offset, ..
        } => assert_eq!(bytecode_offset, 0),
        _ => panic!("expected VmStep"),
    }
}

#[test]
fn router_tags_untagged_telemetry_with_the_no_identity_id() {
    // Server-originated events (e.g. perf records from the watcher) arrive
    // with no host identity; ADR-0062 stamps them `0` so the client can
    // route them to its active session like the legacy path.
    let (host_tx, _host_rx) = mpsc::channel(1024);
    let mut router = DevToolsRouter::new(SourceMap::default(), host_tx);
    let mut rx = router.subscribe_devtools();
    assert_eq!(router.route_telemetry(&sample_event(), None), 1);
    let (host_id, _) = rx.try_recv().expect("event should be delivered");
    assert_eq!(host_id, flux_ir_serde::UNTAGGED_HOST_ID);
}

#[test]
fn router_drops_disconnected_clients() {
    let (host_tx, _host_rx) = mpsc::channel(1024);
    let mut router = DevToolsRouter::new(SourceMap::default(), host_tx);
    let _rx = router.subscribe_devtools();
    drop(_rx); // simulate disconnect
    assert_eq!(router.route_telemetry(&sample_event(), None), 0);
}

#[test]
fn router_broadcasts_perf_record_to_subscribers() {
    // A `PerfRecord` telemetry event (FLUX-059) must route to subscribers just
    // like any other telemetry event, so DevTools can render it as a flamegraph
    // lane. The record JSON is carried verbatim.
    let (host_tx, _host_rx) = mpsc::channel(1024);
    let mut router = DevToolsRouter::new(SourceMap::default(), host_tx);
    let mut rx = router.subscribe_devtools();
    let json = "{\"scenario\":\"loopback-e2e\",\"kind\":\"save-to-photon\",\"tree_size\":50,\"samples\":[{\"latency\":42.0}]}";
    assert_eq!(
        router.route_telemetry(&TelemetryEvent::perf_record(json), None),
        1
    );
    let (host_id, got) = rx.try_recv().expect("perf record delivered");
    assert_eq!(host_id, flux_ir_serde::UNTAGGED_HOST_ID);
    match got {
        EnrichedTelemetryEvent::PerfRecord { json: delivered } => {
            assert_eq!(delivered, json);
        }
        _ => panic!("expected PerfRecord"),
    }
}

#[test]
fn source_map_from_empty_ir_is_empty() {
    // A freshly defaulted map resolves nothing.
    let map = SourceMap::default();
    assert_eq!(map.span_for_node_id(flux_syntax::NodeId::from(1u32)), None);
    assert_eq!(map.span_for_bytecode_offset(0), None);
    let _ = PROTOCOL_VERSION;
}

// Proves the full host -> server -> DevTools-client data path over a real
// WebSocket: a host client sends a raw Telemetry frame, the server enriches
// it, and a subscribed DevTools client receives the enriched frame. This is
// the wire contract the iOS/Android bridges rely on (without needing the
// gpui desktop UI, which is nightly-gated).
/// Production trust model (audit §6.1, batch 8): host telemetry arrives on
/// the **patch channel** (`:7331`, `serve_client`), which forwards it into
/// the shared `DevToolsRouter`; DevTools clients subscribe to the
/// **DevTools endpoint** (`:7333`, `serve_devtools`) and receive the
/// enriched broadcast. Before the batch-8 change, this test connected a
/// "host" directly to the DevTools endpoint and expected its telemetry to
/// be rebroadcast — the exact behavior that was removed because any
/// unauthenticated DevTools client could spoof telemetry into another
/// session. The test now exercises the correct production contract:
/// DevTools subscribes, host telemetry is routed via the router, DevTools
/// receives the enriched frame.
#[tokio::test]
async fn host_telemetry_reaches_devtools_client() {
    use tokio_tungstenite::connect_async;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    // Fixed ephemeral-range port for the test endpoint. A probe/rebind race
    // with `serve_devtools` (which binds the same addr itself) would hang
    // the clients, so we use a stable port and let the server own the bind.
    let addr: std::net::SocketAddr = "127.0.0.1:17399".parse().unwrap();

    let (host_tx, _host_rx) = mpsc::channel(1024);
    let source_map = SourceMap::default();
    let test_router = std::sync::Arc::new(parking_lot::Mutex::new(DevToolsRouter::new(
        source_map, host_tx,
    )));
    let router_for_spawn = test_router.clone();
    tokio::spawn(async move { serve_devtools(addr, router_for_spawn, None).await });
    // Give the accept loop a moment to bind.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // DevTools client subscribes (this is the ONLY thing a DevTools
    // client is allowed to do from the trust model's perspective).
    let url = format!("ws://{addr}/devtools");
    let devtools_req = url.into_client_request().unwrap();
    let (mut devtools_ws, _) = connect_async(devtools_req).await.unwrap();

    // Simulate the patch channel's action on receiving host telemetry:
    // `serve_client` calls `router.route_telemetry(&event, host_id)` for each
    // event in the inbound frame. That's the exact call we make here (id 7 =
    // the simulated host connection's ADR-0062 tag).
    let _ = test_router.lock().route_telemetry(&sample_event(), Some(7));

    // DevTools client: receives the enriched frame (broadcast by the
    // router to every subscribed client).
    let msg = tokio::time::timeout(std::time::Duration::from_secs(2), devtools_ws.next())
        .await
        .expect("devtools client must receive the broadcast within 2s")
        .unwrap()
        .unwrap();

    let bytes = match msg {
        tokio_tungstenite::tungstenite::Message::Binary(b) => b,
        other => panic!("expected binary telemetry frame, got {other:?}"),
    };
    let enriched = TaggedTelemetryFrame::from_bytes(&bytes).expect("decodes tagged frame");
    assert_eq!(
        enriched.host_id, 7,
        "the frame carries its origin (ADR-0062)"
    );
    assert_eq!(enriched.events.len(), 1);
    match &enriched.events[0] {
        EnrichedTelemetryEvent::VmStep {
            bytecode_offset, ..
        } => assert_eq!(*bytecode_offset, 0),
        other => panic!("expected enriched VmStep, got {other:?}"),
    }
}

// Proves a DevTools client that subscribes AFTER the host announced still
// receives the host identity (FLUX-039 regression): the router caches the
// last `HostAnnounceFrame` and replays it on-connect, so the UI shows the
// device instead of a permanent "awaiting host…".
#[tokio::test]
async fn host_announce_replayed_to_late_devtools_client() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::{connect_async, tungstenite::Message};

    let addr: std::net::SocketAddr = "127.0.0.1:17400".parse().unwrap();
    let (host_tx, _host_rx) = mpsc::channel(1024);
    let test_router = std::sync::Arc::new(parking_lot::Mutex::new(DevToolsRouter::new(
        SourceMap::default(),
        host_tx,
    )));
    tokio::spawn({
        let r = test_router.clone();
        async move { serve_devtools(addr, r, None).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // Host announces BEFORE any DevTools client connects (id 5, ADR-0062).
    let announce = TaggedHostAnnounceFrame {
        version: PROTOCOL_VERSION,
        host_id: 5,
        platform: "ios".into(),
        device: "iPhone17,1".into(),
        capabilities: vec![],
    };
    test_router.lock().announce_host(&announce);

    // DevTools client connects afterwards — must still get the announce.
    let url = format!("ws://{addr}/devtools");
    let req = url.into_client_request().unwrap();
    let (mut devtools_ws, _) = connect_async(req).await.unwrap();
    let msg = devtools_ws.next().await.unwrap().unwrap();
    let bytes = match msg {
        Message::Binary(b) => b,
        _ => panic!("expected binary announce frame"),
    };
    let got = TaggedHostAnnounceFrame::from_bytes(&bytes).expect("decodes host announce");
    assert_eq!(got.host_id, 5);
    assert_eq!(got.platform, "ios");
    assert_eq!(got.device, "iPhone17,1");
}
