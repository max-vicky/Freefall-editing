import CryptoKit
import Darwin
import Foundation
import Testing
@testable import FreefallClient
@testable import FreefallCore

/// Real loopback WebSocket handshakes against a fake brain (#2862): HTTP 426
/// and 401/403 are told apart from a refused port, the upgrade keeps no
/// browser Origin, the owner token travels only as its proof, and a wrong
/// token's 1008 close is reported as unauthorized. The .venv real-brain
/// integration test lives in BrainProcessTests.
@Suite(.serialized) struct BrainConnectionTransportTests {
    private struct FakeServerError: Error, CustomStringConvertible {
        let message: String
        init(_ message: String) { self.message = message }
        var description: String { message }
    }

    private final class Locked<T>: @unchecked Sendable {
        private let lock = NSLock()
        private var value: T
        init(_ value: T) { self.value = value }
        func get() -> T { lock.withLock { value } }
        func mutate(_ body: (inout T) -> Void) { lock.withLock { body(&value) } }
    }

    private struct FakeRequest: Sendable {
        var method: String
        var path: String
        var headers: [String: String]
    }

    private final class FakeConnection {
        let request: FakeRequest
        private let fd: Int32

        init(fd: Int32, request: FakeRequest) {
            self.fd = fd
            self.request = request
        }

        func respondHTTP(_ status: Int, reason: String? = nil) {
            let reasons = [200: "OK", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found",
                           426: "Upgrade Required", 500: "Internal Server Error"]
            let text = reason ?? reasons[status] ?? "Error"
            let response = "HTTP/1.1 \(status) \(text)\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            writeAll(Data(response.utf8))
        }

