import AppKit
import Foundation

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
