import Foundation
import Testing
@testable import FreefallApp
@testable import FreefallClient
@testable import FreefallCore

@MainActor
@Test func applyingAGatewaySelectsDryRunBeforeSharingAnyScreenData() throws {
    let state = onboardingState()
    state.autoStartBrain = true
    state.brainURL = "ws://127.0.0.1:8765/v1/session"
    state.consent = Disclosure.Consent()
    state.mode = .background
    let profile = try #require(GatewayPlanner.Profile(gateway: .magpie, model: "group/vision", port: 9342))
    var saved = [String: String]()
    var askedForConsent = false
    var launches = 0
    state.showDisclosure = { askedForConsent = true }
    state.ensureBrain = { _, _ in launches += 1 }

    let problem = state.startGatewayDryRun(profile, token: "fixture-token", replacingToken: true) { value, account in
        saved[account] = value
        return true
    }

    #expect(problem == nil)
    #expect(saved == ["MAGPIE_GATEWAY_9342_API_KEY": "fixture-token"])
    #expect(state.providerSpec == "magpie:group/vision")
    #expect(Array(state.brainArguments.suffix(2)) == ["--gateway-port", "9342"])
    #expect(state.gatewayProfile == profile)
    #expect(state.shownRecipients.contains(profile.recipient))
    #expect(state.mode == .dryRun && state.effectiveMode == .dryRun)
    #expect(askedForConsent && state.session == nil && !state.brain.running)
    #expect(launches == 0)

    state.acceptDisclosure()
    #expect(launches == 1 && state.effectiveMode == .dryRun)
}

@MainActor
@Test func aMatchingGatewayReportUsesThePortScopedConsentAndKeepsOtherRecipients() throws {
    let state = onboardingState()
    state.autoStartBrain = true
    state.brainURL = "ws://127.0.0.1:8765/v1/session"
    state.ensureBrain = { _, _ in }
    let profile = try #require(GatewayPlanner.Profile(gateway: .ccSwitch, model: "alias", port: 19342))
    #expect(state.startGatewayDryRun(profile, token: nil, replacingToken: false) == nil)
    state.acceptDisclosure()
    let s = ClientSession(config: SessionConfig())
    state.session = s
    state.wire(s)
    s.events.connected(SessionCreated(session: "gateway-test", provider: profile.spec, decider: "local",
                                      stt: "off", voice_local: true))
    #expect(state.session === s && state.status == .connected)
    #expect(state.shownRecipients.filter { $0.contains("CC Switch") } == [profile.recipient])
    #expect(!state.needsDisclosure)

    state.pendingText = ["Preview the screen"]
    s.events.connected(SessionCreated(session: "gateway-test", provider: profile.spec, decider: "local",
                                      stt: "groq:voice-model", voice_local: false))
    #expect(state.session == nil && state.needsDisclosure && s.stopped)
    #expect(state.shownRecipients.contains("Groq"))
    #expect(state.pendingText.map(\.text) == ["Preview the screen"])
}

@MainActor
@Test func firstLookKeepsTheDemoBrainWhileAGatewayIsSaved() throws {
    let state = onboardingState()
    state.autoStartBrain = true
    state.brainURL = "ws://127.0.0.1:8765/v1/session"
    state.consent = Disclosure.Consent()
    state.provider = "Magpie"
    state.model = "group/vision"
    var launched = false
    state.ensureBrain = { _, _ in launched = true }

    state.runFirstLook()

    #expect(launched && state.firstLook)
    #expect(state.brainProviderSpec == "fake:demo")
    #expect(!state.brainArguments.contains("--gateway-port"))
    #expect(state.brainAccounts.isEmpty)
}

@MainActor
@Test func aChangedGatewayTokenOrAnExternalBrainCannotApplyAPassingCheck() throws {
    let state = onboardingState()
    state.autoStartBrain = true
    state.brainURL = "ws://127.0.0.1:8765/v1/session"
    let profile = try #require(GatewayPlanner.Profile(gateway: .magpie, model: "group/vision", port: 3425))
    let provider = state.provider
    let account = try #require(profile.tokenAccount)
    state.brainKeys = { accounts in accounts.contains(account) ? [account: "new-fixture"] : [:] }

    #expect(state.startGatewayDryRun(profile, token: "old-fixture", replacingToken: false)?.contains("changed") == true)
    #expect(state.provider == provider && state.pendingText.isEmpty)

    state.autoStartBrain = false
    #expect(state.startGatewayDryRun(profile, token: "new-fixture", replacingToken: false) == AppState.gatewayBrainRequired)
    #expect(state.provider == provider && state.pendingText.isEmpty)
}
