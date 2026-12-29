import BeamCore
import Foundation
import Observation
import UIKit

// MARK: What the engine tells

struct Device: Decodable, Identifiable, Equatable {
    let id: String
    let name: String
    let deviceKind: String
    let trusted: Bool
}

struct Transfer: Decodable, Identifiable, Equatable {
    let id: String
    let peerId: String?
    let direction: String
    let peerName: String
    let deviceKind: String
    let status: String
    let bytesDone: Int64
    let bytesTotal: Int64
    let speedBps: Int64
    let currentFile: String
    let summary: String
    let savedPaths: [String]
    let urls: [String]
    let error: String?
    let code: String?
    /// Nothing is sent before the person says that both screens show `code`.
    let needsConfirm: Bool

    var isRunning: Bool { status == "asking" || status == "transferring" }
    var incoming: Bool { direction == "receive" }
    var fraction: Double {
        if status == "completed" { return 1 }
        return bytesTotal > 0 ? min(1, Double(bytesDone) / Double(bytesTotal)) : 0
    }
}

struct Offer: Decodable, Identifiable, Equatable {
    struct File: Decodable, Equatable {
        let name: String
        let size: Int64?
    }

    let id: String
    let senderName: String
    let deviceKind: String
    let thumbnail: String?
    let summary: String
    let files: [File]
    let urls: [String]
    let totalBytes: Int64
    let canTrust: Bool
    let code: String?
}

struct PastTransfer: Decodable, Identifiable, Equatable {
    let id: String
    let direction: String
    let peerName: String
    let deviceKind: String
    let summary: String
    let totalBytes: Int64
    let thumbnail: String?
    let paths: [String]
    let urls: [String]
    let timestampMs: Double
}

struct Snapshot: Decodable {
    struct Me: Decodable, Equatable {
        let id: String
        let name: String
        let mode: String
        let autoAccept: String
        let kind: String
        let lanPort: UInt16
    }

    let me: Me
    let peers: [Device]
    let incoming: [Offer]
    let transfers: [Transfer]
    let history: [PastTransfer]
}

private struct Message: Decodable {
    let type: String
}

private struct StateMessage: Decodable {
    let data: Snapshot
}

private struct Answer: Decodable {
    let ok: Bool
    let error: String?
}

// MARK: The engine

/// The same engine that runs on computers, behind a small C interface.
@MainActor @Observable
final class Engine {
    static let shared = Engine()

    private(set) var me: Snapshot.Me?
    private(set) var peers: [Device] = []
    private(set) var incoming: [Offer] = []
    private(set) var transfers: [Transfer] = []
    private(set) var history: [PastTransfer] = []
    /// Local Network is off for Beam in the phone's settings.
    private(set) var networkDenied = false

    /// Files that wait for the person to pick a device.
    var outbox: [URL] = []
    var outboxLinks: [String] = []
    var notice: String?

    @ObservationIgnored var onSaved: (([String]) -> Void)?
    @ObservationIgnored private let calls = DispatchQueue(label: "beam.calls", attributes: .concurrent)
    @ObservationIgnored private var saved = Set<String>()
    @ObservationIgnored private let bonjour = Bonjour()
    @ObservationIgnored private var running = false
    /// The share extension only sends, so it doesn't show up on other screens.
    @ObservationIgnored private var sendsOnly = false

    var hasOutbox: Bool { !outbox.isEmpty || !outboxLinks.isEmpty }

    private init() {}

    func start(inExtension: Bool = false) {
        guard me == nil, !running else { return }
        sendsOnly = inExtension
        let files = Self.downloads
        try? FileManager.default.createDirectory(at: files, withIntermediateDirectories: true)
        let setup: [String: String] = [
            // The extension keeps the phone's identity, so computers that trust it still do.
            "config_dir": Self.shared(folder: "Engine").path,
            "download_dir": files.path,
            "name": UIDevice.current.name,
            "kind": UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone",
            "language": Bundle.main.preferredLocalizations.first == "he" ? "he" : "en",
        ]
        guard let json = try? JSONSerialization.data(withJSONObject: setup),
              let text = String(data: json, encoding: .utf8) else { return }
        let failed = beam_start(text, { _, json in
            guard let json else { return }
            Engine.receive(Data(bytes: json, count: strlen(json)))
        }, nil)
        if failed != 0 { notice = String(localized: "Beam could not start. Try opening it again.") }

        bonjour.onFound = { [weak self] service in self?.call(["do": "found"].merging(service) { a, _ in a }) }
        bonjour.onLost = { [weak self] id in self?.call(["do": "lost", "id": id]) }
        bonjour.onDenied = { [weak self] denied in self?.networkDenied = denied }
    }

