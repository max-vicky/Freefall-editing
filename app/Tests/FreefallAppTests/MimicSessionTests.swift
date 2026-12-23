import Foundation
import FreefallClient
import FreefallCore
import Testing
@testable import FreefallApp

/// A task an earlier session left "active" in history.json never ends: it must
/// not refuse MIMIC for good. Anything really under way still does.
@MainActor
@Test func mimicIgnoresAnUnfinishedTaskOfAnEarlierSession() {
    let suite = "ai.korev.vox.mimic-session-tests"
    guard let store = UserDefaults(suiteName: suite) else { return }
    store.removePersistentDomain(forName: suite)
    defer { store.removePersistentDomain(forName: suite) }
    let state = AppState(store: store)
    state.tasks = [TaskRecord(id: "old", run: "s_before/3", title: "Open mail", state: "active", started: Date(), mode: "background")]
    #expect(state.pauseForMimic())
    #expect(!state.pauseForMimic(), "one MIMIC session at a time")
    state.mimicActive = false

    state.overlay.model.requestConfirm(id: "k1", summary: "Send the email", countdown: 60)
    #expect(!state.pauseForMimic())
    state.overlay.model.answerConfirm(false)

    state.status = .connected
    state.brainSession = "s_now"
    state.tasks = [TaskRecord(id: "t1", run: "s_now/1", title: "Find a file", state: "active", started: Date(), mode: "background")]
    #expect(!state.pauseForMimic())
}

/// An unreadable library is never overwritten, and saving works again once the
/// file is repaired.
@MainActor
@Test func mimicLibraryUnlocksOnceTheFileIsRepaired() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("mimic-" + UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("procedures.json")
    let recipe = MimicRecipe(id: UUID(), name: "Calcul", bundle: Mimic.practice, app: "Atelier de test", steps: [
        MimicStep(role: "exercise", label: "+1", identifier: "", previous: "", x: 0, y: 0, delay: 1),
    ])
    let broken = Data("{".utf8)
    try broken.write(to: file)
    let m = Mimic(testDirectory: dir)
    m.readLibrary()
    m.persist([recipe])
    #expect(try Data(contentsOf: file) == broken)

    try Data("[]".utf8).write(to: file)
    m.readLibrary()
    m.persist([recipe])
    #expect(m.library.count == 1)
}
