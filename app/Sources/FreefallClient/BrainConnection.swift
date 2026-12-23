import Foundation
import FreefallCore

/// One WebSocket to the brain (`/v1/session`). Text frames are JSON
/// envelopes, binary frames are media. Callbacks arrive on the main queue.
public final class BrainConnection: NSObject, URLSessionWebSocketDelegate {
    public let url: URL
    public var onEvent: ((Envelope) -> Void)?
    public var onMedia: ((MediaFrame) -> Void)?
    public var onOpen: (() -> Void)?
    public var onClose: ((String) -> Void)?
    var task: URLSessionWebSocketTask?
    lazy var session = URLSession(configuration: .ephemeral, delegate: self, delegateQueue: nil)
    public private(set) var isOpen = false
    public private(set) var sentFrames = 0
    public private(set) var sentEvents = 0

    public init(url: URL) { self.url = url }

    public func connect() {
        let t = session.webSocketTask(with: url)
        t.maximumMessageSize = 16 << 20
        task = t
        t.resume()
        receive()
    }

    public func close() {
        task?.cancel(with: .normalClosure, reason: nil)
        isOpen = false
    }

    /// Tests read outgoing events here (no socket needed).
    var sentTap: ((Envelope) -> Void)?

    public func send(_ env: Envelope) {
        guard let text = try? env.encoded() else { return }
        sentEvents += 1
        sentTap?(env)
        task?.send(.string(text)) { [weak self] err in
            if let err { self?.failed(err, prefix: "send failed: ") }
        }
    }

    public func send(media: MediaFrame) {
        sentFrames += 1
        task?.send(.data(media.encoded())) { [weak self] err in
            if let err { self?.failed(err, prefix: "send failed: ") }
        }
    }

    func receive() {
        task?.receive { [weak self] result in
            guard let self else { return }
            switch result {
            case .failure(let e):
                self.failed(e)
            case .success(let msg):
                if case .string(let s) = msg, let env = try? Envelope.decode(s) {
                    DispatchQueue.main.async { self.onEvent?(env) }
                } else if case .data(let d) = msg, let m = try? MediaFrame.decode(d) {
                    DispatchQueue.main.async { self.onMedia?(m) }
                }
                self.receive()
            }
        }
    }

    /// Turn a transport error and its HTTP response (if any) into one plain
    /// reason, so "Not reachable" distinguishes refused, timed out,
    /// unauthorized and protocol/handshake failures (#2862).
    func failed(_ error: Error?, response: URLResponse? = nil, prefix: String = "") {
        let http = (response ?? task?.response) as? HTTPURLResponse
        let kind = BrainConnectionFailure(error: error, httpStatus: http?.statusCode)
        let detail = error?.localizedDescription ?? "The connection to the brain failed."
        closed(prefix + kind.note(detail: detail))
    }

    func closed(_ why: String) {
        guard isOpen || task != nil else { return }
        isOpen = false
        task = nil
        DispatchQueue.main.async { self.onClose?(why) }
    }

    public func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask, didOpenWithProtocol protocol: String?) {
        isOpen = true
        DispatchQueue.main.async { self.onOpen?() }
    }

    public func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask,
                           didCloseWith closeCode: URLSessionWebSocketTask.CloseCode, reason: Data?)
    {
        let r = reason.map { String(decoding: $0, as: UTF8.self) } ?? ""
        let detail = "closed (\(closeCode.rawValue))\(r.isEmpty ? "" : ": " + r)"
        let kind = BrainConnectionFailure(closeCode: closeCode.rawValue, reason: r)
        closed(kind.note(detail: detail))
    }

    /// A failed WebSocket upgrade (HTTP 426, 401/403, or no HTTP at all)
    /// usually ends here with both the error and the HTTP response; keep the
    /// status so 401/403 can be told apart from a wrong protocol.
    public func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard task === self.task else { return }
        if let error {
            let ns = error as NSError
            if ns.domain == NSURLErrorDomain && ns.code == URLError.Code.cancelled.rawValue { return }
            failed(error, response: task.response)
        } else if let http = task.response as? HTTPURLResponse, http.statusCode != 101 && http.statusCode != 200 {
            failed(nil, response: http)
        }
    }
}
