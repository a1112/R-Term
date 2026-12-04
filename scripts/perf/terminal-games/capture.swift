// Record changes to the game area of one R-Term window. All times use mach uptime.
import AppKit
import CoreMedia
import CoreVideo
import Darwin
import ScreenCaptureKit

enum CaptureError: Error {
    case usage, screenRecordingPermissionRequired, windowNotFound, appDidNotExit
    case windowNotContainedInOneDisplay, windowMovedDuringCapture
}

final class FrameLog: NSObject, SCStreamOutput, SCStreamDelegate {
    typealias PixelObservation = (changed: Bool, status: String, width: Int, height: Int,
                                  comparisonUs: Double, sequence: Int?, lockUs: Double?, afterLockUs: Double?)
    let output: FileHandle
    let outputURL: URL
    var previous: CVPixelBuffer?
    var previousSequence: Int?
    var timebase = mach_timebase_info_data_t()
    let sequenceMode: Bool
    let outputScale: CGFloat
    let profileCapture: Bool
    private var captureTimings: [(Double, Double, Double)] = []
    private let shutdownLock = NSLock()
    private var stopping = false

    init(_ url: URL, sequenceMode: Bool, outputScale: CGFloat) throws {
        self.sequenceMode = sequenceMode
        self.outputScale = outputScale
        self.outputURL = url
        self.profileCapture = ProcessInfo.processInfo.environment["RTERM_CAPTURE_PROFILE"] == "1"
        try Data().write(to: url)
        output = try FileHandle(forWritingTo: url)
        mach_timebase_info(&timebase)
    }

    private var isStopping: Bool {
        shutdownLock.lock()
        defer { shutdownLock.unlock() }
        return stopping
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        if isStopping { return }
        fputs("Window capture interrupted: \(error)\n", stderr)
        exit(1)
    }

    func beginShutdown() {
        shutdownLock.lock()
        stopping = true
        shutdownLock.unlock()
    }

    func rememberTiming(_ observation: PixelObservation, timestamp: Double) {
        if let lock = observation.lockUs, let afterLock = observation.afterLockUs {
            captureTimings.append((timestamp, lock, afterLock))
        }
    }

