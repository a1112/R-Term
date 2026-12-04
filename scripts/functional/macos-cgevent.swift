import AppKit
import ApplicationServices
import Foundation

let trusted = AXIsProcessTrustedWithOptions([
    kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: false
] as CFDictionary)
guard trusted else {
    fputs("macOS Accessibility authorization is required\n", stderr)
    exit(3)
}

var arguments = Array(CommandLine.arguments.dropFirst())
var pid: pid_t?
if let marker = arguments.firstIndex(of: "--pid") {
    guard marker + 1 < arguments.count, let parsed = Int32(arguments[marker + 1]) else { exit(2) }
    pid = parsed
    arguments.removeSubrange(marker...(marker + 1))
}
guard let action = arguments.first else { exit(2) }
arguments.removeFirst()

if action != "has-window", action != "quit", let pid {
    guard let app = NSRunningApplication(processIdentifier: pid) else { exit(4) }
    if !app.isActive {
        app.activate(options: [.activateAllWindows])
        for _ in 0..<100 where !app.isActive {
            Thread.sleep(forTimeInterval: 0.05)
        }
        guard app.isActive else { exit(4) }
    }
}

func post(_ event: CGEvent) { event.post(tap: .cghidEventTap) }
func postKeyboard(_ event: CGEvent) {
    if let pid { event.postToPid(pid) } else { post(event) }
}
func typeText(_ value: String) {
    for scalar in value.utf16 {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: true)!
        var unit = scalar
        event.flags = []
        event.keyboardSetUnicodeString(stringLength: 1, unicodeString: &unit)
        postKeyboard(event)
        let up = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: false)!
        up.flags = []
        postKeyboard(up)
        Thread.sleep(forTimeInterval: 0.08)
    }
}
func point(_ x: String, _ y: String) -> CGPoint {
    CGPoint(x: Double(x)!, y: Double(y)!)
}
func button(_ value: String) -> CGMouseButton {
    value == "right" ? .right : value == "middle" ? .center : .left
}
func moveMouse(to location: CGPoint) {
    post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: location, mouseButton: .left)!)
}
func mouseType(for button: CGMouseButton, phase: String) -> CGEventType {
    switch (button, phase) {
    case (.right, "down"): return .rightMouseDown
    case (.right, "up"): return .rightMouseUp
    case (.right, _): return .rightMouseDragged
    case (.center, "down"): return .otherMouseDown
    case (.center, "up"): return .otherMouseUp
    case (.center, _): return .otherMouseDragged
    case (_, "down"): return .leftMouseDown
    case (_, "up"): return .leftMouseUp
    default: return .leftMouseDragged
    }
}
func click(at location: CGPoint, button: CGMouseButton) {
    moveMouse(to: location)
    Thread.sleep(forTimeInterval: 0.05)
    let down = CGEvent(mouseEventSource: nil, mouseType: mouseType(for: button, phase: "down"), mouseCursorPosition: location, mouseButton: button)!
    down.setIntegerValueField(.mouseEventClickState, value: 1)
    post(down)
    Thread.sleep(forTimeInterval: 0.05)
    let up = CGEvent(mouseEventSource: nil, mouseType: mouseType(for: button, phase: "up"), mouseCursorPosition: location, mouseButton: button)!
    up.setIntegerValueField(.mouseEventClickState, value: 1)
    post(up)
}

switch action {
case "focus": break
case "has-window":
    guard let pid else { exit(2) }
    let app = AXUIElementCreateApplication(pid); var value: CFTypeRef?
    let result = AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value)
    if result == .noValue { exit(1) }
    guard result == .success, let windows = value as? [AXUIElement] else { exit(4) }
    if windows.isEmpty { exit(1) }
case "quit":
    guard let pid, let app = NSRunningApplication(processIdentifier: pid), app.terminate() else { exit(4) }
case "type": typeText(arguments.joined(separator: " "))
case "key":
    let keys: [String: CGKeyCode] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7,
        "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14, "r": 15,
        "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22,
        "5": 23, "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32,
        "i": 34, "p": 35, "enter": 36, "l": 37, "j": 38, "k": 40,
        "n": 45, "m": 46, "tab": 48, "space": 49, "`": 50, "backspace": 51,
        "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126
    ]
    guard let name = arguments.first, let key = keys[name.lowercased()] else { exit(2) }
    var flags: CGEventFlags = []
    for modifier in arguments.dropFirst() {
        switch modifier.lowercased() {
        case "shift": flags.insert(.maskShift)
        case "ctrl": flags.insert(.maskControl)
        case "alt": flags.insert(.maskAlternate)
        case "super": flags.insert(.maskCommand)
        default: exit(2)
        }
    }
    let down = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: true)!
    down.flags = flags
    postKeyboard(down)
    let up = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: false)!
    up.flags = flags
    postKeyboard(up)
case "click":
    let location = point(arguments[0], arguments[1]); let selected = button(arguments[2])
    click(at: location, button: selected)
case "drag":
    let start = point(arguments[0], arguments[1]); let end = point(arguments[2], arguments[3]); let selected = button(arguments[4])
    moveMouse(to: start)
    Thread.sleep(forTimeInterval: 0.05)
    post(CGEvent(mouseEventSource: nil, mouseType: mouseType(for: selected, phase: "down"), mouseCursorPosition: start, mouseButton: selected)!)
    post(CGEvent(mouseEventSource: nil, mouseType: mouseType(for: selected, phase: "drag"), mouseCursorPosition: end, mouseButton: selected)!)
    post(CGEvent(mouseEventSource: nil, mouseType: mouseType(for: selected, phase: "up"), mouseCursorPosition: end, mouseButton: selected)!)
case "wheel":
    post(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: Int32(arguments[1])!, wheel2: Int32(arguments[0])!, wheel3: 0)!)
case "paste":
    NSPasteboard.general.clearContents(); NSPasteboard.general.setString(arguments.joined(separator: " "), forType: .string)
    let down = CGEvent(keyboardEventSource: nil, virtualKey: 9, keyDown: true)!; down.flags = .maskCommand; postKeyboard(down)
    let up = CGEvent(keyboardEventSource: nil, virtualKey: 9, keyDown: false)!; up.flags = .maskCommand; postKeyboard(up)
case "resize":
    guard let pid else { exit(2) }
    let app = AXUIElementCreateApplication(pid); var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value) == .success,
          let windows = value as? [AXUIElement], let window = windows.first else { exit(4) }
    var size = CGSize(width: Double(arguments[0])!, height: Double(arguments[1])!)
    let sizeValue = AXValueCreate(.cgSize, &size)!
    guard AXUIElementSetAttributeValue(window, kAXSizeAttribute as CFString, sizeValue) == .success else { exit(4) }
case "window":
    guard let pid, let running = NSRunningApplication(processIdentifier: pid) else { exit(4) }
    let app = AXUIElementCreateApplication(pid); var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value) == .success,
          let windows = value as? [AXUIElement], let window = windows.first else { exit(4) }
    switch arguments[0] {
    case "minimize": AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanTrue)
    case "maximize": AXUIElementSetAttributeValue(window, "AXFullScreen" as CFString, kCFBooleanTrue)
    case "restore":
        AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
        AXUIElementSetAttributeValue(window, "AXFullScreen" as CFString, kCFBooleanFalse)
        running.activate(options: [.activateAllWindows])
    case "close":
        for isDown in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: 13, keyDown: isDown)!
            event.flags = [.maskCommand, .maskShift]
            postKeyboard(event)
        }
    default: exit(2)
    }
default: exit(2)
}
