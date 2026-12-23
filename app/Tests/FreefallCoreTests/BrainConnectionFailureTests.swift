import Foundation
import Testing
@testable import FreefallCore

/// "Not reachable" says which kind of connection failure happened (#2862):
/// refused, timed out, unauthorized (401/403 or wrong owner token), or a
/// protocol/handshake error (for example HTTP 426 instead of 101).
@Suite struct BrainConnectionFailureTests {
    func nsError(_ code: Int) -> NSError {
        NSError(domain: NSURLErrorDomain, code: code, userInfo: nil)
    }

    @Test func classifiesTransportErrors() {
        #expect(BrainConnectionFailure(error: URLError(.timedOut)) == .timedOut)
        #expect(BrainConnectionFailure(error: URLError(.cannotConnectToHost)) == .refused)
        #expect(BrainConnectionFailure(error: URLError(.cannotFindHost)) == .refused)
        #expect(BrainConnectionFailure(error: URLError(.notConnectedToInternet)) == .refused)
        #expect(BrainConnectionFailure(error: URLError(.badServerResponse)) == .protocolFailure)
        #expect(BrainConnectionFailure(error: URLError(.unsupportedURL)) == .protocolFailure)
        #expect(BrainConnectionFailure(error: nsError(URLError.timedOut.rawValue)) == .timedOut)
        #expect(BrainConnectionFailure(error: nsError(URLError.cannotConnectToHost.rawValue)) == .refused)
        #expect(BrainConnectionFailure(error: NSError(domain: "test", code: 1)) == .other)
    }

    @Test func httpStatusWinsOverGenericBadResponse() {
        #expect(BrainConnectionFailure(error: URLError(.badServerResponse), httpStatus: 401) == .unauthorized)
        #expect(BrainConnectionFailure(error: URLError(.badServerResponse), httpStatus: 403) == .unauthorized)
        #expect(BrainConnectionFailure(error: URLError(.badServerResponse), httpStatus: 426) == .protocolFailure)
        #expect(BrainConnectionFailure(error: nil, httpStatus: 426) == .protocolFailure)
        #expect(BrainConnectionFailure(error: nil, httpStatus: 101) == .other)
        #expect(BrainConnectionFailure(error: nil, httpStatus: 200) == .other)
    }

    @Test func closeCodesDistinguishWrongOwnerTokenFromProtocolErrors() {
        #expect(BrainConnectionFailure(closeCode: 1008, reason: "this brain serves only the app that started it") == .unauthorized)
        #expect(BrainConnectionFailure(closeCode: 1008, reason: "invalid session.create") == .protocolFailure)
        #expect(BrainConnectionFailure(closeCode: 1002, reason: "protocol error") == .protocolFailure)
        #expect(BrainConnectionFailure(closeCode: 1000, reason: "") == .other)
    }

    @Test func notesArePlainAndKeepOtherDetails() {
        #expect(BrainConnectionFailure.refused.note().contains("refused the connection"))
        #expect(BrainConnectionFailure.timedOut.note().contains("did not answer in time"))
        #expect(BrainConnectionFailure.unauthorized.note().contains("401/403"))
        #expect(BrainConnectionFailure.unauthorized.note().contains("owner token"))
        #expect(BrainConnectionFailure.protocolFailure.note().contains("HTTP 426"))
        #expect(BrainConnectionFailure.protocolFailure.note().contains("101"))
        #expect(BrainConnectionFailure.other.note(detail: "closed (1000)") == "closed (1000)")
        #expect(BrainConnectionFailure.other.note(detail: "The network connection was lost.") == "The network connection was lost.")
        #expect(!BrainConnectionFailure.other.note().isEmpty)
    }
}
