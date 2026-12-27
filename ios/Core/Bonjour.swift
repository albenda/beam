import dnssd
import Foundation

/// Finds Beam on the network and announces this phone, with Bonjour. An iPhone app may not
/// send broadcasts, which is how computers find each other.
@MainActor
final class Bonjour {
    private static let type = "_beam3._tcp"

    var onFound: (([String: Any]) -> Void)?
    var onLost: ((String) -> Void)?
    var onDenied: ((Bool) -> Void)?

    private var browser: DNSServiceRef?
    private var advert: DNSServiceRef?
    private var advertised = ""
    private var found: [String: Search] = [:]

    /// One service on its way from a name to an address.
    private final class Search {
        unowned let owner: Bonjour
        let instance: String
        var resolve: DNSServiceRef?
        var lookup: DNSServiceRef?
        var text: [String: String] = [:]
        var port: UInt16 = 0
        var ips = Set<String>()

        init(owner: Bonjour, instance: String) {
            self.owner = owner
            self.instance = instance
        }

        func stop() {
            for ref in [resolve, lookup] { if let ref { DNSServiceRefDeallocate(ref) } }
            resolve = nil
            lookup = nil
        }
    }

    private static func me(_ context: UnsafeMutableRawPointer?) -> Bonjour? {
        context.map { Unmanaged<Bonjour>.fromOpaque($0).takeUnretainedValue() }
    }

    private static func search(_ context: UnsafeMutableRawPointer?) -> Search? {
        context.map { Unmanaged<Search>.fromOpaque($0).takeUnretainedValue() }
    }

    func browse() {
        guard browser == nil else { return }
        let result = DNSServiceBrowse(&browser, 0, 0, Self.type, nil, { _, flags, interface, error, name, type, domain, context in
            let instance = name.map { String(cString: $0) } ?? ""
            let regtype = type.map { String(cString: $0) } ?? ""
            let dom = domain.map { String(cString: $0) } ?? ""
            MainActor.assumeIsolated {
                guard let me = Bonjour.me(context) else { return }
                me.onDenied?(error == DNSServiceErrorType(kDNSServiceErr_PolicyDenied))
                guard error == 0 else { return }
                if flags & DNSServiceFlags(kDNSServiceFlagsAdd) != 0 {
                    me.resolve(instance, regtype, dom, interface)
                } else if let gone = me.found.removeValue(forKey: instance) {
                    gone.stop()
                    if let id = gone.text["id"] { me.onLost?(id) }
                }
            }
        }, Unmanaged.passUnretained(self).toOpaque())
        if result == 0, let browser {
            DNSServiceSetDispatchQueue(browser, .main)
        } else {
            onDenied?(result == DNSServiceErrorType(kDNSServiceErr_PolicyDenied))
        }
    }

    private func resolve(_ instance: String, _ type: String, _ domain: String, _ interface: UInt32) {
        guard found[instance] == nil else { return }
        let search = Search(owner: self, instance: instance)
        found[instance] = search
        let context = Unmanaged.passUnretained(search).toOpaque()
        let result = DNSServiceResolve(&search.resolve, 0, interface, instance, type, domain, { _, _, interface, error, _, host, port, length, text, context in
            guard error == 0, let host else { return }
            let hostName = String(cString: host)
            let record = text.map { Data(bytes: $0, count: Int(length)) } ?? Data()
            MainActor.assumeIsolated {
                guard let search = Bonjour.search(context) else { return }
                search.text = Bonjour.parse(record)
                search.port = UInt16(bigEndian: port)
                search.owner.address(of: search, host: hostName, interface: interface)
            }
        }, context)
        if result == 0, let ref = search.resolve { DNSServiceSetDispatchQueue(ref, .main) }
    }

    private func address(of search: Search, host: String, interface: UInt32) {
        guard search.lookup == nil else { return report(search) }
        let context = Unmanaged.passUnretained(search).toOpaque()
        let result = DNSServiceGetAddrInfo(&search.lookup, 0, interface, DNSServiceProtocol(kDNSServiceProtocol_IPv4), host, { _, flags, _, error, _, address, _, context in
            guard error == 0, let address, address.pointee.sa_family == UInt8(AF_INET) else { return }
            var ip = address.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { $0.pointee.sin_addr }
            var buffer = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            inet_ntop(AF_INET, &ip, &buffer, socklen_t(INET_ADDRSTRLEN))
            let text = String(cString: buffer)
            MainActor.assumeIsolated {
                guard let search = Bonjour.search(context) else { return }
                if flags & DNSServiceFlags(kDNSServiceFlagsAdd) != 0 { search.ips.insert(text) } else { search.ips.remove(text) }
                if flags & DNSServiceFlags(kDNSServiceFlagsMoreComing) == 0 { search.owner.report(search) }
            }
        }, context)
        if result == 0, let ref = search.lookup { DNSServiceSetDispatchQueue(ref, .main) }
    }

    private func report(_ search: Search) {
        guard let id = search.text["id"], !search.ips.isEmpty else { return }
        var service: [String: Any] = [
            "id": id,
            "name": search.text["name"] ?? search.instance,
            "kind": search.text["kind"] ?? "",
            "port": Int(search.port),
            "ips": Array(search.ips),
        ]
        if let udp = search.text["udp"].flatMap(Int.init) { service["udp"] = udp }
        onFound?(service)
    }

    /// Length-prefixed "key=value" pieces.
    private static func parse(_ record: Data) -> [String: String] {
        var out: [String: String] = [:]
        var rest = record[...]
        while let length = rest.first.map(Int.init), rest.count > length {
            let piece = rest.dropFirst().prefix(length)
            rest = rest.dropFirst(length + 1)
            guard let text = String(data: Data(piece), encoding: .utf8), let equals = text.firstIndex(of: "=") else { continue }
            out[String(text[..<equals])] = String(text[text.index(after: equals)...])
        }
        return out
    }

    func show(id: String, name: String, kind: String, port: UInt16) {
        let now = "\(id) \(name) \(port)"
        guard now != advertised else { return }
        hide()
        advertised = now
        var record = Data()
        for (key, value) in [("id", id), ("name", String(decoding: Data(name.utf8).prefix(200), as: UTF8.self)), ("kind", kind)] {
            let piece = Data("\(key)=\(value)".utf8).prefix(255)
            record.append(UInt8(piece.count))
            record.append(piece)
        }
        let result = record.withUnsafeBytes { bytes in
            DNSServiceRegister(&advert, 0, 0, String(id.prefix(16)), Self.type, nil, nil, port.bigEndian,
                               UInt16(bytes.count), bytes.baseAddress, { _, _, _, _, _, _, _ in }, nil)
        }
        if result == 0, let advert { DNSServiceSetDispatchQueue(advert, .main) }
    }

    func hide() {
        if let advert { DNSServiceRefDeallocate(advert) }
        advert = nil
        advertised = ""
    }

    func stop() {
        hide()
        if let browser { DNSServiceRefDeallocate(browser) }
        browser = nil
        found.values.forEach { $0.stop() }
        found = [:]
    }
}
