// Hands and eyes for tests/macos.sh. The runner of the test may post events; so may what it starts.
import AppKit

let arguments = CommandLine.arguments
func number(_ index: Int) -> Double { Double(arguments[index])! }

func turn(_ key: CGKeyCode, _ flags: CGEventFlags, _ isDown: Bool, _ pause: useconds_t = 60_000) {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: isDown)!
    event.flags = flags
    event.post(tap: .cghidEventTap)
    usleep(pause)
}

func press(_ key: CGKeyCode, _ flags: CGEventFlags) {
    for isDown in [true, false] { turn(key, flags, isDown) }
}

func mouse(_ type: CGEventType, _ x: Double, _ y: Double) {
    let at = CGPoint(x: x, y: y)
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: .left)!.post(tap: .cghidEventTap)
    usleep(60_000)
}

/// A window to dictate into. Its text is always in the file as well.
final class Pad: NSObject, NSApplicationDelegate, NSTextViewDelegate {
    let window = NSWindow(contentRect: NSRect(x: 200, y: 300, width: 600, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
    let text = NSTextView(frame: NSRect(x: 0, y: 0, width: 600, height: 200))
    func applicationDidFinishLaunching(_: Notification) {
        let edit = NSMenuItem()
        edit.submenu = NSMenu(title: "Edit")
        edit.submenu!.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        NSApp.mainMenu = NSMenu()
        NSApp.mainMenu!.addItem(NSMenuItem())
        NSApp.mainMenu!.addItem(edit)
        text.delegate = self
        text.font = .systemFont(ofSize: 16)
        window.title = "Other program"
        window.contentView = text
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(text)
        NSApp.activate(ignoringOtherApps: true)
        Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in
            let state = NSApp.isActive && self.window.isKeyWindow ? "key" : "not key"
            try? state.write(toFile: arguments[2] + ".state", atomically: true, encoding: .utf8)
        }
    }
    func textDidChange(_: Notification) {
        try? text.string.write(toFile: arguments[2], atomically: true, encoding: .utf8)
    }
}

switch arguments[1] {
case "may-post": print(CGPreflightPostEventAccess())
case "shortcut":
    // With the key itself, or the system would believe that it is still down.
    let option = [true, false].map { CGEvent(keyboardEventSource: nil, virtualKey: 58, keyDown: $0)! }
    option[0].flags = .maskAlternate
    option[0].post(tap: .cghidEventTap)
    press(49, .maskAlternate)
    option[1].flags = []
    option[1].post(tap: .cghidEventTap)
    usleep(60_000)
case "escape": press(53, [])
case "escape-twice":
    press(53, [])
    usleep(400_000)
    press(53, [])
case "bounce":
    for _ in 1...3 { for isDown in [true, false] { turn(53, [], isDown, 20_000) } }
case "held":
    turn(58, .maskAlternate, true)
    turn(49, .maskAlternate, true, 6_000_000)
    press(53, .maskAlternate)
    usleep(400_000)
    press(53, .maskAlternate)
    turn(49, .maskAlternate, false)
    turn(58, [], false)
case "return": press(36, [])
case "shift-tab": press(48, .maskShift)
case "move": mouse(.mouseMoved, number(2), number(3))
case "click":
    mouse(.leftMouseDown, number(2), number(3))
    mouse(.leftMouseUp, number(2), number(3))
case "drag":
    let (x, y, toX, toY) = (number(2), number(3), number(4), number(5))
    mouse(.leftMouseDown, x, y)
    for step in 1...8 { mouse(.leftMouseDragged, x + (toX - x) * Double(step) / 8, y + (toY - y) * Double(step) / 8) }
    mouse(.leftMouseUp, toX, toY)
case "overlay":
    // The only window of Loquara above the usual ones, apart from its icon in the menu bar.
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    for window in all where window[kCGWindowOwnerName as String] as? String == "loquara" {
        guard window[kCGWindowLayer as String] as? Int == Int(CGWindowLevelForKey(.floatingWindow)) else { continue }
        let bounds = CGRect(dictionaryRepresentation: window[kCGWindowBounds as String] as! CFDictionary)!
        print(Int(bounds.minX), Int(bounds.minY), Int(bounds.width), Int(bounds.height))
    }
case "area":
    let screen = NSScreen.screens[0]
    let free = screen.visibleFrame
    print(Int(free.minX), Int(screen.frame.height - free.maxY), Int(free.maxX), Int(screen.frame.height - free.minY))
case "pad":
    let pad = Pad()
    NSApplication.shared.setActivationPolicy(.regular)
    NSApp.delegate = pad
    NSApp.run()
default: exit(2)
}
