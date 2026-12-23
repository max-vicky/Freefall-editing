import SwiftUI
import FreefallCore
import FreefallClient

struct GatewaySetupSection: View {
    @ObservedObject var state: AppState
    @ViewState private var gateway = GatewayPlanner.magpie
    @ViewState private var model = ""
    @ViewState private var port = "3425"
    @ViewState private var token = ""
    @ViewState private var checking = false
    @ViewState private var result: GatewayPlanner.Check?
    @ViewState private var verified: Verified?
    @ViewState private var problem: String?
    @ViewState private var startedDryRun = false

    init(state: AppState) { self.state = state }

    private struct Verified {
        let profile: GatewayPlanner.Profile
        let token: String?
        let replacingToken: Bool
    }

    private var profile: GatewayPlanner.Profile? {
        Int(port.trimmingCharacters(in: .whitespaces)).flatMap {
            GatewayPlanner.Profile(gateway: gateway, model: model, port: $0)
        }
    }

    var body: some View {
        Section("Local model gateway") {
            Group {
                Picker("Gateway", selection: $gateway) {
                    ForEach(GatewayPlanner.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                TextField("Port at 127.0.0.1", text: $port)
                TextField(gateway == .magpie ? "Model ID" : "Claude Code model alias", text: $model)
                if gateway == .magpie {
                    SecureField("Gateway token (optional)", text: Binding(get: { token }, set: {
                        token = $0
                        invalidate()
                    }))
                    if let account = profile?.tokenAccount, KeychainStore.has(account: account) {
                        Text("Leave the token blank to use the one saved for this port.").font(T.caption).foregroundStyle(P.ink2)
                    }
                }
            }.disabled(checking)

            Text(gateway == .magpie
                 ? "Start Magpie and enter its full model ID or a group ID. A blank token uses Magpie’s local default when no token is saved."
                 : "Start Claude Code Routing in CC Switch and enter the alias sent by Claude Code. CC Switch supplies the upstream credential.")
                .font(T.callout).foregroundStyle(P.ink2)
            Text("The check sends one generated image through the gateway and may use model quota. The gateway can forward requests to its upstream model.")
                .font(T.callout).foregroundStyle(P.ink2)

            HStack {
                Button("Check Model", action: check)
                    .disabled(profile == nil || checking)
                if checking { ProgressView().controlSize(.small).accessibilityLabel("Checking model") }
                Button("Start Dry-run", action: startDryRun)
                    .disabled(!state.canUseGateway || verified == nil || verified?.profile != profile || startedDryRun)
            }
            if !state.canUseGateway { Text(AppState.gatewayBrainRequired).font(T.callout).foregroundStyle(P.ink2) }
            if let result {
                Label(result.message, systemImage: result == .ready ? "checkmark.circle" : "exclamationmark.triangle")
                    .font(T.callout)
            }
            if let problem { Text(problem).font(T.callout).foregroundStyle(.red) }
            if startedDryRun { dryRunStatus }
        }
        .onAppear {
            if let active = state.gatewayProfile {
                gateway = active.gateway
                model = active.model
                port = String(active.port)
            }
        }
        .onChange(of: gateway) { _, new in
            model = state.gatewayProfile?.gateway == new ? state.model : new.defaultModel
            port = String(state.gatewayPort(new))
            token = ""
            invalidate()
        }
        .onChange(of: model) { _, _ in invalidate() }
        .onChange(of: port) { _, _ in invalidate() }
    }

    @ViewBuilder private var dryRunStatus: some View {
        switch state.demo {
        case .idle: EmptyView()
        case .running:
            Text(state.needsDisclosure ? "Review where screen data will go to continue." : "Running a dry run on your screen.")
                .font(T.callout)
            if state.needsDisclosure { Button("Review Sharing", action: state.showDisclosure) }
        case .done(let planned, let said):
            Text(said.isEmpty ? "Dry-run finished. \(planned) steps planned." : said).font(T.callout)
        case .failed(let reason):
            Text(reason).font(T.callout).foregroundStyle(.red)
            Button("Retry Dry-run") { startedDryRun = false; startDryRun() }
        }
    }

    private func invalidate() {
        result = nil
        verified = nil
        problem = nil
        startedDryRun = false
    }

    private func check() {
        guard let profile, !checking else { return }
        invalidate()
        checking = true
        let draft = token.trimmingCharacters(in: .whitespacesAndNewlines)
        let replacing = profile.tokenAccount != nil && !draft.isEmpty
        let token = replacing ? draft : profile.tokenAccount.flatMap { KeychainStore.read(account: $0) }
        Task {
            let checked = await Task.detached(priority: .userInitiated) {
                Self.runCheck(profile, token: token)
            }.value
            checking = false
            guard self.profile == profile, self.token.trimmingCharacters(in: .whitespacesAndNewlines) == draft else { return }
            result = checked
            if checked == .ready { verified = Verified(profile: profile, token: token, replacingToken: replacing) }
        }
    }

    private func startDryRun() {
        guard let verified, verified.profile == profile else { return }
        problem = state.startGatewayDryRun(verified.profile, token: verified.token, replacingToken: verified.replacingToken)
        startedDryRun = problem == nil
        if startedDryRun {
            // Retain only the saved token for retries; drop the draft.
            token = ""
            self.verified = Verified(profile: verified.profile, token: verified.token, replacingToken: false)
        }
    }

    nonisolated private static func runCheck(_ profile: GatewayPlanner.Profile, token: String?) -> GatewayPlanner.Check {
        let args = profile.checkArguments
        guard let command = try? BrainProcess.tool(args) else { return .unavailable }
        let keys = token.map { [GatewayPlanner.magpieTokenEnvironment: $0] } ?? [:]
        let environment = BrainLaunch.childEnvironment(base: ProcessInfo.processInfo.environment, keys: keys)
        let runner = UpdateCheck.Runner(command: command, environment: environment)
        return GatewayPlanner.Check.read(runner.run(["-m", "freefall.cli"] + args, timeout: 26))
    }
}