    func finish() throws {
        try output.close()
        guard profileCapture else { return }
        var csv = "display_time,primary_lock_us,work_after_primary_lock_us\n"
        for (timestamp, lock, afterLock) in captureTimings {
            csv += "\(timestamp),\(lock),\(afterLock)\n"
        }
        let path = outputURL.deletingLastPathComponent().appendingPathComponent("capture-timings.csv")
        try csv.write(to: path, atomically: true, encoding: .utf8)
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, !isStopping else { return }
        let meta = (CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false)
                    as? [[SCStreamFrameInfo: Any]])?.first
        // ScreenCaptureKit's displayTime is in mach_absolute_time units, as is Python's monotonic clock.
        let arrived = mach_absolute_time()
        let displayTicks = meta?[.displayTime] as? UInt64
        let ticks = displayTicks ?? arrived
        let timestamp = CMClockMakeHostTimeFromSystemUnits(ticks).seconds
        let clock = displayTicks == nil ? "callback" : "display"
        let callbackDelay = displayTicks.map {
            (Double(arrived) - Double($0)) * Double(timebase.numer) / Double(timebase.denom) / 1_000
        }
        func record(_ changed: Bool, _ status: String, _ width: Int = 0, _ height: Int = 0,
                    _ comparisonMicroseconds: Double = 0, _ sequence: Int? = nil) {
            let delay = callbackDelay.map { String($0) } ?? ""
            let code = sequenceMode ? ",\(sequence.map(String.init) ?? "")" : ""
            output.write(Data("\(timestamp),\(changed ? 1 : 0),\(status),\(width),\(height),\(comparisonMicroseconds),\(clock),\(delay)\(code)\n".utf8))
        }
        guard let rawStatus = meta?[.status] as? Int,
              let status = SCFrameStatus(rawValue: rawStatus) else {
            record(false, "unknown")
            return
        }
        guard status == .complete else {
            let name: String
            switch status {
            case .idle: name = "idle"
            case .blank: name = "blank"
            case .suspended: name = "suspended"
            case .started: name = "started"
            case .stopped: name = "stopped"
            default: name = "unknown"
            }
            record(false, name)
            return
        }
        guard displayTicks != nil else { record(false, "no_display_time"); return }
        guard buffer.isValid, let pixels = buffer.imageBuffer else { record(false, "invalid"); return }
        let observation = comparePixels(pixels)
        // comparePixels has exited its lock scopes before either this file write
        // or the optional in-memory diagnostic sample.
        record(observation.changed, observation.status, observation.width, observation.height,
               observation.comparisonUs, observation.sequence)
        rememberTiming(observation, timestamp: timestamp)
    }

    func comparePixels(_ pixels: CVPixelBuffer) -> PixelObservation {
        let started = mach_absolute_time()
        guard CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess else {
            return (false, "lock_failed", 0, 0, 0, nil, nil, nil)
        }
        defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
        let locked = profileCapture ? mach_absolute_time() : 0
        guard let base = CVPixelBufferGetBaseAddress(pixels) else {
            return (false, "invalid", 0, 0, 0, nil, nil, nil)
        }
        let width = CVPixelBufferGetWidth(pixels), height = CVPixelBufferGetHeight(pixels)
        let rowBytes = CVPixelBufferGetBytesPerRow(pixels)
        func result(_ changed: Bool, _ sequence: Int? = nil) -> PixelObservation {
            let ended = mach_absolute_time()
            let toMicroseconds = Double(timebase.numer) / Double(timebase.denom) / 1_000
            let total = Double(ended - started) * toMicroseconds
            let lock = profileCapture ? Double(locked - started) * toMicroseconds : nil
            let afterLock = profileCapture ? Double(ended - locked) * toMicroseconds : nil
            return (changed, "complete", width, height, total, sequence, lock, afterLock)
        }
        if sequenceMode {
            let sequence = decodeSequence(base, width, height, rowBytes)
            let changed = sequence >= 0 && previousSequence.map { $0 != sequence } == true
            if sequence >= 0 { previousSequence = sequence }
            return result(changed, sequence)
        }
        // Includes the Moon Buggy ground near the bottom, excludes the sidebar, HUD and composer.
        let left = width * 24 / 100, right = width * 95 / 100
        let top = height * 14 / 100, bottom = height * 86 / 100
        let span = (right - left) * 4
        var changed = false
        // Retain just the preceding surface. The pool cannot recycle it while
        // retained, so there is no need to copy a Retina-sized ROI per sample.
        if let prior = previous, CVPixelBufferGetWidth(prior) == width, CVPixelBufferGetHeight(prior) == height {
            guard CVPixelBufferLockBaseAddress(prior, .readOnly) == kCVReturnSuccess else {
                return (false, "lock_failed", 0, 0, 0, nil, nil, nil)
            }
            defer { CVPixelBufferUnlockBaseAddress(prior, .readOnly) }
            guard let old = CVPixelBufferGetBaseAddress(prior) else {
                return (false, "invalid", 0, 0, 0, nil, nil, nil)
            }
            let oldStride = CVPixelBufferGetBytesPerRow(prior)
            for y in top..<bottom {
                let source = base.advanced(by: y * rowBytes + left * 4)
                let saved = old.advanced(by: y * oldStride + left * 4)
                if memcmp(source, saved, span) != 0 {
                    changed = true
                    break
                }
            }
        }
        previous = pixels
        return result(changed)
    }

    // The frame generator fills the terminal with ten pairs of inverse bands.
    // Sample each band at its center, where glyph anti-aliasing cannot occur.
    func decodeSequence(_ base: UnsafeMutableRawPointer, _ width: Int, _ height: Int, _ rowBytes: Int) -> Int {
        let points = CGFloat(width) / outputScale
        let rail = min(max(points * 0.18, 164), 218)
        let left = (rail + 18) * outputScale
        let contentWidth = CGFloat(width) - (rail + 36) * outputScale
        guard contentWidth > 0 else { return -1 }
        let bytes = base.assumingMemoryBound(to: UInt8.self)
        var value = 0
        for bit in 0..<10 {
            var pair = [Int]()
            for half in 0..<2 {
                let band = bit * 2 + half
                let x = Int(left + contentWidth * (CGFloat(band) + 0.5) / 20)
                let y = height / 2
                guard x >= 0 && x < width else { return -1 }
                let offset = y * rowBytes + x * 4
                let blue = Int(bytes[offset]), green = Int(bytes[offset+1]), red = Int(bytes[offset+2])
                if max(red, green, blue) < 80 {
                    pair.append(0)
                } else if min(red, green, blue) > 180 {
                    pair.append(1)
                } else { return -1 }
            }
            guard pair[0] != pair[1] else { return -1 }
            value |= pair[0] << bit
        }
        return value
    }
}

