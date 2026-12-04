import CoreVideo
import Foundation

func check(_ condition: @autoclosure () -> Bool, _ message: String) {
    guard condition() else { fatalError(message) }
}

func pixels(width: Int, height: Int, value: UInt8 = 0) -> CVPixelBuffer {
    var buffer: CVPixelBuffer?
    let status = CVPixelBufferCreate(kCFAllocatorDefault, width, height,
                                     kCVPixelFormatType_32BGRA, nil, &buffer)
    check(status == kCVReturnSuccess && buffer != nil, "pixel buffer allocation")
    let result = buffer!
    check(CVPixelBufferLockBaseAddress(result, []) == kCVReturnSuccess, "test pixel lock")
    memset(CVPixelBufferGetBaseAddress(result)!, Int32(value),
           CVPixelBufferGetBytesPerRow(result) * height)
    CVPixelBufferUnlockBaseAddress(result, [])
    return result
}

func sequencePixels(_ value: Int) -> CVPixelBuffer {
    let buffer = pixels(width: 2400, height: 32)
    check(CVPixelBufferLockBaseAddress(buffer, []) == kCVReturnSuccess, "sequence pixel lock")
    let base = CVPixelBufferGetBaseAddress(buffer)!.assumingMemoryBound(to: UInt8.self)
    let row = 16 * CVPixelBufferGetBytesPerRow(buffer)
    let left = 468.0, contentWidth = 1896.0
    for bit in 0..<10 {
        for half in 0..<2 {
            let band = bit * 2 + half
            let x = Int(left + contentWidth * (Double(band) + 0.5) / 20)
            let bright = ((value >> bit) & 1) == (half == 0 ? 1 : 0)
            for channel in 0..<3 { base[row + x * 4 + channel] = bright ? 255 : 0 }
        }
    }
    CVPixelBufferUnlockBaseAddress(buffer, [])
    return buffer
}

@main struct CaptureTests {
    static func main() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }

        unsetenv("RTERM_CAPTURE_PROFILE")
        let ordinary = try FrameLog(directory.appendingPathComponent("ordinary.csv"),
                                    sequenceMode: false, outputScale: 2)
        let black = pixels(width: 100, height: 100)
        let same = pixels(width: 100, height: 100)
        let white = pixels(width: 100, height: 100, value: 255)
        let first = ordinary.comparePixels(black)
        let unchanged = ordinary.comparePixels(same)
        let changed = ordinary.comparePixels(white)
        check(first.status == "complete" && !first.changed && first.width == 100 && first.height == 100,
              "first ordinary frame")
        check(!unchanged.changed && changed.changed, "ordinary frame comparison")
        check(first.lockUs == nil && first.afterLockUs == nil, "profiling defaults off")
        try ordinary.finish()
        check(!FileManager.default.fileExists(atPath: directory.appendingPathComponent("capture-timings.csv").path),
              "disabled profile must not write a sidecar")

        setenv("RTERM_CAPTURE_PROFILE", "1", 1)
        let sequence = try FrameLog(directory.appendingPathComponent("sequence.csv"),
                                    sequenceMode: true, outputScale: 2)
        let code10 = sequencePixels(10), code11 = sequencePixels(11)
        let invalid = pixels(width: 2400, height: 32)
        let a = sequence.comparePixels(code10)
        let b = sequence.comparePixels(code10)
        let c = sequence.comparePixels(code11)
        let d = sequence.comparePixels(invalid)
        let e = sequence.comparePixels(code11)
        check(a.sequence == 10 && !a.changed && b.sequence == 10 && !b.changed, "initial sequence")
        check(c.sequence == 11 && c.changed, "changed sequence")
        check(d.sequence == -1 && !d.changed && e.sequence == 11 && !e.changed,
              "invalid sequence must not replace the previous code")
        check(c.lockUs != nil && c.afterLockUs != nil && c.lockUs! >= 0 && c.afterLockUs! >= 0,
              "opt-in lock and comparison timings")
        sequence.rememberTiming(c, timestamp: 123.5)
        try sequence.finish()
        let sidecar = try String(contentsOf: directory.appendingPathComponent("capture-timings.csv"),
                                 encoding: .utf8).split(separator: "\n")
        check(sidecar.count == 2 && sidecar[0] == "display_time,primary_lock_us,work_after_primary_lock_us",
              "profile sidecar columns and sample count")
        check(sidecar[1].hasPrefix("123.5,"), "profile timestamp")
        print("capture comparison and opt-in timing tests passed")
    }
}
