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

/// Gets to the clipboard only after a while.
final class SlowText: NSTextView {
    override func paste(_ sender: Any?) {
        Timer.scheduledTimer(withTimeInterval: 0.7, repeats: false) { _ in super.paste(sender) }
    }
}

/// A window to dictate into. Its text is always in the file as well.
final class Pad: NSObject, NSApplicationDelegate, NSTextViewDelegate, NSOutlineViewDataSource {
    let window = NSWindow(contentRect: NSRect(x: 200, y: 300, width: 600, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
    let text: NSTextView = arguments.last == "slow" ? SlowText() : NSTextView()
    func applicationDidFinishLaunching(_: Notification) {
        let edit = NSMenuItem()
        edit.submenu = NSMenu(title: "Edit")
        edit.submenu!.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        NSApp.mainMenu = NSMenu()
        NSApp.mainMenu!.addItem(NSMenuItem())
        NSApp.mainMenu!.addItem(edit)
        text.frame = NSRect(x: 0, y: 0, width: 600, height: 200)
        text.delegate = self
        text.font = .systemFont(ofSize: 16)
        window.title = "Other program"
        window.contentView = text
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(text)
        show(arguments.count > 3 ? arguments[3] : "text")
        NSApp.activate(ignoringOtherApps: true)
        Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in
            let state = NSApp.isActive && self.window.isKeyWindow ? "key" : "not key"
            try? state.write(toFile: arguments[2] + ".state", atomically: true, encoding: .utf8)
        }
    }
    /// Something else to have the focus than the text.
    func show(_ kind: String) {
        let views: [String: NSView] = [
            "list": NSOutlineView(), "button": NSButton(title: "Press", target: nil, action: nil), "password": NSSecureTextField(),
        ]
        guard let view = views[kind] else { return }
        view.frame = text.frame
        if let list = view as? NSOutlineView {
            list.addTableColumn(NSTableColumn())
            list.dataSource = self
            list.reloadData()
            list.selectRowIndexes([0], byExtendingSelection: false)
        }
        window.contentView = view
        window.makeFirstResponder(view)
        guard let field = view as? NSTextField else { return }
        Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in
            try? field.stringValue.write(toFile: arguments[2], atomically: true, encoding: .utf8)
        }
    }
    func outlineView(_: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int { item == nil ? 1 : 0 }
    func outlineView(_: NSOutlineView, child _: Int, ofItem _: Any?) -> Any { "A file" }
    func outlineView(_: NSOutlineView, isItemExpandable _: Any) -> Bool { false }
    func outlineView(_: NSOutlineView, objectValueFor _: NSTableColumn?, byItem item: Any?) -> Any? { item }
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
case "window":
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    print(all.filter { $0[kCGWindowOwnerName as String] as? String == "loquara" && $0[kCGWindowLayer as String] as? Int == 0 }.count)
case "focus":
    // What the program in front tells of the part that gets the keys.
    let app = AXUIElementCreateApplication(NSWorkspace.shared.frontmostApplication!.processIdentifier)
    var part: CFTypeRef?, role: CFTypeRef?
    AXUIElementCopyAttributeValue(app, "AXFocusedUIElement" as CFString, &part)
    if let part { AXUIElementCopyAttributeValue(part as! AXUIElement, "AXRole" as CFString, &role) }
    print(role as? String ?? "nothing")
case "area":
    let screen = NSScreen.screens[0]
    let free = screen.visibleFrame
    print(Int(free.minX), Int(screen.frame.height - free.maxY), Int(free.maxX), Int(screen.frame.height - free.minY))
case "tray":
    // Its icon in the menu bar, then the command that begins with this letter.
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    for window in all where window[kCGWindowOwnerName as String] as? String == "loquara" {
        guard window[kCGWindowLayer as String] as? Int == Int(CGWindowLevelForKey(.statusWindow)) else { continue }
        let bounds = CGRect(dictionaryRepresentation: window[kCGWindowBounds as String] as! CFDictionary)!
        mouse(.leftMouseDown, bounds.midX, bounds.midY)
        mouse(.leftMouseUp, bounds.midX, bounds.midY)
        usleep(800_000)
        press(arguments[2] == "q" ? 12 : 35, [])
        usleep(200_000)
        press(36, [])
        break
    }
case "copy-everything":
    let item = NSPasteboardItem()
    item.setString("copied before", forType: .string)
    item.setString("<b>copied</b> before", forType: .html)
    let picture = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 3000, pixelsHigh: 2000, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
        isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    item.setData(picture.representation(using: .png, properties: [:])!, forType: .png)
    item.setData(Data([1, 2, 3]), forType: .init("com.example.own"))
    let file = NSPasteboardItem()
    file.setString("file:///etc/hosts", forType: .fileURL)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.writeObjects([item, file])
case "clipboard":
    for item in NSPasteboard.general.pasteboardItems ?? [] {
        // Loquara adds the mark that keeps it out of clipboard managers.
        for type in item.types where !type.rawValue.hasPrefix("org.nspasteboard") {
            let data = item.data(forType: type) ?? Data()
            print(type.rawValue, data.count, data.reduce(UInt64(7)) { $0 &* 31 &+ UInt64($1) })
        }
        print("-")
    }
case "pad":
    let pad = Pad()
    NSApplication.shared.setActivationPolicy(.regular)
    NSApp.delegate = pad
    NSApp.run()
default: exit(2)
}