        @discardableResult
        func upgrade(extraHeaders: [String: String] = [:]) -> Bool {
            guard let key = request.headers["sec-websocket-key"] else { return false }
            let accept = Data(Insecure.SHA1.hash(data: Data((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").utf8)))
                .base64EncodedString()
            var lines = [
                "HTTP/1.1 101 Switching Protocols",
                "Upgrade: websocket",
                "Connection: Upgrade",
                "Sec-WebSocket-Accept: \(accept)",
            ]
            for (name, value) in extraHeaders.sorted(by: { $0.key < $1.key }) {
                lines.append("\(name): \(value)")
            }
            writeAll(Data((lines.joined(separator: "\r\n") + "\r\n\r\n").utf8))
            return true
        }

        func sendText(_ text: String) {
            writeFrame(opcode: 1, payload: Data(text.utf8))
        }

        func sendClose(code: Int, reason: String = "") {
            var payload = Data([UInt8((code >> 8) & 0xFF), UInt8(code & 0xFF)])
            payload.append(Data(reason.utf8.prefix(123)))
            writeFrame(opcode: 8, payload: payload)
        }

        func readText(timeout: TimeInterval = 3) -> String? {
            let deadline = Date().addingTimeInterval(timeout)
            while Date() < deadline {
                guard let (opcode, payload) = readFrame(deadline: deadline) else { return nil }
                switch opcode {
                case 1:
                    return String(decoding: payload, as: UTF8.self)
                case 8:
                    return nil
                case 9:
                    writeFrame(opcode: 10, payload: payload)
                default:
                    continue
                }
            }
            return nil
        }

        private func readFrame(deadline: Date) -> (UInt8, Data)? {
            guard let head = readExact(2, deadline: deadline) else { return nil }
            let opcode = head[head.startIndex] & 0x0F
            let second = head[head.startIndex + 1]
            let masked = (second & 0x80) != 0
            var length = Int(second & 0x7F)
            if length == 126 {
                guard let ext = readExact(2, deadline: deadline) else { return nil }
                length = (Int(ext[ext.startIndex]) << 8) | Int(ext[ext.startIndex + 1])
            } else if length == 127 {
                guard let ext = readExact(8, deadline: deadline) else { return nil }
                var n: UInt64 = 0
                for i in 0..<8 { n = (n << 8) | UInt64(ext[ext.startIndex + i]) }
                guard n <= UInt64(Int.max) else { return nil }
                length = Int(n)
            }
            var mask: [UInt8] = []
            if masked {
                guard let key = readExact(4, deadline: deadline) else { return nil }
                mask = Array(key)
            }
            guard length <= 16 << 20 else { return nil }
            var payload: Data
            if length == 0 {
                payload = Data()
            } else {
                guard let body = readExact(length, deadline: deadline) else { return nil }
                payload = body
            }
            if masked {
                var bytes = Array(payload)
                for i in bytes.indices { bytes[i] ^= mask[i % 4] }
                payload = Data(bytes)
            }
            return (opcode, payload)
        }

        private func readExact(_ count: Int, deadline: Date) -> Data? {
            var out = Data()
            var chunk = [UInt8](repeating: 0, count: max(1, count))
            while out.count < count {
                let remaining = deadline.timeIntervalSinceNow
                if remaining <= 0 { return nil }
                var pfd = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
                let ms = Int32(max(1.0, min(remaining * 1000, 1_000)))
                let ready = poll(&pfd, 1, ms)
                if ready < 0 {
                    if errno == EINTR { continue }
                    return nil
                }
                if ready == 0 { continue }
                let want = min(count - out.count, chunk.count)
                let n = chunk.withUnsafeMutableBytes { recv(fd, $0.baseAddress, want, 0) }
                if n <= 0 { return nil }
                out.append(contentsOf: chunk[0..<n])
            }
            return out
        }

        private func writeFrame(opcode: UInt8, payload: Data) {
            var frame = Data([0x80 | opcode])
            let n = payload.count
            if n < 126 {
                frame.append(UInt8(n))
            } else if n <= 0xFFFF {
                frame.append(126)
                frame.append(UInt8((n >> 8) & 0xFF))
                frame.append(UInt8(n & 0xFF))
            } else {
                frame.append(127)
                let value = UInt64(n)
                for shift in stride(from: 56, through: 0, by: -8) {
                    frame.append(UInt8((value >> UInt64(shift)) & 0xFF))
                }
            }
            frame.append(payload)
            writeAll(frame)
        }

        private func writeAll(_ data: Data) {
            data.withUnsafeBytes { raw in
                guard let base = raw.baseAddress else { return }
                var sent = 0
                while sent < raw.count {
                    let n = send(fd, base.advanced(by: sent), raw.count - sent, 0)
                    if n <= 0 { return }
                    sent += n
                }
            }
        }
    }

    private final class FakeWebSocketServer: @unchecked Sendable {
        typealias Handler = (FakeRequest, FakeConnection) -> Void
        let port: Int
        private let listenFD: Int32
        private let handler: Handler
        private let queue = DispatchQueue(label: "ai.freefall.fake-ws.accept")
        private let lock = NSLock()
        private var stopped = false
        private var clients: [Int32] = []

        init(handler: @escaping Handler) throws {
            let fd = socket(AF_INET, SOCK_STREAM, 0)
            guard fd >= 0 else { throw FakeServerError("socket") }
            var yes: Int32 = 1
            setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
            var addr = sockaddr_in()
            addr.sin_family = sa_family_t(AF_INET)
            addr.sin_port = 0
            addr.sin_addr.s_addr = inet_addr("127.0.0.1")
            let bound = withUnsafePointer(to: &addr) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
            guard bound == 0, listen(fd, 16) == 0 else {
                close(fd)
                throw FakeServerError("bind/listen")
            }
            var actual = sockaddr_in()
            var len = socklen_t(MemoryLayout<sockaddr_in>.size)
            let named = withUnsafeMutablePointer(to: &actual) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &len) }
            }
            guard named == 0 else {
                close(fd)
                throw FakeServerError("getsockname")
            }
            self.listenFD = fd
            self.port = Int(UInt16(bigEndian: actual.sin_port))
            self.handler = handler
            queue.async { [weak self] in self?.acceptLoop() }
        }

        deinit { stop() }

        func stop() {
            let open = lock.withLock { () -> [Int32]? in
                guard !stopped else { return nil }
                stopped = true
                let list = clients
                clients.removeAll()
                return list
            }
            guard let open else { return }
            shutdown(listenFD, SHUT_RDWR)
            close(listenFD)
            for fd in open { shutdown(fd, SHUT_RDWR) }
        }

        private func acceptLoop() {
            while true {
                var addr = sockaddr_in()
                var len = socklen_t(MemoryLayout<sockaddr_in>.size)
                let fd = withUnsafeMutablePointer(to: &addr) {
                    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { accept(listenFD, $0, &len) }
                }
                if fd < 0 {
                    if lock.withLock({ stopped }) { break }
                    if errno == EINTR { continue }
                    break
                }
                var one: Int32 = 1
                setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, socklen_t(MemoryLayout<Int32>.size))
                let keep = lock.withLock { () -> Bool in
                    if stopped { return false }
                    clients.append(fd)
                    return true
                }
                if !keep {
                    close(fd)
                    break
                }
                DispatchQueue.global(qos: .userInitiated).async { [weak self] in self?.serve(fd) }
            }
        }

