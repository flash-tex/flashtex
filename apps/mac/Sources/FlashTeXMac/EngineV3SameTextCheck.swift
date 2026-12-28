import Foundation

/// Whether the files the engine host keeps are the texts it was sent
/// (`EngineV3Session.scheduleSameTextCheck`): should the two ever differ,
/// every later page would be made from the wrong text.
struct EngineV3SameTextCheck {
    /// A check is due.
    var waiting = false
    /// Documents the last check found different, and sent again.
    private var mended: Set<String> = []

    /// Whether a document found different is sent again: not twice running,
    /// or one that something else keeps writing would compile without end.
    func mends(_ path: String) -> Bool { !mended.contains(path) }

    mutating func checked(_ different: Set<String>) { mended = different }

    struct Drift: Equatable { var held: Int, sent: Int, at: Int }

    /// Where the file at `url` first differs from `text`, and both lengths
    /// in bytes; nil when it is that text. A file that cannot be read is empty.
    static func drift(of url: URL, from text: String) -> Drift? {
        let data = (try? Data(contentsOf: url)) ?? Data()
        var text = text
        return text.withUTF8 { sent in
            data.withUnsafeBytes { held in
                if held.count == sent.count, held.isEmpty || memcmp(held.baseAddress!, sent.baseAddress!, held.count) == 0 { return nil }
                let n = min(held.count, sent.count)
                return Drift(held: held.count, sent: sent.count, at: (0 ..< n).first { held[$0] != sent[$0] } ?? n)
            }
        }
    }
}
