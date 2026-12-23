import Foundation

/// What stops a typed or spoken request before Freefall can act on it,
/// checked when the request is made, so a missing permission is named in the
/// answer card instead of the request going nowhere.
///
/// The usual case is an install done by someone else (or by an AI agent in a
/// terminal): the permissions end up on the terminal, not on Freefall.app,
/// and Freefall "does not take input". Each problem says it is Freefall that
/// needs the switch, where the switch is, and what to do after.
public enum InputReadiness {
    public enum Input: Sendable { case typed, spoken }

    public enum Microphone: String, Codable, Sendable {
        case allowed
        case notAsked = "not-asked"
        case denied
        case restricted
    }

    /// The app's own grants, read without prompting.
    public struct Permissions: Equatable, Sendable {
        /// `CGPreflightScreenCaptureAccess()`. It can say no while capture
        /// works (right after a grant, or after an update), so it is never
        /// the only evidence: see `screenFramesSeen`.
        public var screenRecording: Bool
        public var accessibility: Bool
        public var microphone: Microphone
        /// A real screen frame (not the gray self-test frame) arrived from
        /// the capture stream within `framesSeenWindow`. ScreenCaptureKit
        /// delivers no frame without the grant, so this proves it works.
        public var screenFramesSeen: Bool
        /// `CGPreflightListenEventAccess()`. Only Drive and Live (which run a
        /// session in Drive mode) need the listen-only input tap; Background,
        /// Dry-run and Guide keep working without it. Defaults true so older
        /// call sites and status files without the field stay unchanged.
        public var inputMonitoring: Bool

        public init(screenRecording: Bool, accessibility: Bool, microphone: Microphone,
                    screenFramesSeen: Bool = false, inputMonitoring: Bool = true) {
            self.screenRecording = screenRecording
            self.accessibility = accessibility
            self.microphone = microphone
            self.screenFramesSeen = screenFramesSeen
            self.inputMonitoring = inputMonitoring
        }

        /// Screen Recording works: macOS says so, or a frame just proved it.
        public var screenRecordingWorks: Bool { screenRecording || screenFramesSeen }
    }

    /// How recent a captured frame must be to count as proof of the grant.
    public static let framesSeenWindow: TimeInterval = 5

    /// True when `lastFrame` is within `framesSeenWindow` before `now`.
    public static func framesSeen(lastFrame: Date?, now: Date = Date()) -> Bool {
        guard let lastFrame else { return false }
        let age = now.timeIntervalSince(lastFrame)
        return age >= 0 && age <= framesSeenWindow
    }

    public struct Problem: Equatable, Sendable {
        /// Stable name, also written to the status file `freefall-client doctor` reads.
        public let id: String
        /// Short, for the companion (40 characters at most).
        public let short: String
        /// What is missing and how to fix it.
        public let full: String
    }

    static let settings = "System Settings > Privacy & Security"

    public static func screenRecording() -> Problem {
        Problem(id: "screen-recording", short: "Allow Screen Recording for Freefall",
                full: "Freefall cannot see the screen: Screen Recording is off for Freefall. Open \(settings) > "
                    + "Screen & System Audio Recording, turn on Freefall (not your terminal), then quit and reopen Freefall. "
                    + "If it is already on, remove Freefall with - and add this copy with +.")
    }

    /// Settings note for a switch that is on in System Settings but does not
    /// hold for this copy of Freefall: macOS keeps the grant of an older build
    /// (an update or a rebuild changes the signature). Nil when nothing is off.
    public static func staleGrantNote(_ p: Permissions, controlName: String = ControlPermission.name()) -> String? {
        var off: [String] = []
        if !p.screenRecordingWorks { off.append("Screen Recording") }
        if !p.accessibility { off.append(controlName) }
        if !p.inputMonitoring { off.append("Input Monitoring") }
        guard !off.isEmpty else { return nil }
        return "Already on for Freefall in System Settings? macOS can keep the entry of an older copy after an "
            + "update or a rebuild. In \(off.joined(separator: " and ")), select Freefall, remove it with -, "
            + "add this copy with +, then quit and reopen Freefall."
    }

    public static func accessibility(controlName: String = ControlPermission.name()) -> Problem {
        Problem(id: "accessibility",
                short: controlName == "Accessibility" ? "Allow Accessibility for Freefall" : "Allow Freefall in Protection Override",
                full: "Freefall cannot read or use other apps: \(controlName) is off for Freefall, so no screen is sent "
                    + "and nothing is clicked or typed. Open \(settings) > \(controlName), turn on Freefall "
                    + "(not your terminal). If it is already on, turn it off and on again, or remove Freefall with - "
                    + "and add this copy with +.")
    }

    public static func microphone(_ state: Microphone) -> Problem? {
        switch state {
        case .allowed, .notAsked:
            return nil  // not asked yet: starting the mic asks macOS
        case .denied:
            return Problem(id: "microphone", short: "Allow the microphone for Freefall",
                           full: "Freefall cannot hear you: the microphone is off for Freefall. Open \(settings) > "
                               + "Microphone and turn on Freefall, or type your request instead.")
        case .restricted:
            return Problem(id: "microphone", short: "The microphone is blocked here",
                           full: "Freefall cannot hear you: the microphone is restricted on this Mac (by a profile "
                               + "or Screen Time). Type your request instead.")
        }
    }

    /// Input Monitoring is only needed for the listen-only takeover tap:
    /// Drive, and Live while it runs in Drive mode.
    public static func inputMonitoring() -> Problem {
        Problem(id: "input-monitoring", short: "Allow Input Monitoring for Freefall",
                full: "Freefall cannot notice when you take over in Drive or Live: Input Monitoring is off for Freefall. "
                    + "Open \(settings) > Input Monitoring, turn on Freefall (not your terminal), then quit and reopen "
                    + "Freefall. If it is already on, remove Freefall with - and add this copy with +. "
                    + "Background and Dry-run do not need it.")
    }