    /// The network is open only while the app is on screen; the system would cut it anyway.
    func resume() {
        guard !running else { return }
        running = true
        call(["do": "resume"])
        call(["do": "state"])
        bonjour.browse()
    }

    func pause() {
        guard running else { return }
        running = false
        bonjour.stop()
        call(["do": "pause"])
    }

    func lookAgain() {
        bonjour.stop()
        bonjour.browse()
        announce()
    }

    func send(to device: Device) {
        var command: [String: Any] = ["do": "send", "peer_id": device.id]
        if outbox.isEmpty { command["urls"] = outboxLinks } else { command["paths"] = outbox.map(\.path) }
        outbox = []
        outboxLinks = []
        call(command)
    }

    func answer(_ offer: Offer, accept: Bool, trust: Bool = false) {
        call(["do": "answer", "id": offer.id, "accept": accept, "trust": trust])
    }

    func cancel(_ transfer: Transfer) { call(["do": "cancel", "id": transfer.id]) }
    func confirm(_ transfer: Transfer) { call(["do": "confirm", "id": transfer.id]) }
    func trust(_ device: Device, _ on: Bool) {
        call(["do": "trust", "key": device.id, "name": device.name, "trusted": on])
    }
    func rename(_ name: String) { call(["do": "settings", "name": name]) }
    func set(mode: String) { call(["do": "settings", "mode": mode]) }
    func set(autoAccept: String) { call(["do": "settings", "auto_accept": autoAccept]) }
    func clearHistory() { call(["do": "clear_history"]) }

    private func call(_ command: [String: Any]) {
        guard let json = try? JSONSerialization.data(withJSONObject: command),
              let text = String(data: json, encoding: .utf8) else { return }
        // Sending waits for the network, so it stays off the main thread. The rest is in order.
        let work = { @Sendable in
            guard let reply = beam_call(text) else { return }
            defer { beam_free(reply) }
            let data = Data(bytes: reply, count: strlen(reply))
            guard let answer = try? JSONDecoder().decode(Answer.self, from: data), !answer.ok else { return }
            Task { @MainActor in Engine.shared.notice = Words.error(answer.error) }
        }
        if command["do"] as? String == "send" {
            calls.async(execute: work)
        } else {
            calls.async(flags: .barrier, execute: work)
        }
    }

    nonisolated private static func receive(_ data: Data) {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        guard let message = try? decoder.decode(Message.self, from: data), message.type == "state",
              let state = try? decoder.decode(StateMessage.self, from: data).data else { return }
        DispatchQueue.main.async { Engine.shared.show(state) }
    }

    private func show(_ state: Snapshot) {
        let renamed = me?.name != state.me.name || me?.lanPort != state.me.lanPort || me?.mode != state.me.mode
        // Views redraw for what changed, not ten times a second during a transfer.
        if me != state.me { me = state.me }
        if peers != state.peers { peers = state.peers }
        if incoming != state.incoming { incoming = state.incoming }
        if transfers != state.transfers { transfers = state.transfers }
        if history != state.history { history = state.history }
        if renamed { announce() }
        for t in state.transfers where t.incoming && t.status == "completed" && saved.insert(t.id).inserted {
            onSaved?(t.savedPaths)
        }
    }

    /// Lets computers find this phone, unless it is hidden.
    private func announce() {
        guard running, !sendsOnly, let me else { return }
        if me.lanPort == 0 || me.mode == "Off" {
            bonjour.hide()
        } else {
            bonjour.show(id: me.id, name: me.name, kind: me.kind, port: me.lanPort)
        }
    }

    // MARK: Folders

    static var downloads: URL {
        Bundle.main.bundlePath.hasSuffix(".appex")
            ? shared(folder: "Received")
            : FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    }

    /// The folder that the app and its share extension have in common.
    static func shared(folder: String) -> URL {
        let group = Bundle.main.object(forInfoDictionaryKey: "AppGroup") as? String ?? ""
        let root = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
            ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let url = root.appendingPathComponent(folder, isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// Copies of what is being sent. They go away the next time the app starts.
    nonisolated static var waiting: URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("Outbox", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    static func emptyWaiting() {
        try? FileManager.default.removeItem(at: FileManager.default.temporaryDirectory.appendingPathComponent("Outbox"))
    }
}
