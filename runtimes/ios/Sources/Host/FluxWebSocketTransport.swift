//  FluxWebSocketTransport.swift
//  Dev-mode wire transport: a WebSocket client over `URLSessionWebSocketTask`
//  (Appendix D; FR-017 reconnect UX).
//
//  Frames arrive as binary messages, are decoded by `FrameDeserializer`, and
//  handed to the runtime on the main actor. On a dropped connection the
//  transport surfaces a `.reconnecting` status and retries every second until
//  the socket re-opens (Appendix D §D.13) — it never crashes the host. The dev
//  server pushes a fresh full `Init` frame on each new connection, so a
//  reconnect implicitly re-requests the tree (matches the Android onResume
//  rebind model; there is no separate client→server "request Init" opcode).
//
//  All callbacks run on the main actor to respect `FluxExecutor`'s `@MainActor`
//  confinement (P1).

import Foundation
import UIKit
import os
import FluxHost

/// The live WebSocket transport backed by `URLSessionWebSocketTask`.
@MainActor
public final class FluxWebSocketTransport: FluxTransport {
    /// The `ws://` dev-server URL.
    private let url: URL

    private let session: URLSession
    private var socket: URLSessionWebSocketTask?
    private var retryTask: Task<Void, Never>?

    public private(set) var status: ConnectionStatus = .connecting
    public var onFrame: (@MainActor (Data) -> Void)?
    public var onStatusChange: (@MainActor (ConnectionStatus) -> Void)?

    /// Seconds between reconnect attempts (FR-017: retry every 1 second).
    private let retryInterval: TimeInterval = 1.0

    /// The FLUX-046 user-capability modules this build registered; each is
    /// appended to the Hello handshake's advertised capability table so the
    /// server's `is_satisfied` check can match a user-declared
    /// `capability Notes { ... }` against what the host resolves.
    private let userModules: [(String, UInt32, [String])]

    /// Creates a transport for [url] (e.g. `ws://127.0.0.1:9001`).
    public init(
        url: URL,
        session: URLSession = .shared,
        userModules: [(String, UInt32, [String])] = []
    ) {
        self.url = url
        self.session = session
        self.userModules = userModules
    }

    public func connect() {
        // Idempotent: a live or already-opening socket is not replaced.
        guard socket == nil else { return }
        Self.appendLog("CONNECT called url=\(url.absoluteString)")
        transition(to: .connecting)
        let task = session.webSocketTask(with: url)
        socket = task
        task.resume()
        // Appendix D §D.12.1: the server only replies with `Init` after a
        // `Hello` handshake. `URLSessionWebSocketTask` queues the message until
        // the upgrade completes, so sending here is safe and fires the handshake
        // as soon as the socket opens. A pairing token from `FLUX_DEV_TOKEN` is
        // appended when the dev server was started with `--token`.
        let devToken = ProcessInfo.processInfo.environment["FLUX_DEV_TOKEN"]
        let hello = HelloFrame.bytes(
            platform: "ios",
            device: UIDevice.current.model,
            token: devToken,
            userModules: userModules
        )
        task.send(.data(hello)) { [weak self] error in
            if let error {
                #if DEBUG
                NSLog("[FluxTransport] Hello send FAILED: \(error.localizedDescription)")
                #endif
                Task { @MainActor in self?.handleDrop() }
            } else {
                #if DEBUG
                NSLog("[FluxTransport] Hello send OK (sent \(hello.count) bytes)")
                #endif
            }
        }
        receiveLoop(task)
    }

    public func send(_ bytes: Data) {
        let kind = bytes.count > 5 ? String(format: "0x%02x", bytes[5]) : "?"
        Self.appendLog("SEND len=\(bytes.count) kind=\(kind)")
        socket?.send(.data(bytes)) { [weak self] error in
            guard let self, error != nil else { return }
            Task { @MainActor in self.handleDrop() }
        }
    }

    /// Append-only diagnostic log inside the app container (on the Mac
    /// filesystem), readable via `simctl get_app_container .../Documents`.
    private static func appendLog(_ line: String) {
        guard let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first else { return }
        let f = dir.appendingPathComponent("flux_host.log")
        let stamped = "\(Date().timeIntervalSince1970) \(line)\n"
        if let fh = try? FileHandle(forWritingTo: f) {
            fh.seekToEndOfFile()
            fh.write(stamped.data(using: .utf8)!)
            try? fh.close()
        } else {
            try? stamped.data(using: .utf8)?.write(to: f)
        }
    }

    private var userInitiatedClose = false

    public func close() {
        retryTask?.cancel()
        retryTask = nil
        userInitiatedClose = true
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        transition(to: .connecting)
    }

    // MARK: - Internal

    /// Continuously pulls messages from the socket until it closes or fails.
    /// The `URLSession` callback arrives off the main actor; we hop to the main
    /// actor before touching any `@MainActor` state (`onFrame`, `receiveLoop`,
    /// `handleDrop`).
    private func receiveLoop(_ task: URLSessionWebSocketTask) {
        task.receive { [weak self] result in
            guard let self else { return }
            Task { @MainActor in
                switch result {
                case .success(.data(let data)):
                    #if DEBUG
                    let k: UInt8 = data.count > 5 ? data[5] : 0
                    NSLog("[FluxRT] onFrame: received \(data.count) bytes, kind=\(k)")
                    #endif
                    self.onFrame?(data)
                    self.receiveLoop(task)
                case .success(.string):
                    // The wire is binary (Appendix D); a text frame is unexpected
                    // but harmless — ignore and keep listening.
                    self.receiveLoop(task)
                case .failure:
                    self.handleDrop()
                @unknown default:
                    self.handleDrop()
                }
            }
        }
    }

    /// Handles a dropped socket: surface `.reconnecting` and retry every second.
    private func handleDrop() {
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        // Audit P2.29: don't reconnect when the user explicitly closed.
        if userInitiatedClose { return }
        transition(to: .reconnecting)
        scheduleReconnect()
    }

    /// Schedules a single reconnect attempt after `retryInterval` seconds.
    private func scheduleReconnect() {
        retryTask?.cancel()
        retryTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64((self?.retryInterval ?? 1.0) * 1_000_000_000))
            guard !Task.isCancelled else { return }
            self?.connect()
        }
    }

    /// Updates `status` and forwards the change on the main actor.
    private func transition(to newStatus: ConnectionStatus) {
        guard status != newStatus else { return }
        status = newStatus
        onStatusChange?(newStatus)
    }
}
