import Foundation

public enum GatewayPlanner: String, CaseIterable, Sendable {
    case magpie = "Magpie"
    case ccSwitch = "CC Switch"

    public var vendor: String { self == .magpie ? "magpie" : "cc-switch" }
    public var defaultPort: Int { self == .magpie ? 3425 : 15721 }
    public var defaultModel: String { self == .magpie ? "" : "claude-sonnet-5" }
    public var portSetting: String { "gatewayPort.\(vendor)" }
    public static let magpieTokenEnvironment = "MAGPIE_GATEWAY_API_KEY"

    public init?(vendor: String) {
        guard let gateway = Self.allCases.first(where: { $0.vendor == vendor }) else { return nil }
        self = gateway
    }

    public func port(in defaults: UserDefaults) -> Int {
        let port = defaults.integer(forKey: portSetting)
        return (1...65535).contains(port) ? port : defaultPort
    }

    public struct Profile: Equatable, Sendable {
        public let gateway: GatewayPlanner
        public let model: String
        public let port: Int

        public init?(gateway: GatewayPlanner, model: String, port: Int) {
            let model = model.trimmingCharacters(in: .whitespacesAndNewlines)
            guard (1...65535).contains(port), !model.isEmpty, model.utf8.count <= 240,
                  model.rangeOfCharacter(from: .whitespacesAndNewlines.union(.controlCharacters)) == nil else { return nil }
            self.gateway = gateway
            self.model = model
            self.port = port
        }

        public var spec: String { "\(gateway.vendor):\(model)" }
        public var recipient: String { "\(gateway.rawValue) (127.0.0.1:\(port)) and its upstream model" }
        public var portArguments: [String] { ["--gateway-port", String(port)] }
        public var checkArguments: [String] { ["gateway-check", "--provider", spec] + portArguments }

        /// A token saved for one port must never be sent automatically to another.
        public var tokenAccount: String? {
            gateway == .magpie ? "MAGPIE_GATEWAY_\(port)_API_KEY" : nil
        }
    }

    public enum Check: String, Decodable, Sendable {
        case ready, invalid, connection, auth, limit, route, request, image, timeout, unavailable

        public var message: String {
            switch self {
            case .ready: return "The gateway accepted the request and the model read the test image."
            case .invalid: return "Enter the model ID and a port from 1 to 65535."
            case .connection: return "Could not connect. Start the gateway and check its local port."
            case .auth: return "The gateway or upstream provider refused authentication. Check the gateway token and routing settings."
            case .limit: return "The gateway or model reported a rate or usage limit. Check its usage before retrying."
            case .route: return "The gateway could not find the route or model. Check the model ID and enable routing."
            case .request: return "The route did not return a usable reply. Check its model ID, image support and request log."
            case .image: return "The model did not read the test image. Choose a vision model and check that the route forwards images."
            case .timeout: return "The model check timed out. Check the gateway's request log and try again."
            case .unavailable: return "Could not run the model check. Check your Freefall installation."
            }
        }

        private struct Reply: Decodable { let result: Check }

        public static func read(_ data: Data?) -> Check {
            guard let data, let reply = try? JSONDecoder().decode(Reply.self, from: data) else { return .unavailable }
            return reply.result
        }
    }
}