#if !CAPTURE_TEST
@MainActor final class ForegroundLog: NSObject {
    struct Sample: Encodable {
        let time: Double
        let targetActive: Bool
    }

    private let pid: pid_t
    private let workspace = NSWorkspace.shared
    private var samples: [Sample] = []

    init(pid: pid_t) {
        self.pid = pid
        super.init()
        let notifications = workspace.notificationCenter
        notifications.addObserver(self, selector: #selector(didActivate(_:)),
                                  name: NSWorkspace.didActivateApplicationNotification, object: nil)
        notifications.addObserver(self, selector: #selector(didDeactivate(_:)),
                                  name: NSWorkspace.didDeactivateApplicationNotification, object: nil)
        record(workspace.frontmostApplication?.processIdentifier == pid)
    }

    @objc private func didActivate(_ notification: Notification) {
        guard let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else {
            return
        }
        record(app.processIdentifier == pid)
    }

    @objc private func didDeactivate(_ notification: Notification) {
        guard let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication,
              app.processIdentifier == pid else { return }
        record(false)
    }

    private func record(_ targetActive: Bool) {
        let time = CMClockMakeHostTimeFromSystemUnits(mach_absolute_time()).seconds
        samples.append(Sample(time: time, targetActive: targetActive))
    }

    func finish(nextTo output: URL) throws {
        record(workspace.frontmostApplication?.processIdentifier == pid)
        workspace.notificationCenter.removeObserver(self)
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let path = output.deletingLastPathComponent().appendingPathComponent("foreground.json")
        try encoder.encode(samples).write(to: path, options: .atomic)
    }
}

