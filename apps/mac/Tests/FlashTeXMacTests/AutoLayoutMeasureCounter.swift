import AppKit
import Foundation
@testable import FlashTeXMac

/// Which views SwiftUI measures by Auto Layout (`-[NSView measureMin:max:ideal:stretchingPriority:]`,
/// what `AppKitPlatformViewHost`'s layout traits call for a representable without `sizeThatFits`),
/// by host class and its first subview's: count and time. `WorkspaceSplitLayoutTests` asserts on it.
/// Installed once per process; it only counts, and calls the original.
@MainActor
enum AutoLayoutMeasureCounter {
    static var byClass: [String: (n: Int, ns: UInt64)] = [:]
    private static var installed: Bool?

    /// False: this AppKit has no such method (nothing to count).
    @discardableResult
    static func install() -> Bool {
        if let installed { return installed }
        let sel = NSSelectorFromString("measureMin:max:ideal:stretchingPriority:")
        guard let m = class_getInstanceMethod(NSView.self, sel) else { installed = false; return false }
        installed = true
        typealias Fn = @convention(c) (NSView, Selector, UnsafeMutablePointer<CGSize>?, UnsafeMutablePointer<CGSize>?, UnsafeMutablePointer<CGSize>?, Float) -> Void
        let original = unsafeBitCast(method_getImplementation(m), to: Fn.self)
        let block: @convention(block) (NSView, UnsafeMutablePointer<CGSize>?, UnsafeMutablePointer<CGSize>?, UnsafeMutablePointer<CGSize>?, Float) -> Void = { v, a, b, c, p in
            let t0 = MainThreadStall.nowNs()
            original(v, sel, a, b, c, p)
            let d = MainThreadStall.nowNs() &- t0
            let name = NSStringFromClass(type(of: v)) + (v.subviews.first.map { " > " + NSStringFromClass(type(of: $0)) } ?? "")
            MainActor.assumeIsolated {
                var e = byClass[name] ?? (0, 0)
                e.n += 1; e.ns &+= d
                byClass[name] = e
            }
        }
        method_setImplementation(m, imp_implementationWithBlock(block))
        return true
    }

    static func report(_ prefix: String) {
        for (k, v) in byClass.sorted(by: { $0.value.ns > $1.value.ns }).prefix(15) {
            print(String(format: "\(prefix) measured %@: n %d, %.1f ms", k, v.n, Double(v.ns) / 1e6))
        }
        byClass = [:]
    }
}

/// Local diagnostic: which layers redraw (`-[CALayer display]`), by layer and delegate class,
/// with their pixel area. `FLASHTEX_REALDOC_DISPLAYS=1`.
@MainActor
enum LayerDisplayCounter {
    static var byClass: [String: (n: Int, px: Double, ns: UInt64)] = [:]
    private static var installed = false
    static func install() {
        guard !installed else { return }
        installed = true
        let sel = #selector(CALayer.display)
        guard let m = class_getInstanceMethod(CALayer.self, sel) else { return }
        typealias Fn = @convention(c) (CALayer, Selector) -> Void
        let original = unsafeBitCast(method_getImplementation(m), to: Fn.self)
        let block: @convention(block) (CALayer) -> Void = { l in
            let t0 = MainThreadStall.nowNs()
            original(l, sel)
            let d = MainThreadStall.nowNs() &- t0
            guard Thread.isMainThread else { return }
            let name = NSStringFromClass(type(of: l)) + " / " + (l.delegate.map { NSStringFromClass(type(of: $0 as AnyObject)) } ?? "-")
            let px = Double(l.bounds.width * l.bounds.height * l.contentsScale * l.contentsScale)
            MainActor.assumeIsolated {
                var e = byClass[name] ?? (0, 0, 0)
                e.n += 1; e.px += px; e.ns &+= d
                byClass[name] = e
            }
        }
        method_setImplementation(m, imp_implementationWithBlock(block))
        // the dirty rects NSView subclasses draw (draw(_:) overrides of these classes)
        for cls in [CompletingTextView.self, LineNumberGutter.self] as [NSView.Type] {
            let dsel = #selector(NSView.draw(_:))
            guard let dm = class_getInstanceMethod(cls, dsel) else { continue }
            typealias DFn = @convention(c) (NSView, Selector, NSRect) -> Void
            let dorig = unsafeBitCast(method_getImplementation(dm), to: DFn.self)
            let dblock: @convention(block) (NSView, NSRect) -> Void = { v, r in
                dorig(v, dsel, r)
                let name = "draw " + NSStringFromClass(type(of: v)) + String(format: " (view %.0fx%.0f)", v.visibleRect.width, v.visibleRect.height)
                MainActor.assumeIsolated {
                    var e = byClass[name] ?? (0, 0, 0)
                    e.n += 1; e.px += Double(r.width * r.height) * 4
                    byClass[name] = e
                }
            }
            method_setImplementation(dm, imp_implementationWithBlock(dblock))
        }
    }
    static func report(_ prefix: String) {
        for (k, v) in byClass.sorted(by: { $0.value.px > $1.value.px }).prefix(20) {
            print(String(format: "\(prefix) display %@: n %d, %.1f Mpx, %.1f ms", k, v.n, v.px / 1e6, Double(v.ns) / 1e6))
        }
        byClass = [:]
    }
}
