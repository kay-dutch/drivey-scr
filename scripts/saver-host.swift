// A tiny host for exercising Drivey.saver without installing it: loads the
// bundle, puts its principal view in a window, animates it for a while, and
// (through the saver's own DRIVEY_SAVER_SNAPSHOT hook, since a Metal layer
// cannot be captured with cacheDisplay) gets a PNG of what it drew.
// Adapted from NoSignal (MIT).
//
//   swiftc -O scripts/saver-host.swift -o /tmp/saver-host
//   DRIVEY_SAVER_SNAPSHOT=/tmp/saver.png /tmp/saver-host dist/Drivey.saver 6   # seconds
//
import AppKit
import ScreenSaver

let args = CommandLine.arguments
guard args.count >= 2 else {
    print("usage: saver-host <bundle.saver> [seconds]")
    exit(2)
}
let seconds = args.count > 2 ? Double(args[2]) ?? 5 : 5

guard let bundle = Bundle(path: args[1]) else { print("no bundle at \(args[1])"); exit(1) }
guard bundle.load() else { print("bundle failed to load"); exit(1) }
guard let cls = bundle.principalClass as? ScreenSaverView.Type else {
    print("principal class is not a ScreenSaverView: \(String(describing: bundle.principalClass))")
    exit(1)
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let frame = NSRect(x: 100, y: 100, width: 640, height: 400)
let window = NSWindow(contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
window.title = "Drivey saver host"
guard let view = cls.init(frame: NSRect(origin: .zero, size: frame.size), isPreview: false) else {
    print("initWithFrame:isPreview: returned nil"); exit(1)
}
window.contentView = view
window.makeKeyAndOrderFront(nil)
view.startAnimation()
print("animating for \(seconds)s, interval \(view.animationTimeInterval)")

func allSubviews(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(allSubviews) }

DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
    // Exercise the settings sheet: open it, picture it, change a few
    // controls and press Save (with SAVER_HOST_SAVE=1; otherwise Cancel).
    // SAVER_HOST_DROP_VIEW=1 asks a throwaway preview view for the sheet and
    // releases that view before the sheet is used, as System Settings can
    // (the controls must keep working; from NoSignal's host).
    let dropView = ProcessInfo.processInfo.environment["SAVER_HOST_DROP_VIEW"] == "1"
    var sheetSource: ScreenSaverView? = view
    if dropView {
        sheetSource = cls.init(frame: NSRect(x: 0, y: 0, width: 300, height: 200), isPreview: true)
    }
    let maybeSheet: NSWindow? = autoreleasepool {
        sheetSource?.hasConfigureSheet == true ? sheetSource?.configureSheet : nil
    }
    if dropView {
        sheetSource = nil
        print("released the view that made the sheet")
    }
    if let sheet = maybeSheet {
        print("configure sheet: \(sheet.frame.size)")
        window.beginSheet(sheet) { _ in print("sheet ended") }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
            if let content = sheet.contentView {
                sheet.displayIfNeeded()
                let pdf = content.dataWithPDF(inside: content.bounds)
                if let img = NSImage(data: pdf), let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
                   let png = rep.representation(using: .png, properties: [:]) {
                    let path = (ProcessInfo.processInfo.environment["DRIVEY_SAVER_SNAPSHOT"] ?? "/tmp/saver.png")
                        .replacingOccurrences(of: ".png", with: "-sheet.png")
                    try? png.write(to: URL(fileURLWithPath: path))
                    print("wrote \(path) \(rep.pixelsWide)x\(rep.pixelsHigh)")
                }
                // SAVER_HOST_LIST=1: the sheet's labels and controls, top to
                // bottom (its PDF picture comes out blank, so this is how to
                // check the layout).
                if ProcessInfo.processInfo.environment["SAVER_HOST_LIST"] == "1" {
                    let rows = allSubviews(content).compactMap { v -> (CGFloat, CGFloat, String)? in
                        if let f = v as? NSTextField { return (v.frame.maxY, v.frame.minX, "label  " + f.stringValue) }
                        if let p = v as? NSPopUpButton { return (v.frame.maxY, v.frame.minX, "popup  " + (p.titleOfSelectedItem ?? "")) }
                        if let b = v as? NSButton { return (v.frame.maxY, v.frame.minX, "button " + b.title) }
                        return nil
                    }
                    for (y, x, text) in rows.sorted(by: { ($0.0, -$0.1) > ($1.0, -$1.1) }) {
                        print(String(format: "%5.0f %5.0f  ", y, x) + text)
                    }
                }
                let popups = allSubviews(content).compactMap { $0 as? NSPopUpButton }
                let buttons = allSubviews(content).compactMap { $0 as? NSButton }
                let save = ProcessInfo.processInfo.environment["SAVER_HOST_SAVE"] == "1"
                if save {
                    popups.first?.selectItem(at: 2)
                    for check in buttons where check.title == "2" { check.state = .off }
                }
                let press = buttons.first { $0.title == (save ? "Save" : "Cancel") }
                print("popups=\(popups.count) buttons=\(buttons.count) pressing \(save ? "Save" : "Cancel")=\(press != nil)")
                press?.performClick(nil)
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                view.stopAnimation()
                exit(0)
            }
        }
    } else {
        view.stopAnimation()
        exit(0)
    }
}
app.run()
