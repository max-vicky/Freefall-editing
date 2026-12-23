import Testing
@testable import FreefallClient

struct FrameGateDriftTests {
    @Test func reportsGradualChangesAgainstTheLastChangedFrame() {
        var gate = FrameGate(threshold: 6)
        var grid = [UInt8](repeating: 80, count: FrameGate.cols * FrameGate.rows)
        let changedCell = 10 * FrameGate.cols + 9
        #expect(gate.feed(grid, width: 1280, height: 800) == [0, 0, 1280, 800])

        grid[changedCell] = 84
        #expect(gate.feed(grid, width: 1280, height: 800) == nil)
        grid[changedCell] = 88
        #expect(gate.feed(grid, width: 1280, height: 800) == [45, 50, 5, 5])
        #expect(gate.feed(grid, width: 1280, height: 800) == nil)
    }

    @Test func reportsSeparateChangesSeparately() {
        var gate = FrameGate(threshold: 6)
        var grid = [UInt8](repeating: 80, count: FrameGate.cols * FrameGate.rows)
        _ = gate.feed(grid, width: 1280, height: 800)
        #expect(gate.changedRects == nil)  // first frame: everything may have changed
        grid[2 * FrameGate.cols + 3] = 200
        grid[150 * FrameGate.cols + 240] = 200
        grid[150 * FrameGate.cols + 241] = 200
        #expect(gate.feed(grid, width: 1280, height: 800) == [15, 10, 1195, 745])
        #expect(gate.changedRects == [[15, 10, 5, 5], [1200, 750, 10, 5]])
        #expect(gate.feed(grid, width: 1280, height: 800) == nil)
        #expect(gate.changedRects == [])
    }

    @Test func aChangeElsewhereDoesNotHideASlowFade() {
        var gate = FrameGate(threshold: 6)
        var grid = [UInt8](repeating: 80, count: FrameGate.cols * FrameGate.rows)
        _ = gate.feed(grid, width: 1280, height: 800)
        let fading = 80 * FrameGate.cols + 128
        grid[fading] = 84
        grid[0] = 200
        _ = gate.feed(grid, width: 1280, height: 800)
        #expect(gate.changedRects == [[0, 0, 5, 5]])
        grid[fading] = 88
        _ = gate.feed(grid, width: 1280, height: 800)
        #expect(gate.changedRects == [[640, 400, 5, 5]])
    }
}