        private func serve(_ fd: Int32) {
            defer {
                lock.withLock { clients.removeAll { $0 == fd } }
                close(fd)
            }
            guard let request = readRequest(fd) else { return }
            handler(request, FakeConnection(fd: fd, request: request))
        }

        private func readRequest(_ fd: Int32) -> FakeRequest? {
            var data = Data()
            var buffer = [UInt8](repeating: 0, count: 4096)
            let marker = Data("\r\n\r\n".utf8)
            while data.count < 64 * 1024 {
                let n = buffer.withUnsafeMutableBytes { recv(fd, $0.baseAddress, $0.count, 0) }
                if n <= 0 { return nil }
                data.append(contentsOf: buffer[0..<n])
                guard let end = data.range(of: marker) else { continue }
                let head = String(decoding: data[..<end.lowerBound], as: UTF8.self)
                let lines = head.components(separatedBy: "\r\n")
                guard let first = lines.first else { return nil }
                let parts = first.split(separator: " ")
                guard parts.count >= 2 else { return nil }
                var headers: [String: String] = [:]
                for line in lines.dropFirst() {
                    guard let colon = line.firstIndex(of: ":") else { continue }
                    let name = line[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
                    let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                    headers[name] = value
                }
                return FakeRequest(method: String(parts[0]), path: String(parts[1]), headers: headers)
            }
            return nil
        }
    }

    private enum SessionScenario: String, CaseIterable, Sendable {
        case dryRun, background, drive, live

        var mode: InputMode {
            switch self {
            case .dryRun: return .dryRun
            case .background: return .background
            case .drive, .live: return .drive
            }
        }

        /// Dry-run and Background still connect when the input tap cannot be
        /// installed (takeover detection is off there); Drive and Live in
        /// Drive mode need the tap.
        var tapWorks: Bool { self == .drive || self == .live }
        var runsLive: Bool { self == .live }
    }

