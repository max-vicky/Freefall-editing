import Foundation

/// Why the app could not reach the brain, in the few kinds a person can act
/// on: the brain is not there, it is too slow, it refused this app, or what
/// answered was not a WebSocket session. Pure, so every branch is testable
/// without a socket.
public enum BrainConnectionFailure: Equatable, Sendable {
    /// Nothing is listening, the host was not found, or the network is down.
    case refused
    /// The connection or the first answer took too long.
    case timedOut
    /// HTTP 401/403 during the handshake, or the brain's 1008 close for a
    /// client without the owner token.
    case unauthorized
    /// It answered, but not with an HTTP 101 WebSocket upgrade (426, a plain
    /// HTTP page, a malformed handshake, or a WebSocket protocol error).
    case protocolFailure
    /// Anything else; the original description is kept.
    case other

    /// Classify a transport error and, when known, the HTTP status of the
    /// failed handshake. The status is checked first: a 401 page often arrives
    /// as `URLError.badServerResponse`, which alone would look like protocol.
    public init(error: Error?, httpStatus: Int? = nil) {
        if let status = httpStatus {
            if status == 401 || status == 403 { self = .unauthorized; return }
            if status != 101 && status != 200 { self = .protocolFailure; return }
        }
        guard let error else { self = .other; return }
        let ns = error as NSError
        guard ns.domain == NSURLErrorDomain else { self = .other; return }
        switch URLError.Code(rawValue: ns.code) {
        case .timedOut:
            self = .timedOut
        case .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed, .notConnectedToInternet:
            self = .refused
        case .badServerResponse, .unsupportedURL:
            self = .protocolFailure
        default:
            self = .other
        }
    }

    /// Classify a WebSocket close frame. 1008 is how the brain refuses a
    /// client that did not prove the owner token; 1002/1007 are protocol
    /// errors; a normal close keeps its original "closed (1000)" wording.
    public init(closeCode: Int, reason: String = "") {
        switch closeCode {
        case 1008:
            self = reason.contains("only the app that started it") ? .unauthorized : .protocolFailure
        case 1002, 1003, 1007, 1009, 1010, 1011:
            self = .protocolFailure
        default:
            self = .other
        }
    }

    /// What the companion says. `detail` is used for `.other` so messages
    /// that were already plain (a dropped network connection, a normal
    /// close) read exactly as before.
    public func note(detail: String = "") -> String {
        switch self {
        case .refused:
            return "The brain refused the connection: nothing is listening. Start the brain, or check the address in Settings > Brain."
        case .timedOut:
            return "The brain did not answer in time. It may be busy; try again in a moment."
        case .unauthorized:
            return "The brain refused this app as unauthorized (HTTP 401/403 or a wrong owner token). Start the brain from Freefall, or check its token."
        case .protocolFailure:
            return "The brain answered, but not with a WebSocket session (handshake failed, for example HTTP 426 instead of 101). Check the address in Settings > Brain."
        case .other:
            return detail.isEmpty ? "The connection to the brain failed." : detail
        }
    }
}
