import Darwin
import Foundation

/// What main was doing in its long run-loop turns: a sampler for `MainThreadStallMonitor`
/// (`start(sampleAfterMs:)`; lane app-stall-2, #2144). Every millisecond, while main has been in
/// one turn for longer than `thresholdMs`, it suspends main, walks its frame-pointer chain and
/// resumes it (arm64 keeps frame pointers). Each sample is filed under its turn; `report` prints,
/// for the turns that went over the threshold, the functions found most often on main's stack
/// (inclusive), so a stall that only a slow hosted VM shows can be named on a fast Mac run under
/// load. It captures blocked waits (a lock, a semaphore, I/O) as well as work. Off, nothing runs.
final class MainThreadHangSampler: @unchecked Sendable {
    let thresholdMs: Double
    private let thresholdNs: UInt64
    private let mainThread: thread_act_t
    private let lock = NSLock()
    private var stopped = false
    /// Samples per turn start: each a stack of return addresses, innermost first.
    private var samples: [UInt64: [[UInt]]] = [:]
    private var turnMs: [UInt64: Double] = [:]
    private let state: () -> (busy: Bool, turnStart: UInt64)

    /// Call on main (it records main's thread port). `state` reads the monitor's current turn.
    init(thresholdMs: Double, state: @escaping () -> (busy: Bool, turnStart: UInt64)) {
        self.thresholdMs = thresholdMs
        thresholdNs = UInt64(thresholdMs * 1e6)
        mainThread = mach_thread_self()
        self.state = state
    }

    func start() {
        let t = Thread { [self] in run() }
        t.qualityOfService = .userInteractive
        t.start()
    }

    func stop() { lock.lock(); stopped = true; lock.unlock() }

    /// The monitor ended a turn of `ms` that began at `startNs`.
    func turnEnded(startNs: UInt64, ms: Double) {
        lock.lock(); defer { lock.unlock() }
        if samples[startNs] != nil { turnMs[startNs] = ms }
    }

    private func run() {
        var frames = [UInt](repeating: 0, count: 128)
        while true {
            lock.lock(); let done = stopped; lock.unlock()
            if done { return }
            let (busy, start) = state()
            if busy, MainThreadStall.nowNs() &- start > thresholdNs {
                let n = frames.withUnsafeMutableBufferPointer { walkMain(into: $0) }
                if n > 0 {
                    let stack = Array(frames[0 ..< n])
                    lock.lock(); samples[start, default: []].append(stack); lock.unlock()
                }
            }
            usleep(1000)
        }
    }

    /// Suspends main, reads its pc/lr and frame chain into `out` (no allocation while it is
    /// suspended: main may hold the malloc lock), resumes it. The number of frames.
    private func walkMain(into out: UnsafeMutableBufferPointer<UInt>) -> Int {
        guard thread_suspend(mainThread) == KERN_SUCCESS else { return 0 }
        defer { thread_resume(mainThread) }
        var st = arm_thread_state64_t()
        var count = mach_msg_type_number_t(MemoryLayout<arm_thread_state64_t>.size / MemoryLayout<UInt32>.size)
        let kr = withUnsafeMutablePointer(to: &st) {
            $0.withMemoryRebound(to: natural_t.self, capacity: Int(count)) { thread_get_state(mainThread, ARM_THREAD_STATE64, $0, &count) }
        }
        guard kr == KERN_SUCCESS else { return 0 }
        var n = 0
        out[n] = UInt(st.__pc); n += 1
        out[n] = UInt(st.__lr); n += 1
        var fp = UInt(st.__fp)
        while fp != 0, n < out.count {
            var pair: (UInt, UInt) = (0, 0)
            var got: vm_size_t = 0
            let r = withUnsafeMutablePointer(to: &pair) {
                vm_read_overwrite(mach_task_self_, vm_address_t(fp), vm_size_t(MemoryLayout<(UInt, UInt)>.size),
                                  vm_address_t(UInt(bitPattern: $0)), &got)
            }
            guard r == KERN_SUCCESS, pair.1 != 0 else { break }
            out[n] = pair.1 & 0x0000_7FFF_FFFF_FFFF; n += 1 // strip the pointer-auth bits
            guard pair.0 > fp else { break }
            fp = pair.0
        }
        return n
    }

