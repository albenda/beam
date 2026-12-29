import SwiftUI

enum Words {
    static func error(_ code: String?) -> String {
        switch code {
        case "peer_gone": String(localized: "That device is no longer in range")
        case "prompt_gone": String(localized: "This request was already answered or has expired")
        case "bad_link": String(localized: "Only web links can be sent")
        case "nothing_to_send": String(localized: "Nothing to send")
        case "too_many_files": String(localized: "Too many files in one go")
        case "withdrawn": String(localized: "The sender gave up")
        case "stalled": String(localized: "The connection stopped responding")
        case "unreachable": String(localized: "Could not reach that device. Check its firewall")
        case "interrupted": String(localized: "The connection was cut")
        case "disk_full": String(localized: "There is no room left")
        case "not_confirmed": String(localized: "The codes were not compared in time. Nothing was sent")
        case "wrong_device": String(localized: "Another device answered in its place. Nothing was sent")
        case "file_changed": String(localized: "The file changed while it was being sent")
        case "transfer_gone": String(localized: "That transfer already ended")
        default: String(localized: "It did not work. Try again")
        }
    }

    static func size(_ bytes: Int64) -> String {
        bytes.formatted(.byteCount(style: .file))
    }

    static func code(_ code: String) -> String {
        // Isolated left to right, or a Hebrew screen swaps the two halves.
        "\u{2066}\(code.prefix(3)) \(code.dropFirst(3))\u{2069}"
    }

    static func status(_ t: Transfer) -> LocalizedStringKey {
        switch t.status {
        case "asking": t.incoming ? "Incoming…" : "Waiting…"
        case "completed": t.incoming ? "Received" : "Sent"
        case "declined": "Declined"
        case "cancelled": "Cancelled"
        case "failed": "Failed"
        default: "\(Int(t.fraction * 100))%"
        }
    }
}

extension Color {
    static let canvas = Color("Canvas")
    static let platter = Color("Platter")
    static let good = Color("Good")
}

/// A device on its round plate, with a ring for a transfer.
struct DeviceArt: View {
    let kind: String
    var size: CGFloat = 104
    var ring: Double?
    var waiting = false
    var finished = false
    @State private var turning = false
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        ZStack {
            Circle()
                .fill(Color.platter.gradient)
                .overlay(Circle().strokeBorder(.primary.opacity(0.08)))
                .shadow(color: .black.opacity(0.10), radius: 9, y: 4)
            Image(["iphone", "ipad", "mac", "macbook"].contains(kind) ? kind : "desktop")
                .resizable()
                .scaledToFit()
                .padding(size * 0.15)
            if let ring {
                Circle().stroke(.primary.opacity(0.1), lineWidth: 3).padding(-6)
                Circle()
                    .trim(from: 0, to: waiting ? 0.2 : max(0.01, ring))
                    .stroke(finished ? Color.good : .accentColor, style: .init(lineWidth: 3, lineCap: .round))
                    .rotationEffect(.degrees(-90 + (waiting && turning ? 360 : 0)))
                    .padding(-6)
                    .animation(waiting && !still ? .linear(duration: 1.4).repeatForever(autoreverses: false) : .linear(duration: 0.15), value: turning)
                    .animation(.linear(duration: 0.15), value: ring)
            }
        }
        .frame(width: size, height: size)
        .onAppear { turning = true }
        .accessibilityHidden(true)
    }
}

/// Still circles around this phone, and one that travels outward while Beam looks around.
struct Rings: View {
    let looking: Bool
    @State private var out = false
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        ZStack {
            ForEach([190, 370, 580, 830, 1120], id: \.self) { d in
                Circle().stroke(.primary.opacity(0.06)).frame(width: d, height: d)
            }
            if looking && !still {
                Circle()
                    .stroke(Color.accentColor, lineWidth: 1.5)
                    .frame(width: 830, height: 830)
                    .scaleEffect(out ? 1 : 0.08)
                    .opacity(out ? 0 : 0.4)
                    .animation(.easeOut(duration: 4.6).repeatForever(autoreverses: false), value: out)
                    .onAppear { out = true }
            }
        }
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }
}

/// The devices nearby, in rows that curve around this phone.
struct Nearby: View {
    @Environment(Engine.self) private var engine
    let choose: (Device) -> Void
    @Environment(\.horizontalSizeClass) private var width

    var body: some View {
        let perRow = width == .regular ? 5 : (engine.peers.count == 4 ? 2 : 3)
        let rows = stride(from: 0, to: engine.peers.count, by: perRow).map {
            Array(engine.peers[$0..<min($0 + perRow, engine.peers.count)])
        }
        VStack(spacing: 22) {
            ForEach(rows, id: \.first?.id) { row in
                HStack(alignment: .top, spacing: 6) {
                    ForEach(Array(row.enumerated()), id: \.element.id) { i, device in
                        let away = abs(Double(i) - Double(row.count - 1) / 2)
                        button(device).offset(y: away * away * 14)
                    }
                }
            }
        }
        .animation(.spring(duration: 0.45), value: engine.peers)
    }

