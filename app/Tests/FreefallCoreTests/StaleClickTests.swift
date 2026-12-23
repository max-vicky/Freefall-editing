import Testing
@testable import FreefallCore

/// A click is refused only when its target looks different from the frame it was chosen on.
@Suite struct StaleClickTests {
    let mapping = Mapping(shotW: 1280, shotH: 800, display: DisplayGeometry(id: 1, x: 0, y: 0, widthPt: 1280, heightPt: 800, scale: 1))
    let pause = (x: 640, y: 777)

    /// 5 x 5 pixel cells; `rects` ([x, y, w, h] in pixels) are drawn over a plain background.
    func picture(_ rects: [[Int]] = [], mapping m: Mapping? = nil) -> FramePicture? {
        var cells = [UInt8](repeating: 80, count: 256 * 160)
        for r in rects {
            for y in r[1] / 5..<(r[1] + r[3]) / 5 { for x in r[0] / 5..<(r[0] + r[2]) / 5 { cells[y * 256 + x] = 200 } }
        }
        return FramePicture(cells: cells, cols: 256, rows: 160, mapping: m ?? mapping)
    }

    func history(_ later: FramePicture?...) -> FrameHistory {
        var h = FrameHistory()
        h.record(seq: 1, ts: 0, changedRect: nil, picture: picture())
        for (i, p) in later.enumerated() { h.record(seq: UInt32(i + 2), ts: 1, changedRect: [0, 0, 1280, 800], picture: p) }
        return h
    }

    @Test func changesBesideTheTargetDoNotRefuse() {
        // A timer, a progress bar 21 px below the button, and moving text.
        #expect(!history(picture([[505, 795, 25, 5], [630, 795, 20, 5], [1020, 400, 240, 110]])).isStale(seq: 1, now: 3, point: pause))
    }

    @Test func aTargetThatLooksTheSameAgainDoesNotRefuse() {
        #expect(!history(picture([[635, 770, 5, 20]]), picture()).isStale(seq: 1, now: 3, point: pause))  // a caret blinked
    }

    @Test func aCoveredOrChangedTargetRefuses() {
        #expect(history(picture([[400, 300, 480, 495]])).isStale(seq: 1, now: 3, point: pause))  // a dialog
        #expect(history(picture([[630, 770, 15, 15]])).isStale(seq: 1, now: 3, point: pause))  // another icon
    }

    @Test func aMovedWindowOrMissingPictureFallsBackToTheChangedArea() {
        var moved = mapping
        moved.display.x = 40
        #expect(history(picture(mapping: moved)).isStale(seq: 1, now: 3, point: pause))
        #expect(history(nil).isStale(seq: 1, now: 3, point: pause))
    }

    @Test func edgesOfTheScreenAreInRange() {
        for p in [(x: 0, y: 0), (x: 1279, y: 799), (x: 1280, y: 800)] { #expect(!history(picture()).isStale(seq: 1, now: 3, point: p)) }
    }

    @Test func theSameSpotIsRefusedOnceNotForever() {
        var h = history(picture([[600, 740, 80, 60]]))
        let first = h.refuses(seq: 1, now: 3, point: pause)
        let again = h.refuses(seq: 1, now: 3.1, point: pause)  // still chosen from the old frame
        h.record(seq: 3, ts: 3.2, changedRect: [600, 740, 80, 60], picture: picture())
        let fresh = h.refuses(seq: 2, now: 5, point: pause)  // chosen again from a newer one
        let next = h.refuses(seq: 2, now: 5, point: pause)  // which used up the exception
        #expect([first, again, fresh, next] == [true, true, false, true])
    }

    @Test func aRefusalElsewhereDoesNotExcuseThisSpot() {
        var h = history(picture([[0, 0, 1280, 800]]))
        let elsewhere = h.refuses(seq: 1, now: 3, point: (x: 100, y: 100))
        h.record(seq: 3, ts: 3, changedRect: [0, 0, 1280, 800], picture: picture())
        let here = h.refuses(seq: 2, now: 5, point: pause)
        #expect(elsewhere && here)
    }
}