    @MainActor
    private func waitUntil(_ timeout: TimeInterval = 5, _ condition: () -> Bool) async {
        let deadline = Date().addingTimeInterval(timeout)
        while !condition() && Date() < deadline {
            try? await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    private func unusedLoopbackPort() throws -> Int {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw FakeServerError("socket") }
        defer { close(fd) }
        var addr = sockaddr_in()
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        let bound = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0 else { throw FakeServerError("bind") }
        var actual = sockaddr_in()
        var len = socklen_t(MemoryLayout<sockaddr_in>.size)
        let named = withUnsafeMutablePointer(to: &actual) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &len) }
        }
        guard named == 0 else { throw FakeServerError("getsockname") }
        return Int(UInt16(bigEndian: actual.sin_port))
    }

    @MainActor
    private func failedConnection(url: URL) async -> (opened: Bool, why: String?) {
        let connection = BrainConnection(url: url)
        var opened = false
        var why: String?
        connection.onOpen = { opened = true }
        connection.onClose = { why = $0 }
        connection.connect()
        defer { connection.close() }
        await waitUntil { why != nil }
        return (opened, why)
    }

    @MainActor
    @Test func http426IsReportedAsProtocolFailureNotUnreachable() async throws {
        let server = try FakeWebSocketServer { _, connection in connection.respondHTTP(426) }
        defer { server.stop() }
        let url = try #require(URL(string: "ws://127.0.0.1:\(server.port)/v1/session"))
        let (opened, why) = await failedConnection(url: url)
        #expect(!opened)
        #expect(why?.contains("HTTP 426") == true, "\(why ?? "no reason")")
        #expect(why?.contains("WebSocket session") == true, "\(why ?? "no reason")")
    }

    @MainActor
    @Test(arguments: [401, 403])
    func httpAuthFailuresAreReportedAsUnauthorized(status: Int) async throws {
        let server = try FakeWebSocketServer { _, connection in connection.respondHTTP(status) }
        defer { server.stop() }
        let url = try #require(URL(string: "ws://127.0.0.1:\(server.port)/v1/session"))
        let (opened, why) = await failedConnection(url: url)
        #expect(!opened)
        #expect(why?.contains("unauthorized") == true, "\(why ?? "no reason")")
        #expect(why?.contains("HTTP 401/403") == true, "\(why ?? "no reason")")
    }

    @MainActor
    @Test func upgradeSendsOwnerProofNoRawTokenAndNoOrigin() async throws {
        let token = BrainLaunch.newOwnerToken()
        let seen = Locked<[FakeRequest]>([])
        let createText = Locked<String?>(nil)
        let server = try FakeWebSocketServer { request, connection in
            seen.mutate { $0.append(request) }
            guard request.headers["origin"] == nil else {
                connection.respondHTTP(403)
                return
            }
            guard connection.upgrade() else { return }
            guard let text = connection.readText(timeout: 3),
                  let envelope = try? Envelope.decode(text),
                  envelope.type == EventType.sessionCreate,
                  case .object(let data) = envelope.data,
                  case .string(let nonce) = data["owner_nonce"],
                  case .string(let proof) = data["owner_proof"] else { return }
            createText.mutate { $0 = text }
            guard proof == BrainLaunch.ownerProof(token: token, role: .app, nonce: nonce) else { return }
            let reply = Envelope(type: EventType.sessionCreated, ts: 1, data: [
                "session": .string("s_owner"),
                "brain": .string("freefall/0.2"),
                "owner_proof": .string(BrainLaunch.ownerProof(token: token, role: .brain, nonce: nonce)),
            ])
            if let encoded = try? reply.encoded() { connection.sendText(encoded) }
            _ = connection.readText(timeout: 2)
        }
        defer { server.stop() }

        var cfg = SessionConfig()
        cfg.brainURL = try #require(URL(string: "ws://127.0.0.1:\(server.port)/v1/session"))
        cfg.mode = .dryRun
        cfg.ownerToken = token
        cfg.captureEnabled = false
        cfg.inputTap = false
        let session = ClientSession(config: cfg)
        defer { session.close() }
        var connected: SessionCreated?
        var why: String?
        session.events.connected = { connected = $0 }
        session.events.disconnected = { why = $0 }
        session.start()
        await waitUntil { connected != nil || why != nil }

        #expect(connected?.session == "s_owner", "\(why ?? "no answer")")
        #expect(why == nil)
        let request = try #require(seen.get().first)
        #expect(request.method == "GET" && request.path == "/v1/session")
        #expect(request.headers["origin"] == nil, "the brain refuses browser origins")
        #expect(request.headers["upgrade"]?.lowercased() == "websocket")
        let text = try #require(createText.get())
        #expect(!text.contains(token))
        #expect(text.contains("owner_proof") && text.contains("owner_nonce"))
    }

    @MainActor
    @Test func wrongOwnerTokenClosesAsUnauthorized() async throws {
        let realToken = BrainLaunch.newOwnerToken()
        let wrongToken = BrainLaunch.newOwnerToken()
        let server = try FakeWebSocketServer { request, connection in
            guard request.headers["origin"] == nil else {
                connection.respondHTTP(403)
                return
            }
            guard connection.upgrade() else { return }
            guard let text = connection.readText(timeout: 3),
                  let envelope = try? Envelope.decode(text),
                  case .object(let data) = envelope.data,
                  case .string(let nonce) = data["owner_nonce"],
                  case .string(let proof) = data["owner_proof"] else { return }
            if proof != BrainLaunch.ownerProof(token: realToken, role: .app, nonce: nonce) {
                connection.sendClose(code: 1008, reason: "this brain serves only the app that started it")
                _ = connection.readText(timeout: 1)
            }
        }
        defer { server.stop() }

        var cfg = SessionConfig()
        cfg.brainURL = try #require(URL(string: "ws://127.0.0.1:\(server.port)/v1/session"))
        cfg.mode = .dryRun
        cfg.ownerToken = wrongToken
        cfg.captureEnabled = false
        cfg.inputTap = false
        let session = ClientSession(config: cfg)
        defer { session.close() }
        var connected = false
        var why: String?
        session.events.connected = { _ in connected = true }
        session.events.disconnected = { why = $0 }
        session.start()
        await waitUntil { why != nil }

        #expect(!connected)
        #expect(why?.contains("401/403") == true, "\(why ?? "no reason")")
        #expect(why?.contains("owner token") == true, "\(why ?? "no reason")")
        #expect(session.stopped)
    }

    @MainActor
    @Test(arguments: SessionScenario.allCases)
    func sessionModesHandshakeWithTheFakeBrain(scenario: SessionScenario) async throws {
        let requests = Locked<[FakeRequest]>([])
        let events = Locked<[Envelope]>([])
        let server = try FakeWebSocketServer { request, connection in
            requests.mutate { $0.append(request) }
            guard request.headers["origin"] == nil else {
                connection.respondHTTP(403)
                return
            }
            guard connection.upgrade() else { return }
            while let text = connection.readText(timeout: 2) {
                guard let envelope = try? Envelope.decode(text) else { continue }
                events.mutate { $0.append(envelope) }
                if envelope.type == EventType.sessionCreate {
                    let created = Envelope(type: EventType.sessionCreated, ts: 1, data: [
                        "session": .string("s_mode"),
                        "brain": .string("freefall/0.2"),
                        "provider": .string("fake:demo"),
                    ])
                    if let encoded = try? created.encoded() { connection.sendText(encoded) }
                }
            }
        }
        defer { server.stop() }

        var cfg = SessionConfig()
        cfg.brainURL = try #require(URL(string: "ws://127.0.0.1:\(server.port)/v1/session"))
        cfg.mode = scenario.mode
        cfg.driveConsent = scenario.mode == .drive
        cfg.captureEnabled = false
        cfg.inputTap = true
        let session = ClientSession(config: cfg)
        defer { session.close() }
        var installed = 0
        session.installTap = { _ in
            installed += 1
            return scenario.tapWorks
        }
        var connected = false
        var why: String?
        session.events.connected = { _ in connected = true }
        session.events.disconnected = { why = $0 }
        session.start()
        await waitUntil { connected || why != nil }

        #expect(connected, "\(scenario.rawValue): \(why ?? "no answer")")
        #expect(why == nil)
        #expect(installed == 1, "\(scenario.rawValue)")
        #expect(requests.get().first?.headers["origin"] == nil)
        if scenario.runsLive {
            session.startLive(provider: "fake:demo")
            await waitUntil { events.get().contains { $0.type == EventType.liveStart } }
        }
        let sent = events.get()
        let create = try #require(sent.first { $0.type == EventType.sessionCreate })
        guard case .object(let data) = create.data else {
            Issue.record("\(scenario.rawValue): session.create had no object")
            return
        }
        #expect(data["mode"] == JSONValue.string(scenario.mode.rawValue), "\(scenario.rawValue)")
        #expect(data["drive_consent"] == JSONValue.bool(scenario.mode == .drive), "\(scenario.rawValue)")
        #expect(sent.contains { $0.type == EventType.liveStart } == scenario.runsLive, "\(scenario.rawValue)")
    }

    @MainActor
    @Test func driveWithoutInputMonitoringDoesNotConnect() async throws {
        let requests = Locked<[FakeRequest]>([])
        let server = try FakeWebSocketServer { request, connection in
            requests.mutate { $0.append(request) }
            connection.respondHTTP(426)
        }
        defer { server.stop() }

        var cfg = SessionConfig()
        cfg.brainURL = try #require(URL(string: "ws://127.0.0.1:\(server.port)/v1/session"))
        cfg.mode = .drive
        cfg.driveConsent = true
        cfg.captureEnabled = false
        cfg.inputTap = true
        let session = ClientSession(config: cfg)
        defer { session.close() }
        var installed = 0
        session.installTap = { _ in
            installed += 1
            return false
        }
        var why: String?
        session.events.disconnected = { why = $0 }
        session.start()
        #expect(installed == 1)
        #expect(why == "Drive requires Input Monitoring")
        try await Task.sleep(nanoseconds: 200_000_000)
        #expect(requests.get().isEmpty, "no socket opens without the tap")
    }

    @MainActor
    @Test func slowBrainThatNeverAnswersIsClosedWithNoAnswer() async throws {
        let types = Locked<[String]>([])
        let server = try FakeWebSocketServer { _, connection in
            guard connection.upgrade() else { return }
            while let text = connection.readText(timeout: 3) {
                if let envelope = try? Envelope.decode(text) {
                    types.mutate { $0.append(envelope.type) }
                }
            }
        }
        defer { server.stop() }

        var cfg = SessionConfig()
        cfg.brainURL = try #require(URL(string: "ws://127.0.0.1:\(server.port)/v1/session"))
        cfg.mode = .dryRun
        cfg.captureEnabled = false
        cfg.inputTap = false
        let session = ClientSession(config: cfg)
        defer { session.close() }
        session.createdTimeout = 0.15
        var why: String?
        session.events.disconnected = { why = $0 }
        session.start()
        await waitUntil { why != nil }

        #expect(why == ClientSession.noAnswer, "\(why ?? "no reason")")
        #expect(session.stopped)
        #expect(types.get() == [EventType.sessionCreate])
    }

    @MainActor
    @Test func brainDownIsRefusedNotTimedOut() async throws {
        let port = try unusedLoopbackPort()
        var cfg = SessionConfig()
        cfg.brainURL = try #require(URL(string: "ws://127.0.0.1:\(port)/v1/session"))
        cfg.mode = .background
        cfg.captureEnabled = false
        cfg.inputTap = false
        let session = ClientSession(config: cfg)
        defer { session.close() }
        var why: String?
        session.events.disconnected = { why = $0 }
        session.start()
        await waitUntil { why != nil }

        #expect(why?.contains("refused the connection") == true, "\(why ?? "no reason")")
        #expect(why?.contains("nothing is listening") == true, "\(why ?? "no reason")")
    }
}
