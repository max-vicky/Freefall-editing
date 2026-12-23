import Testing
@testable import FreefallClient
@testable import FreefallCore

@MainActor
struct GatewaySessionTests {
    private let planner = "magpie:group/checked"

    @Test(arguments: ["magpie:group/other", nil] as [String?])
    func aChangedOrMissingPlannerIsRefusedBeforeCapture(reported: String?) {
        var cfg = SessionConfig()
        cfg.expectedPlanner = planner
        cfg.inputTap = false
        let session = ClientSession(config: cfg)
        var rejection: String?
        session.events.disconnected = { rejection = $0 }
        session.events.connected = { _ in Issue.record("A different planner opened the session") }

        session.handle(created(provider: reported))

        #expect(rejection == ClientSession.unexpectedPlanner)
        #expect(session.stopped && !session.mayTalk)
        #expect(session.capturer == nil && session.stateTimer == nil)
    }

    @Test func reportedRecipientReviewRunsBeforeCaptureBegins() {
        var cfg = SessionConfig()
        cfg.expectedPlanner = planner
        cfg.inputTap = false
        let session = ClientSession(config: cfg)
        var reported: String?
        session.events.connected = { created in
            reported = created.provider
            #expect(session.capturer == nil && session.stateTimer == nil)
            session.close()  // the app stops here when a reported recipient needs consent
        }

        session.handle(created(provider: planner))

        #expect(reported == planner && session.stopped)
        #expect(session.capturer == nil && session.stateTimer == nil)
    }

    private func created(provider: String?) -> Envelope {
        var data: [String: JSONValue] = ["session": "gateway-test"]
        if let provider { data["provider"] = .string(provider) }
        return Envelope(type: EventType.sessionCreated, ts: 0, data: .object(data))
    }
}
