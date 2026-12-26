//  Diagnostic branch only, never merged: prints the stack when the recorder dies.
import AppKit

enum CrashTrace {
    private static func dump(_ title: StaticString) {
        write(2, title.utf8Start, title.utf8CodeUnitCount)
        var frames = [UnsafeMutableRawPointer?](repeating: nil, count: 128)
        backtrace_symbols_fd(&frames, backtrace(&frames, 128), 2)
    }
    static let install: Void = {
        if ProcessInfo.processInfo.environment["SNAP_SCROLLBARS"] == "1" { // this process only
            var d = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
            d["AppleShowScrollBars"] = "Always"
            UserDefaults.standard.setVolatileDomain(d, forName: UserDefaults.argumentDomain)
        }
        FileHandle.standardError.write(Data("CRASHTRACE scroller=\(NSScroller.preferredScrollerStyle.rawValue) scale=\(NSScreen.main?.backingScaleFactor ?? 0)\n".utf8))
        for s in [SIGTRAP, SIGILL, SIGABRT, SIGSEGV, SIGBUS] {
            signal(s) { s in
                CrashTrace.dump("\nCRASHTRACE signal, stack:\n")
                signal(s, SIG_DFL)
                raise(s)
            }
        }
        typealias Hook = @convention(c) (AnyObject) -> AnyObject
        typealias SetHook = @convention(c) (Hook) -> Hook?
        if let p = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "objc_setExceptionPreprocessor") {
            _ = unsafeBitCast(p, to: SetHook.self)({ e in
                if let x = e as? NSException {
                    if x.name.rawValue == "NSGenericException" { LoopTrace.dump() }
                    FileHandle.standardError.write(Data("\nCRASHTRACE exception \(x.name.rawValue): \(x.reason ?? "")\n".utf8))
                }
                CrashTrace.dump("CRASHTRACE exception stack:\n")
                return e
            })
        }
    }()
}