    /// Every problem for this input, most basic first. Screen Recording and
    /// Accessibility matter in every mode: without Accessibility, frames are
    /// held (password fields cannot be hidden), so the model sees nothing.
    ///
    /// `mode` scopes the Input Monitoring requirement: Drive requires the
    /// tap, while Background, Dry-run, Guide and their spoken requests never
    /// do. Pass nil for the status file, which lists every grant the app is
    /// missing so `doctor` can name it regardless of the current mode.
    public static func problems(_ p: Permissions, for input: Input, mode: InputMode? = nil,
                                controlName: String = ControlPermission.name()) -> [Problem] {
        var out: [Problem] = []
        if input == .spoken, let mic = microphone(p.microphone) { out.append(mic) }
        if !p.screenRecordingWorks { out.append(screenRecording()) }
        if !p.accessibility { out.append(accessibility(controlName: controlName)) }
        if !p.inputMonitoring && (mode == nil || mode == .drive) { out.append(inputMonitoring()) }
        return out
    }

    /// The problem that stops this request, nil when it can go. Defaults to
    /// Background (the least demanding mode) so a missing-only Input
    /// Monitoring grant never blocks Background or Dry-run requests.
    public static func blocking(_ p: Permissions, for input: Input, mode: InputMode = .background,
                                controlName: String = ControlPermission.name()) -> Problem? {
        problems(p, for: input, mode: mode, controlName: controlName).first
    }

    // MARK: - Status file for `freefall-client doctor`

    /// What the app found, written to Application Support so `freefall-client doctor`
    /// (run in a terminal, whose own permissions are a different app's) can
    /// say what Freefall.app itself is missing. No keys, no text, no paths
    /// other than the app's own.
    public struct Status: Codable, Equatable, Sendable {
        public var version = 1
        public var checkedAt: String
        public var appPath: String
        /// What macOS's preflight says.
        public var screenRecording: Bool
        /// A captured frame arrived in the last few seconds. True with
        /// `screenRecording` false means the preflight was wrong.
        public var screenFramesSeen: Bool
        public var accessibility: Bool
        public var microphone: Microphone
        /// Missing Input Monitoring is listed in `problems` for doctor, but
        /// only blocks requests in Drive (see `InputReadiness.blocking`).
        public var inputMonitoring: Bool
        /// "saved", "missing" or "not-needed" for the selected model.
        public var modelKey: String
        public var provider: String
        /// Nil when the talk shortcut works.
        public var talkShortcutProblem: String?
        public var problems: [String]

        enum CodingKeys: String, CodingKey {
            case version, checkedAt = "checked_at", appPath = "app_path", screenRecording = "screen_recording"
            case screenFramesSeen = "screen_frames_seen", accessibility, microphone
            case inputMonitoring = "input_monitoring", modelKey = "model_key", provider
            case talkShortcutProblem = "talk_shortcut_problem", problems
        }

        public init(checkedAt: Date, appPath: String, permissions p: Permissions, provider: String,
                    modelKey: String, talkShortcutProblem: String?) {
            self.checkedAt = ISO8601DateFormatter().string(from: checkedAt)
            self.appPath = appPath
            screenRecording = p.screenRecording
            screenFramesSeen = p.screenFramesSeen
            accessibility = p.accessibility
            microphone = p.microphone
            inputMonitoring = p.inputMonitoring
            self.provider = provider
            self.modelKey = modelKey
            self.talkShortcutProblem = talkShortcutProblem
            var ids = InputReadiness.problems(p, for: .spoken).map(\.id)
            if modelKey == "missing" { ids.append("model-key") }
            if talkShortcutProblem != nil { ids.append("talk-shortcut") }
            problems = ids
        }

        /// Older `readiness.json` files predate Input Monitoring: treat it
        /// as granted so doctor does not invent a missing grant from absence.
        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            version = try c.decode(Int.self, forKey: .version)
            checkedAt = try c.decode(String.self, forKey: .checkedAt)
            appPath = try c.decode(String.self, forKey: .appPath)
            screenRecording = try c.decode(Bool.self, forKey: .screenRecording)
            screenFramesSeen = try c.decodeIfPresent(Bool.self, forKey: .screenFramesSeen) ?? false
            accessibility = try c.decode(Bool.self, forKey: .accessibility)
            microphone = try c.decode(Microphone.self, forKey: .microphone)
            inputMonitoring = try c.decodeIfPresent(Bool.self, forKey: .inputMonitoring) ?? true
            modelKey = try c.decode(String.self, forKey: .modelKey)
            provider = try c.decode(String.self, forKey: .provider)
            talkShortcutProblem = try c.decodeIfPresent(String.self, forKey: .talkShortcutProblem)
            problems = try c.decode([String].self, forKey: .problems)
        }
    }

    public static func statusURL(home: URL = FileManager.default.homeDirectoryForCurrentUser) -> URL {
        home.appendingPathComponent("Library/Application Support/Freefall/readiness.json")
    }

    /// Writes the status, readable by this user only. Never throws: a status
    /// that cannot be written only means doctor says "not recorded".
    public static func write(_ status: Status, to url: URL = statusURL()) {
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        guard let data = try? enc.encode(status) else { return }
        let dir = url.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true,
                                                 attributes: [.posixPermissions: 0o700])
        guard (try? data.write(to: url, options: .atomic)) != nil else { return }
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    }
}
