// A tiny host for exercising Drivey.saver without installing it: loads the
// bundle, puts its principal view in a window, animates it for a while, and
// (through the saver's own DRIVEY_SAVER_SNAPSHOT hook, since a Metal layer
// cannot be captured with cacheDisplay) gets a PNG of what it drew.
// Adapted from NoSignal (MIT).
//
//   swiftc -O scripts/saver-host.swift -o /tmp/saver-host
//   DRIVEY_SAVER_SNAPSHOT=/tmp/saver.png /tmp/saver-host dist/Drivey.saver 6   # seconds
//   SAVER_HOST_ROUNDS=3 SAVER_HOST_SAVE=1 /tmp/saver-host ...  # Options three times
//   SAVER_HOST_DRAW_ONLY=1 /tmp/saver-host ...  # redraws only, no startAnimation
//   SAVER_HOST_HOLD=8 /tmp/saver-host ...  # show the sheet, press nothing for 8 s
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
// SAVER_HOST_DRAW_ONLY=1: never start the animation, only redraw the view on
// a timer, the way the System Settings preview can drive a saver.
if ProcessInfo.processInfo.environment["SAVER_HOST_DRAW_ONLY"] == "1" {
    Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { _ in view.display() }
    print("draw only: no startAnimation")
} else {
    view.startAnimation()
}
print("animating for \(seconds)s, interval \(view.animationTimeInterval)")

func allSubviews(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(allSubviews) }

// Exercise the settings sheet `rounds` times (SAVER_HOST_ROUNDS, default 1):
// open it, change a few controls and press Save (with SAVER_HOST_SAVE=1;
// otherwise Cancel), then check the sheet really ended.
// SAVER_HOST_DROP_VIEW=1, implied by more than one round, asks a fresh
// zero-size preview view (a "ghost") for each sheet and releases it before
// the sheet is used, as System Settings does (the controls must keep
// working; from NoSignal's host).  The exit status is 1 unless every
// round's sheet ended.
let env = ProcessInfo.processInfo.environment
let rounds = max(Int(env["SAVER_HOST_ROUNDS"] ?? "1") ?? 1, 1)
let dropView = env["SAVER_HOST_DROP_VIEW"] == "1" || rounds > 1
let save = env["SAVER_HOST_SAVE"] == "1"
// SAVER_HOST_HOLD=N: show one sheet and press nothing for N seconds (another
// host opening Options should make it save and close); exit 0 if it ended.
let hold = Double(env["SAVER_HOST_HOLD"] ?? "")
var ended = 0

func exerciseSheet(_ round: Int) {
    if round > rounds {
        print("sheet rounds ended: \(ended)/\(rounds)")
        view.stopAnimation()
        exit(ended == rounds ? 0 : 1)
    }
    var sheetSource: ScreenSaverView? = dropView ? cls.init(frame: .zero, isPreview: true) : view
    let maybeSheet: NSWindow? = autoreleasepool {
        sheetSource?.hasConfigureSheet == true ? sheetSource?.configureSheet : nil
    }
    if dropView {
        sheetSource = nil
        print("round \(round): released the view that made the sheet")
    }
    guard let sheet = maybeSheet else { print("round \(round): no sheet"); exit(1) }
    print("round \(round): sheet \(sheet.frame.size), window \(Unmanaged.passUnretained(sheet).toOpaque())")
    window.beginSheet(sheet) { _ in
        ended += 1
        print("round \(round): sheet ended")
    }
    if let hold = hold {
        print("holding the sheet for \(hold)s")
        DispatchQueue.main.asyncAfter(deadline: .now() + hold) {
            print("held sheet ended: \(ended == 1)")
            view.stopAnimation()
            exit(ended == 1 ? 0 : 1)
        }
        return
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
        print("round \(round): attached and visible: \(sheet.sheetParent != nil && sheet.isVisible)")
        if let content = sheet.contentView {
            if round == 1 {
                sheet.displayIfNeeded()
                let pdf = content.dataWithPDF(inside: content.bounds)
                if let img = NSImage(data: pdf), let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
                   let png = rep.representation(using: .png, properties: [:]) {
                    let path = (env["DRIVEY_SAVER_SNAPSHOT"] ?? "/tmp/saver.png")
                        .replacingOccurrences(of: ".png", with: "-sheet.png")
                    try? png.write(to: URL(fileURLWithPath: path))
                    print("wrote \(path) \(rep.pixelsWide)x\(rep.pixelsHigh)")
                }
            }
            // SAVER_HOST_LIST=1: the sheet's labels and controls, top to
            // bottom (its PDF picture comes out blank, so this is how to
            // check the layout).
            if round == 1 && env["SAVER_HOST_LIST"] == "1" {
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
            if save {
                popups.first?.selectItem(at: 1 + round % 3) // the level changes each round
                for check in buttons where check.title == "2" { check.state = .off }
            }
            let press = buttons.first { $0.title == (save ? "Save" : "Cancel") }
            print("round \(round): popups=\(popups.count) buttons=\(buttons.count) pressing \(save ? "Save" : "Cancel")=\(press != nil)")
            press?.performClick(nil)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { exerciseSheet(round + 1) }
    }
}

DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
    if view.hasConfigureSheet {
        exerciseSheet(1)
    } else {
        view.stopAnimation()
        exit(0)
    }
}
app.run()
