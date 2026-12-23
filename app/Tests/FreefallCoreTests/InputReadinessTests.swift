import Foundation
import Testing
@testable import FreefallCore

/// Input Monitoring is recorded for doctor and required only by Drive (and
/// Live running in Drive mode); Background and Dry-run requests work without it.
@Suite struct InputReadinessTests {
    func permissions(inputMonitoring: Bool) -> InputReadiness.Permissions {
        .init(screenRecording: true, accessibility: true, microphone: .allowed,
              inputMonitoring: inputMonitoring)
    }

    @Test func missingInputMonitoringIsRecordedButDoesNotBlockBackgroundOrDryRun() {
        let p = permissions(inputMonitoring: false)
        #expect(InputReadiness.problems(p, for: .typed).map(\.id) == ["input-monitoring"])
        #expect(InputReadiness.problems(p, for: .spoken).map(\.id) == ["input-monitoring"])
        #expect(InputReadiness.blocking(p, for: .typed, mode: .background) == nil)
        #expect(InputReadiness.blocking(p, for: .spoken, mode: .background) == nil)
        #expect(InputReadiness.blocking(p, for: .typed, mode: .dryRun) == nil)
        #expect(InputReadiness.blocking(p, for: .spoken, mode: .dryRun) == nil)
        #expect(InputReadiness.blocking(p, for: .typed, mode: .guide) == nil)
    }

    @Test func missingInputMonitoringBlocksDriveAndLiveInDriveMode() {
        let p = permissions(inputMonitoring: false)
        for input in [InputReadiness.Input.typed, .spoken] {
            let blocked = InputReadiness.blocking(p, for: input, mode: .drive)
            #expect(blocked?.id == "input-monitoring")
            #expect(blocked?.short == "Allow Input Monitoring for Freefall")
            #expect(blocked?.full.contains("Drive or Live") == true)
            #expect(blocked?.full.contains("Background and Dry-run do not need it") == true)
        }
        // A real grant lets the same Drive request through.
        #expect(InputReadiness.blocking(permissions(inputMonitoring: true), for: .spoken, mode: .drive) == nil)
    }

    @Test func staleGrantNoteIncludesInputMonitoring() {
        let note = InputReadiness.staleGrantNote(permissions(inputMonitoring: false))
        #expect(note?.contains("Input Monitoring") == true)
        #expect(InputReadiness.staleGrantNote(permissions(inputMonitoring: true)) == nil)
    }

    @Test func statusIncludesInputMonitoringAndItsProblem() throws {
        let status = InputReadiness.Status(checkedAt: Date(timeIntervalSince1970: 0), appPath: "/Applications/Freefall.app",
                                           permissions: permissions(inputMonitoring: false), provider: "OpenAI",
                                           modelKey: "saved", talkShortcutProblem: nil)
        #expect(status.inputMonitoring == false)
        #expect(status.problems == ["input-monitoring"])
        let data = try JSONEncoder().encode(status)
        let object = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        #expect(object["input_monitoring"] as? Bool == false)
        #expect((object["problems"] as? [String]) == ["input-monitoring"])
        #expect(try JSONDecoder().decode(InputReadiness.Status.self, from: data) == status)
    }

    @Test func oldStatusWithoutInputMonitoringDefaultsToAllowed() throws {
        let legacy = """
        {"version":1,"checked_at":"2027-01-15T07:57:00Z","app_path":"/Applications/Freefall.app",
         "screen_recording":true,"accessibility":true,"microphone":"allowed",
         "model_key":"saved","provider":"OpenAI","problems":[]}
        """
        let status = try JSONDecoder().decode(InputReadiness.Status.self, from: Data(legacy.utf8))
        #expect(status.inputMonitoring)
        #expect(status.problems.isEmpty)
        #expect(status.microphone == .allowed)
    }
}