    private static let demangle: (@convention(c) (UnsafePointer<CChar>?, Int, UnsafeMutablePointer<CChar>?, UnsafeMutablePointer<Int>?, UInt32) -> UnsafeMutablePointer<CChar>?)? = {
        guard let p = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "swift_demangle") else { return nil }
        return unsafeBitCast(p, to: (@convention(c) (UnsafePointer<CChar>?, Int, UnsafeMutablePointer<CChar>?, UnsafeMutablePointer<Int>?, UInt32) -> UnsafeMutablePointer<CChar>?).self)
    }()

    private static func symbol(_ addr: UInt, cache: inout [UInt: String]) -> String {
        if let s = cache[addr] { return s }
        var info = Dl_info()
        var name = String(format: "0x%lx", addr)
        if addr > 1, dladdr(UnsafeRawPointer(bitPattern: addr - 1), &info) != 0, let sname = info.dli_sname {
            if let d = demangle, let out = d(sname, strlen(sname), nil, nil, 0) {
                name = String(cString: out); free(out)
            } else {
                name = String(cString: sname)
            }
            if name.count > 160 { name = String(name.prefix(160)) + "…" }
            let image = info.dli_fname.map { (String(cString: $0) as NSString).lastPathComponent } ?? "?"
            name += "  [\(image)]"
        }
        cache[addr] = name
        return name
    }

    /// Prints, for the turns over `reportMs`, each turn's length and its most frequent leaf
    /// functions, then the functions most often on the stack over all of them.
    func report(prefix: String, reportMs: Double, top: Int = 70) {
        stop()
        lock.lock(); let all = samples; let lengths = turnMs; lock.unlock()
        var cache: [UInt: String] = [:]
        let turns = all.filter { (lengths[$0.key] ?? 0) > reportMs }.sorted { $0.key < $1.key }
        print("\(prefix) sampled turns over \(reportMs) ms: \(turns.count)")
        var inclusive: [String: Int] = [:]
        var total = 0
        let longest = Set(turns.sorted { (lengths[$0.key] ?? 0) > (lengths[$1.key] ?? 0) }.prefix(30).map(\.key))
        for (start, stacks) in turns {
            var leaf: [String: Int] = [:]
            for s in stacks {
                total += 1
                var seen = Set<String>()
                for a in s { let f = Self.symbol(a, cache: &cache); if seen.insert(f).inserted { inclusive[f, default: 0] += 1 } }
                // the innermost frame inside FlashTeX code, else the innermost
                let mine = s.lazy.map { Self.symbol($0, cache: &cache) }.first { $0.contains("FlashTeX") } ?? Self.symbol(s[0], cache: &cache)
                leaf[mine, default: 0] += 1
            }
            guard longest.contains(start) else { continue }
            let tops = leaf.sorted { $0.value > $1.value }.prefix(4).map { "\($0.value)x \($0.key)" }.joined(separator: " | ")
            print(String(format: "\(prefix) turn %.1f ms (%d samples): ", lengths[start] ?? 0, stacks.count) + tops)
        }
        if let dump = ProcessInfo.processInfo.environment["FLASHTEX_REALDOC_SAMPLE_DUMP"] {
            // one sample per line, outermost first, frames separated by " ;; " (folded stacks)
            var out = ""
            for (start, stacks) in turns {
                for s in stacks {
                    out += String(format: "%.1f\t", lengths[start] ?? 0) + s.reversed().map { Self.symbol($0, cache: &cache) }.joined(separator: " ;; ") + "\n"
                }
            }
            try? out.write(toFile: dump + "." + prefix.split(separator: " ").dropFirst().first.map(String.init)! + ".txt", atomically: true, encoding: .utf8)
        }
        print("\(prefix) inclusive over \(total) samples:")
        let base = ["XCT", "xctest", "[dyld]", "_CFRunLoopRun", "main  [", "start  ["]
        for (f, c) in inclusive.filter({ e in !base.contains { e.key.contains($0) } }).sorted(by: { $0.value > $1.value }).prefix(top) {
            print(String(format: "\(prefix)   %5d %5.1f%%  ", c, 100 * Double(c) / Double(max(total, 1))) + f)
        }
        print("\(prefix) FlashTeX functions, inclusive:")
        for (f, c) in inclusive.filter({ $0.key.contains("[FlashTeXMacTests]") && !$0.key.contains("thunk") && !$0.key.contains("partial apply") }).sorted(by: { $0.value > $1.value }).prefix(250) {
            print(String(format: "\(prefix)   %5d %5.1f%%  ", c, 100 * Double(c) / Double(max(total, 1))) + f)
        }
    }
}

