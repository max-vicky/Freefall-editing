import Testing
import FreefallCore
@testable import FreefallClient

private let unknown = " (the focused element is unknown)"

private func line(_ summary: String, flagged: Bool? = true) -> Substring? {
    var r = ConfirmRequest(confirmID: "c", cmdID: nil, summary: summary, countdown: 60)
    r.focus_unknown = flagged
    return ClientSession.unknownFocusLine(r)
}

private func rechecks(_ summary: String, flagged: Bool? = true) -> Bool {
    line(summary, flagged: flagged).map(ClientSession.typesPlainText) ?? false
}

/// Text that ends in the reason's own words, sent for another reason such as risk.
@Test func typedTextCannotFakeTheReason() {
    let faked = "type \"my password is x\"" + unknown
    for flagged in [nil, false] {
        #expect(!rechecks(faked, flagged: flagged))
    }
    #expect(!rechecks(faked + unknown))
}

private let stillAsks: [String] = [
    "type \"hello there\"",
    "press return (button \"Delete\")",
    "press return (the focused element is text field \"Message\", where Return may send)",
    "press space\(unknown)",
    "press cmd+return\(unknown)",
    "click 10 10\(unknown)",
    "type \"a\\n b\"\(unknown)",
    "type \"a\\t b\"\(unknown)",
    "type \"a\t b\"\(unknown)",
    "type \"a\u{2028}b c\"\(unknown)",
    "type \"a\u{2029}b c\"\(unknown)",
    "press return\(unknown) (held: cmd)",
    "type \"a b\"\(unknown) (held: cmd)",
]

@Test(arguments: stillAsks)
func everythingElseStillAsks(summary: String) {
    #expect(!rechecks(summary))
}

@Test func plainTypingIsCheckedAgainButReturnIsNot() {
    #expect(rechecks("type \"Thanks for letting me know.\"" + unknown))
    #expect(!rechecks("press return" + unknown))
}