@main struct Capture {
    @MainActor static func launch(_ args: [String]) async throws {
        let options = NSWorkspace.OpenConfiguration()
        options.createsNewApplicationInstance = true
        options.activates = true
        let state = URL(fileURLWithPath: args[4]).deletingLastPathComponent().appendingPathComponent("state")
        var environment = ["SHELL": args[3], "RTERM_GAME_BENCH_CONFIG": args[4],
                           "XDG_STATE_HOME": state.path]
        if args.count == 6 {
            environment["WEZTERM_CONFIG_FILE"] = args[5]
        }
        for key in ["RTERM_MACOS_DISPLAY_LINK", "RTERM_MACOS_DISPLAY_LINK_BURST",
                    "RTERM_MACOS_DISPLAY_LINK_LATE", "RTERM_MACOS_DISPLAY_LINK_DIAGNOSTICS",
                    "RTERM_MACOS_REDRAW_TOLERANCE"] {
            if let value = ProcessInfo.processInfo.environment[key], value == "0" || value == "1" {
                environment[key] = value
            }
        }
        if let trace = ProcessInfo.processInfo.environment["RTERM_SEQUENCE_TRACE"] {
            environment["RTERM_SEQUENCE_TRACE"] = trace
        }
        options.environment = environment
        let app = try await NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: args[2]),
                                                               configuration: options)
        print(app.processIdentifier)
        fflush(stdout)
        await Task.detached { _ = FileHandle.standardInput.readDataToEndOfFile() }.value
        if !app.isTerminated {
            app.terminate()
            for _ in 0..<25 where !app.isTerminated { try await Task.sleep(nanoseconds: 100_000_000) }
        }
        if !app.isTerminated {
            app.forceTerminate()
            for _ in 0..<25 where !app.isTerminated { try await Task.sleep(nanoseconds: 100_000_000) }
        }
        if !app.isTerminated { throw CaptureError.appDidNotExit }
    }

    @MainActor static func run() async throws {
        _ = NSApplication.shared
        _ = CGMainDisplayID()
        if (5...6).contains(CommandLine.arguments.count) && CommandLine.arguments[1] == "--launch" {
            try await launch(CommandLine.arguments)
            return
        }
        guard (4...7).contains(CommandLine.arguments.count),
              let pid = Int32(CommandLine.arguments[1]),
              let captureHz = Int32(CommandLine.arguments[3]), captureHz > 0 else {
            throw CaptureError.usage
        }
        let scaleMode = CommandLine.arguments.count >= 5 ? CommandLine.arguments[4] : "native"
        let sourceMode = CommandLine.arguments.count >= 6 ? CommandLine.arguments[5] : "window"
        let sequenceMode = CommandLine.arguments.count == 7 && CommandLine.arguments[6] == "sequence"
        guard CommandLine.arguments.count < 7 || sequenceMode else { throw CaptureError.usage }
        guard scaleMode == "native" || scaleMode == "logical" else { throw CaptureError.usage }
        guard sourceMode == "window" || sourceMode == "display" else { throw CaptureError.usage }
        guard CGPreflightScreenCaptureAccess() else { throw CaptureError.screenRecordingPermissionRequired }
        var found: SCWindow?
        var previousFrame = CGRect.null
        var stableBounds = 0
        for _ in 0..<60 {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            found = content.windows.first(where: {
                $0.owningApplication?.processID == pid && $0.windowLayer == 0 && $0.frame.width >= 600
            })
            if let frame = found?.frame {
                stableBounds = frame == previousFrame ? stableBounds + 1 : 0
                previousFrame = frame
                if stableBounds >= 3 { break }
            } else {
                stableBounds = 0
            }
            try await Task.sleep(nanoseconds: 100_000_000)
        }
        guard let window = found, stableBounds >= 3 else { throw CaptureError.windowNotFound }
        let filter: SCContentFilter
        let sourceRect: CGRect?
        if sourceMode == "display" {
            let available = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            guard let display = available.displays.first(where: { $0.frame.contains(window.frame) }) else {
                throw CaptureError.windowNotContainedInOneDisplay
            }
            // The filter includes only the benchmark window, so other windows
            // and desktop content cannot be captured by this display stream.
            filter = SCContentFilter(display: display, including: [window])
            let windowRect = CGRect(x: window.frame.minX - display.frame.minX,
                                    y: window.frame.minY - display.frame.minY,
                                    width: window.frame.width, height: window.frame.height)
            // The numbered test paints vertical bands across every terminal
            // row. A native-resolution scan line reads every bit while avoiding
            // a full Retina framebuffer copy at each display refresh.
            sourceRect = sequenceMode
                ? CGRect(x: windowRect.minX, y: windowRect.midY.rounded() - 8, width: windowRect.width, height: 16)
                : windowRect
        } else {
            filter = SCContentFilter(desktopIndependentWindow: window)
            sourceRect = nil
        }
        let config = SCStreamConfiguration()
        if let sourceRect { config.sourceRect = sourceRect }
        let scale: CGFloat
        if #available(macOS 14.0, *) {
            scale = CGFloat(filter.pointPixelScale)
            config.captureResolution = .best
        } else {
            scale = NSScreen.main?.backingScaleFactor ?? 1
        }
        let pixelScale = scale > 0 ? scale : 1
        let outputScale: CGFloat = scaleMode == "logical" ? 1 : pixelScale
        config.width = Int(((sourceRect?.width ?? window.frame.width) * outputScale).rounded())
        config.height = Int(((sourceRect?.height ?? window.frame.height) * outputScale).rounded())
        config.ignoreShadowsSingleWindow = true
        config.showsCursor = false
        config.minimumFrameInterval = CMTime(value: 1, timescale: captureHz)
        config.pixelFormat = kCVPixelFormatType_32BGRA
        config.queueDepth = 5
        let outputURL = URL(fileURLWithPath: CommandLine.arguments[2])
        var displayIDs = [CGDirectDisplayID](repeating: 0, count: 16)
        var displayCount: UInt32 = 0
        let displayError = CGGetDisplaysWithRect(window.frame, UInt32(displayIDs.count), &displayIDs, &displayCount)
        var displays = [[String: Any]]()
        if displayError == .success {
            for display in displayIDs.prefix(Int(displayCount)) {
                let bounds = CGDisplayBounds(display)
                let mode = CGDisplayCopyDisplayMode(display)
                let refresh = mode?.refreshRate ?? 0
                displays.append([
                    "id": display,
                    "builtin": CGDisplayIsBuiltin(display) != 0,
                    "bounds_points": [bounds.origin.x, bounds.origin.y, bounds.width, bounds.height],
                    "mode_points": [mode?.width ?? 0, mode?.height ?? 0],
                    "mode_pixels": [mode?.pixelWidth ?? 0, mode?.pixelHeight ?? 0],
                    "mode_refresh_hz": refresh > 0 ? refresh : NSNull() as Any,
                ])
            }
        }
        let captureInfo: [String: Any] = [
            "window_points": [window.frame.width, window.frame.height],
            "configured_pixels": [config.width, config.height],
            "point_pixel_scale": pixelScale,
            "point_pixel_scale_valid": scale > 0,
            "capture_scale_mode": scaleMode,
            "capture_source": sourceMode,
            "display_source_rect_points": sourceRect.map {
                [$0.origin.x, $0.origin.y, $0.width, $0.height]
            } ?? NSNull() as Any,
            "output_scale": outputScale,
            "capture_resolution": "best when available",
            "capture_cap_hz": captureHz,
            "roi_fraction": [0.24, 0.14, 0.95, 0.86],
            "comparison": sequenceMode ? "decode all ten complementary band pairs" :
                "exact BGRA ROI comparison against the preceding retained pixel buffer",
            "sequence_mode": sequenceMode,
            "displays": displays,
            "display_query_status": displayError.rawValue,
        ]
        let infoURL = outputURL.deletingLastPathComponent().appendingPathComponent("capture-info.json")
        try JSONSerialization.data(withJSONObject: captureInfo, options: [.prettyPrinted, .sortedKeys]).write(to: infoURL)
        let log = try FrameLog(outputURL, sequenceMode: sequenceMode, outputScale: outputScale)
        let queue = DispatchQueue(label: "org.rterm.perf.frames")
        let stream = SCStream(filter: filter, configuration: config, delegate: log)
        try stream.addStreamOutput(log, type: .screen, sampleHandlerQueue: queue)
        let foreground = ForegroundLog(pid: pid)
        try await stream.startCapture()
        print("\(window.windowID) \(Int(window.frame.width)) \(Int(window.frame.height))")
        fflush(stdout)
        await Task.detached { _ = FileHandle.standardInput.readDataToEndOfFile() }.value
        try foreground.finish(nextTo: outputURL)
        log.beginShutdown()
        try queue.sync { try log.finish() }
        if sourceMode == "display" {
            let descriptions = CGWindowListCopyWindowInfo(.optionIncludingWindow, window.windowID) as? [[String: Any]]
            guard let description = descriptions?.first,
                  let bounds = description[kCGWindowBounds as String] as? NSDictionary,
                  CGRect(dictionaryRepresentation: bounds as CFDictionary) == window.frame else {
                throw CaptureError.windowMovedDuringCapture
            }
        }
        // Connection lifetime follows this one-shot process. Once the frame
        // log has been drained, exiting also releases the ScreenCaptureKit stream.
    }

    @MainActor static func main() async {
        do {
            try await run()
        } catch {
            fputs("R-Term benchmark helper failed: \(error)\n", stderr)
            exit(1)
        }
    }
}
#endif
