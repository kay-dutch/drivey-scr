// A tiny host for exercising NoSignal.saver without installing it:
// loads the bundle, puts its principal view in a window, animates it for a
// while, and writes what the view drew to a PNG.
//
//   swiftc -O scripts/saver-host.swift -o /tmp/saver-host
//   /tmp/saver-host dist/NoSignal.saver /tmp/saver.png 8      # seconds
//
import AppKit
import ScreenSaver

let args = CommandLine.arguments
guard args.count >= 3 else {
    print("usage: saver-host <bundle.saver> <out.png> [seconds]")
    exit(2)
}
let seconds = args.count > 3 ? Double(args[3]) ?? 5 : 5

guard let bundle = Bundle(path: args[1]) else { print("no bundle at \(args[1])"); exit(1) }
guard bundle.load() else { print("bundle failed to load"); exit(1) }
guard let cls = bundle.principalClass as? ScreenSaverView.Type else {
    print("principal class is not a ScreenSaverView: \(String(describing: bundle.principalClass))")
    exit(1)
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let frame = NSRect(x: 100, y: 100, width: 640, height: 480)
let window = NSWindow(contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
window.title = "NoSignal saver host"
guard let view = cls.init(frame: NSRect(origin: .zero, size: frame.size), isPreview: false) else {
    print("initWithFrame:isPreview: returned nil"); exit(1)
}
window.contentView = view
window.makeKeyAndOrderFront(nil)
view.startAnimation()
print("animating for \(seconds)s, interval \(view.animationTimeInterval)")

func snapshot(_ v: NSView, _ path: String) {
    guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { print("no rep"); return }
    v.cacheDisplay(in: v.bounds, to: rep)
    if let png = rep.representation(using: .png, properties: [:]) {
        try? png.write(to: URL(fileURLWithPath: path))
        print("wrote \(path) \(rep.pixelsWide)x\(rep.pixelsHigh)")
    }
}

func allSubviews(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(allSubviews) }

DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
    snapshot(view, args[2])
    // Exercise the settings sheet, if the saver has one: open it, picture
    // it, change a few controls and press Save.
    if view.hasConfigureSheet, let sheet = view.configureSheet {
        print("configure sheet: \(sheet.frame.size)")
        window.beginSheet(sheet) { _ in print("sheet ended") }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
            if let content = sheet.contentView {
                // Controls are layer-backed; a PDF render shows them, a view cache does not.
                sheet.displayIfNeeded()
                let pdf = content.dataWithPDF(inside: content.bounds)
                if let img = NSImage(data: pdf), let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
                   let png = rep.representation(using: .png, properties: [:]) {
                    let path = args[2].replacingOccurrences(of: ".png", with: "-sheet.png")
                    try? png.write(to: URL(fileURLWithPath: path))
                    print("wrote \(path) \(rep.pixelsWide)x\(rep.pixelsHigh)")
                }
                let popups = allSubviews(content).compactMap { $0 as? NSPopUpButton }
                popups.first?.selectItem(at: 2)       // channel order: completely random
                // Monitor 2 off, or every monitor off with SAVER_HOST_ALL_OFF=1 (the
                // saver must then bring monitor 1 back).
                let allOff = ProcessInfo.processInfo.environment["SAVER_HOST_ALL_OFF"] == "1"
                let titles: Set<String> = allOff ? ["1", "2", "3", "4"] : ["2"]
                for check in allSubviews(content).compactMap({ $0 as? NSButton }) where titles.contains(check.title) {
                    check.state = .off
                }
                let save = allSubviews(content).compactMap { $0 as? NSButton }.first { $0.title == "Save" }
                print("popups=\(popups.count) save=\(save != nil)")
                save?.performClick(nil)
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