    private func button(_ device: Device) -> some View {
        let transfer = engine.transfers.first { $0.peerId == device.id }
        return Button { choose(device) } label: {
            VStack(spacing: 3) {
                DeviceArt(
                    kind: device.deviceKind, size: 88,
                    ring: transfer.flatMap { $0.isRunning || $0.status == "completed" ? $0.fraction : nil },
                    waiting: transfer?.status == "asking", finished: transfer?.status == "completed"
                )
                .overlay(alignment: .topTrailing) {
                    if device.trusted {
                        Image(systemName: "checkmark.shield.fill")
                            .font(.system(size: 15))
                            .foregroundStyle(Color.accentColor)
                            .padding(5)
                            .background(Color.platter, in: .circle)
                            .overlay(Circle().strokeBorder(.primary.opacity(0.08)))
                    }
                }
                .padding(.bottom, 8)
                Text(device.name).font(.subheadline.weight(.semibold)).lineLimit(2).multilineTextAlignment(.center)
                if let transfer {
                    Text(Words.status(transfer))
                        .font(.caption)
                        .monospacedDigit()
                        .foregroundStyle(transfer.status == "completed" ? Color.good : ["failed", "declined"].contains(transfer.status) ? .red : .accentColor)
                }
            }
            .frame(width: 112)
            .contentShape(.rect)
        }
        .buttonStyle(Press())
        .contextMenu {
            Button(device.trusted ? "Stop trusting" : "Trust: accept files without asking",
                   systemImage: device.trusted ? "shield.slash" : "checkmark.shield") {
                engine.trust(device, !device.trusted)
            }
        }
        .accessibilityIdentifier("device-\(device.name)")
        .transition(.scale(scale: 0.7).combined(with: .opacity))
    }
}

struct Press: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.95 : 1)
            .animation(.spring(duration: 0.25), value: configuration.isPressed)
    }
}

/// The transfer that is going on now, or just ended.
struct TransferCard: View {
    @Environment(Engine.self) private var engine
    let transfer: Transfer
    var open: ((Transfer) -> Void)?

    var body: some View {
        VStack(spacing: 10) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: transfer.status == "transferring" ? transfer.currentFile : transfer.summary)
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    detail.font(.caption).foregroundStyle(.secondary).monospacedDigit().lineLimit(2)
                }
                Spacer(minLength: 0)
                if transfer.isRunning {
                    Button("Cancel") { engine.cancel(transfer) }.buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.small)
                } else if transfer.status == "completed", transfer.incoming, let open {
                    Button("Open") { open(transfer) }.buttonStyle(.borderedProminent).buttonBorderShape(.capsule).controlSize(.small)
                }
            }
            if let code = transfer.code, transfer.incoming ? transfer.status == "transferring" : transfer.status == "asking" {
                HStack {
                    Text("Same code on the other screen?").font(.footnote)
                    Spacer()
                    Text(verbatim: Words.code(code)).font(.title2.weight(.semibold)).monospacedDigit().environment(\.layoutDirection, .leftToRight)
                }
                .padding(.top, 2)
                if transfer.needsConfirm {
                    Button { engine.confirm(transfer) } label: { Text("Yes, send").frame(maxWidth: .infinity) }
                        .buttonStyle(.borderedProminent).buttonBorderShape(.capsule)
                        .accessibilityIdentifier("confirm")
                }
            } else {
                ProgressView(value: transfer.fraction).tint(transfer.status == "completed" ? Color.good : .accentColor)
            }
        }
        .padding(16)
        .background(Color.platter, in: .rect(cornerRadius: 22))
        .shadow(color: .black.opacity(0.14), radius: 20, y: 8)
        .accessibilityIdentifier("transfer-\(transfer.status)")
    }

    private var detail: Text {
        let who = transfer.incoming ? Text("From \(transfer.peerName)") : Text("To \(transfer.peerName)")
        switch transfer.status {
        case "transferring":
            return Text(verbatim: "\(Words.size(transfer.bytesDone)) / \(Words.size(transfer.bytesTotal))"
                + (transfer.speedBps > 0 ? " · \(Words.size(transfer.speedBps))/s" : ""))
        case "failed": return Text(verbatim: Words.error(transfer.error))
        case "declined": return Text("\(who) · \(Text("Declined"))")
        case "cancelled": return Text("\(who) · \(Text("Cancelled"))")
        default: return who
        }
    }
}
