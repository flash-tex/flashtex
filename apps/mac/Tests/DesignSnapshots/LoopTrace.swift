//  Diagnostic branch only, never merged: which views keep asking for layout.
import AppKit

enum LoopTrace {
    nonisolated(unsafe) static var asks: [(ObjectIdentifier, NSView)] = []
    nonisolated(unsafe) static var frames: [String] = []
    nonisolated(unsafe) static var dumping = false

    static func say(_ s: String) { FileHandle.standardError.write(Data(("LOOP " + s + "\n").utf8)) }

    static func chain(_ v: NSView) -> String {
        var out: [String] = [], n: NSView? = v
        while let x = n, out.count < 9 { out.append("\(String(describing: type(of: x)).prefix(60))\(NSStringFromRect(x.frame))"); n = x.superview }
        return out.joined(separator: " < ")
    }

    static let install: Void = {
        let ask = Selector(("setNeedsUpdateConstraints:"))
        if let m = class_getInstanceMethod(NSView.self, ask) {
            typealias F = @convention(c) (NSView, Selector, Bool) -> Void
            let old = unsafeBitCast(method_getImplementation(m), to: F.self)
            let block: @convention(block) (NSView, Bool) -> Void = { v, on in
                if on, !dumping { asks.append((ObjectIdentifier(v), v)); if asks.count > 3000 { asks.removeFirst(1500) } }
                old(v, ask, on)
            }
            method_setImplementation(m, imp_implementationWithBlock(block))
        }
        let size = #selector(NSView.setFrameSize(_:))
        if let m = class_getInstanceMethod(NSView.self, size) {
            typealias F = @convention(c) (NSView, Selector, NSSize) -> Void
            let old = unsafeBitCast(method_getImplementation(m), to: F.self)
            let block: @convention(block) (NSView, NSSize) -> Void = { v, s in
                if !dumping, v.frame.size != s {
                    frames.append("\(String(describing: type(of: v)).prefix(70)) \(v.frame.size.width)x\(v.frame.size.height) -> \(s.width)x\(s.height)")
                    if frames.count > 600 { frames.removeFirst(300) }
                }
                old(v, size, s)
            }
            method_setImplementation(m, imp_implementationWithBlock(block))
        }
    }()

    static func dump() {
        guard !dumping else { return }
        dumping = true
        var n: [ObjectIdentifier: (Int, NSView)] = [:]
        for (id, v) in asks.suffix(1500) { n[id, default: (0, v)].0 += 1 }
        say("top askers of the last \(min(asks.count, 1500))")
        for (_, e) in n.sorted(by: { $0.value.0 > $1.value.0 }).prefix(14) { say("  \(e.0)x \(chain(e.1))") }
        say("last size changes"); for f in frames.suffix(90) { say("  " + f) }
    }
}
