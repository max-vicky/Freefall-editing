import CoreGraphics
import Foundation

/// Cheap change detection for screen frames: a dense 256 x 160 luma sample
/// grid per frame (one point every ~5 px of a 1280 px frame); a frame counts
/// as changed when any point moves by more than `threshold`. Returns the
/// changed region in frame pixels. Pure, unit tested.
///
/// The grid used to be 32 x 20 with four points per cell, which missed small
/// changes such as a few typed characters or a label update. ScreenCaptureKit
/// then stops delivering frames for the idle screen, so the brain planned and
/// verified on a frame from before the action until something else moved.
public struct FrameGate {
    public static let cols = 256, rows = 160
    public var threshold: Int
    public private(set) var last: [UInt8]?
    /// Where the last `feed` saw changes, as separate `[x, y, w, h]` rects in
    /// frame pixels. The rect `feed` returns is the box around all of them,
    /// which also covers everything in between. Empty when nothing changed;
    /// nil when unknown (first frame, or too scattered to list), so callers
    /// fall back to the returned rect.
    public private(set) var changedRects: [[Int]]?
    static let maxRects = 512

    public init(threshold: Int = 6) { self.threshold = threshold }

    /// Sample a luma grid from 32-bit BGRA (or RGBA) pixels.
    public static func grid(bytes: UnsafeRawPointer, width: Int, height: Int, bytesPerRow: Int) -> [UInt8] {
        var out = [UInt8](repeating: 0, count: cols * rows)
        let p = bytes.assumingMemoryBound(to: UInt8.self)
        // Sample at cell centers so a cell's point is not always its first pixel.
        let xs = (0..<cols).map { min(width - 1, ($0 * width + width / 2) / cols) * 4 }
        for r in 0..<rows {
            let row = p + min(height - 1, (r * height + height / 2) / rows) * bytesPerRow
            for c in 0..<cols {
                let o = xs[c]
                out[r * cols + c] = UInt8((Int(row[o]) * 29 + Int(row[o + 1]) * 150 + Int(row[o + 2]) * 77) >> 8)
            }
        }
        return out
    }

    /// Feed a grid; returns nil when unchanged, else the changed rect
    /// `[x, y, w, h]` in a `width` x `height` frame.
    public mutating func feed(_ grid: [UInt8], width: Int, height: Int) -> [Int]? {
        guard let prev = last, prev.count == grid.count else {
            last = grid
            changedRects = nil
            return [0, 0, width, height]
        }
        var baseline = prev
        var minC = Int.max, minR = Int.max, maxC = -1, maxR = -1
        // Runs of changed cells, row by row; a run directly below one with the
        // same columns extends it. In cells: (first col, last col, first row, last row).
        var runs: [(c0: Int, c1: Int, r0: Int, r1: Int)] = []
        var open: [Int: Int] = [:]  // c0 -> index in `runs` of a run ending on the previous row
        for r in 0..<Self.rows {
            var next: [Int: Int] = [:]
            var c = 0
            while c < Self.cols {
                guard abs(Int(grid[r * Self.cols + c]) - Int(prev[r * Self.cols + c])) > threshold else {
                    c += 1
                    continue
                }
                let c0 = c
                while c < Self.cols, abs(Int(grid[r * Self.cols + c]) - Int(prev[r * Self.cols + c])) > threshold {
                    // Only cells reported as changed move their baseline, so a
                    // slow fade keeps accumulating while other areas change.
                    baseline[r * Self.cols + c] = grid[r * Self.cols + c]
                    c += 1
                }
                let c1 = c - 1
                minC = min(minC, c0); maxC = max(maxC, c1); minR = min(minR, r); maxR = max(maxR, r)
                if let i = open[c0], runs[i].c1 == c1 {
                    runs[i].r1 = r
                    next[c0] = i
                } else {
                    runs.append((c0, c1, r, r))
                    next[c0] = runs.count - 1
                }
            }
            open = next
        }
        guard maxC >= 0 else {
            changedRects = []
            return nil
        }
        last = baseline
        let cw = Double(width) / Double(Self.cols), rh = Double(height) / Double(Self.rows)
        func rect(_ c0: Int, _ c1: Int, _ r0: Int, _ r1: Int) -> [Int] {
            let x = Int(Double(c0) * cw), y = Int(Double(r0) * rh)
            return [x, y, Int(Double(c1 + 1) * cw) - x, Int(Double(r1 + 1) * rh) - y]
        }
        changedRects = runs.count > Self.maxRects ? nil : runs.map { rect($0.c0, $0.c1, $0.r0, $0.r1) }
        return rect(minC, maxC, minR, maxR)
    }

    public mutating func reset() {
        last = nil
        changedRects = nil
    }
}
