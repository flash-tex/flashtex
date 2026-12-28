import CoreGraphics
import FlashTeXDisplayListV3
import Foundation

/// An included PDF page drawn in the state where it is drawn (spec §5.2,
/// `image-state`). pdfTeX writes an included page as a Form XObject, and a
/// form starts from the graphics state of its `Do`: a page without colour
/// operators paints in `\color{red}`'s red, strokes with a `4 w` pen. Core
/// Graphics' `drawPDFPage` starts a page from a new graphics state, so the
/// page is copied into a one-page PDF of its own whose content sets that
/// state first and then runs the page's content stream as it is, under the
/// page's own resources and boxes (no /Rotate: the IMAGE's form matrix turns
/// it, as for the page itself).
enum DL3PageIsland {
    /// The one-page PDFs, by the included page's identity and the state.
    private static let cache: NSCache<NSString, DL3ShadingPage> = DL3ShadingPage.cache()
    private static let lock = NSLock()

    /// `page` drawn after `prefix` (content operators that set the state)
    /// and under `alphas` (`ca` and `CA`, set by an ExtGState),
    /// or nil when the page cannot be copied (the caller then draws the page
    /// as it is: the stream was marked INCOMPLETE for a client that cannot).
    static func page(_ page: CGPDFPage, key: String, prefix: String, alphas: (fill: Double, stroke: Double)? = nil) -> DL3ShadingPage? {
        let k = "\(key)|\(page.pageNumber)|\(prefix)|\(alphas.map { "\($0.fill) \($0.stroke)" } ?? "")" as NSString
        if let p = cache.object(forKey: k) { return p }
        // One copy at a time, read from a document of its own: Core Graphics'
        // documents are not safe to read from two threads (`drawPDFPage`).
        lock.lock()
        defer { lock.unlock() }
        if let p = cache.object(forKey: k) { return p }
        var source = page
        var own: CGPDFDocument?
        if let bytes = DL3PDFBytes.of(page) ?? page.document.flatMap(DL3PDFBytes.of),
           let provider = CGDataProvider(data: bytes.data as CFData), let d = CGPDFDocument(provider),
           let p = d.page(at: page.pageNumber) {
            own = d
            source = p
        }
        let built = withExtendedLifetime(own) { pdf(source, prefix: prefix, alphas: alphas) }
        guard let data = built, let doc = DL3Renderer.openPDF(data: data),
              let island = DL3Renderer.page(of: doc, at: 1) else { return nil }
        let p = DL3ShadingPage(doc, island, bytes: data.count)
        cache.setObject(p, forKey: k, cost: p.bytes)
        return p
    }

    /// The content operators for an included page's inherited state: fill
    /// and stroke colour (DeviceGray, DeviceRGB or DeviceCMYK, as the items
    /// set them), the text render mode and the line state. Empty when every
    /// part is a new page's.
    static func prefix(fill: [Double]?, stroke: [Double]?, textRender: UInt8, line: DL3Stroke?) -> String {
        var ops: [String] = []
        func colour(_ c: [Double], _ op: (String, String, String)) -> String? {
            let v = c.map(DL3Renderer.num).joined(separator: " ")
            switch c.count {
            case 1: return v + " " + op.0
            case 3: return v + " " + op.1
            case 4: return v + " " + op.2
            default: return nil
            }
        }
        if let f = fill, f != [0], let s = colour(f, ("g", "rg", "k")) { ops.append(s) }
        if let s = stroke, s != [0], let t = colour(s, ("G", "RG", "K")) { ops.append(t) }
        if textRender != 0 { ops.append("\(textRender) Tr") }
        if let l = line {
            if l.width != 1 { ops.append(DL3Renderer.num(l.width) + " w") }
            if l.cap != 0 { ops.append("\(l.cap) J") }
            if l.join != 0 { ops.append("\(l.join) j") }
            if l.miter != 10 { ops.append(DL3Renderer.num(l.miter) + " M") }
            if !l.dash.isEmpty || l.phase != 0 { ops.append("[" + l.dash.map(DL3Renderer.num).joined(separator: " ") + "] " + DL3Renderer.num(l.phase) + " d") }
        }
        return ops.joined(separator: "\n")
    }

    /// The one-page PDF: the page's boxes, its /Group and /Resources copied
    /// (each dictionary and stream once, by identity), and one content
    /// stream: `prefix`, then the page's content streams decoded and joined.
    static func pdf(_ page: CGPDFPage, prefix: String, alphas: (fill: Double, stroke: Double)? = nil) -> Data? {
        guard let dict = page.dictionary else { return nil }
        var w = Writer()
        let catalog = w.reserve(), pages = w.reserve(), pageObj = w.reserve(), contents = w.reserve()
        var body = Data((alphas == nil ? prefix : "/\(alphaName) gs\n" + prefix).utf8)
        body.append(0x0A)
        guard let content = content(dict) else { return nil }
        body.append(content)
        var head = "<< /Type /Page /Parent \(pages) 0 R /Contents \(contents) 0 R"
        for key in ["MediaBox", "CropBox"] {
            var a: CGPDFArrayRef?
            if CGPDFDictionaryGetArray(dict, key, &a), let a, let v = w.array(a, depth: 0) { head += " /\(key) " + v }
        }
        if !head.contains("/MediaBox") {
            let b = pageBox(page: dict)
            head += " /MediaBox [\(b.map(DL3Renderer.num).joined(separator: " "))]"
        }
        let res = inheritedResources(dict)
        if let alphas {
            // the page's resources, with one more ExtGState
            var states: CGPDFDictionaryRef?
            if let res { CGPDFDictionaryGetDictionary(res, "ExtGState", &states) }
            guard let others = res.map({ w.entries($0, skip: ["ExtGState"], depth: 0) }) ?? "",
                  let named = states.map({ w.entries($0, skip: [], depth: 0) }) ?? "" else { return nil }
            head += " /Resources <<\(others) /ExtGState <<\(named) /\(alphaName) << /ca \(DL3Renderer.num(alphas.fill))"
                + " /CA \(DL3Renderer.num(alphas.stroke)) >> >> >>"
        } else if let res {
            guard let r = w.dictionary(res, depth: 0) else { return nil }
            head += " /Resources " + r
        } else {
            head += " /Resources << >>"
        }
        var unit: CGPDFReal = 1
        if CGPDFDictionaryGetNumber(dict, "UserUnit", &unit), unit != 1 { head += " /UserUnit " + DL3Renderer.num(Double(unit)) }
        var group: CGPDFDictionaryRef?
        if CGPDFDictionaryGetDictionary(dict, "Group", &group), let group {
            guard let g = w.dictionary(group, depth: 0) else { return nil }
            head += " /Group " + g
        }
        head += " >>"
        guard !w.failed else { return nil }
        w.put(catalog, "<< /Type /Catalog /Pages \(pages) 0 R >>")
        w.put(pages, "<< /Type /Pages /Kids [\(pageObj) 0 R] /Count 1 >>")
        w.put(pageObj, head)
        w.put(contents, "<< /Length \(body.count) >>\nstream\n", body, "\nendstream")
        return w.finish(root: catalog)
    }

    /// An included page as the Form XObject the PDF has, in one-page PDFs
    /// that place it: Core Graphics then draws it, its patterns included, as
    /// it draws the PDF's.
    final class Form: @unchecked Sendable {
        private let writer: Writer, id: Int
        /// By placement and state. A few: a page moves with every edit above it.
        private let cache = NSCache<NSString, DL3ShadingPage>()

        /// Nil when the page cannot be copied. Not while another thread draws
        /// `page`'s document.
        init?(_ page: CGPDFPage, box: CGRect, matrix: CGAffineTransform, group hasGroup: Bool) {
            guard let dict = page.dictionary, let content = DL3PageIsland.content(dict) else { return nil }
            var w = Writer()
            id = w.reserve()
            func nums(_ v: [CGFloat]) -> String { v.map { DL3Renderer.num(Double($0)) }.joined(separator: " ") }
            var head = "<< /Type /XObject /Subtype /Form /FormType 1 /BBox [\(nums([box.minX, box.minY, box.maxX, box.maxY]))]"
                + " /Matrix [\(nums([matrix.a, matrix.b, matrix.c, matrix.d, matrix.tx, matrix.ty]))]"
            var group: CGPDFDictionaryRef?
            if hasGroup, CGPDFDictionaryGetDictionary(dict, "Group", &group), let group {
                guard let g = w.dictionary(group, depth: 0) else { return nil }
                head += " /Group " + g
            } else if hasGroup {
                head += " /Group << /S /Transparency /K false /I false >>" // (pdftex.def's)
            }
            if let res = DL3PageIsland.inheritedResources(dict) {
                guard let r = w.dictionary(res, depth: 0) else { return nil }
                head += " /Resources " + r
            }
            guard !w.failed else { return nil }
            w.put(id, head + " /Length \(content.count) >>\nstream\n", content, "\nendstream")
            writer = w
            cache.countLimit = 16
        }

        /// A page that draws the form through `m`, after `prefix` and under
        /// `alphas`. It has the size of the `page` it is drawn on: of a soft
        /// mask in a form with a /Group, Core Graphics keeps no more than
        /// the page's width and height.
        func placed(_ m: CGAffineTransform, prefix: String, alphas: (fill: Double, stroke: Double)? = nil, page size: CGSize) -> DL3ShadingPage? {
            let box = "[0 0 \(DL3Renderer.num(Double(size.width))) \(DL3Renderer.num(Double(size.height)))]"
            let cm = [m.a, m.b, m.c, m.d, m.tx, m.ty].map { DL3Renderer.num(Double($0)) }.joined(separator: " ")
            let state = alphas.map { "/ExtGState << /A << /ca \(DL3Renderer.num($0.fill)) /CA \(DL3Renderer.num($0.stroke)) >> >>" } ?? ""
            let content = Data("\(state.isEmpty ? "" : "/A gs ")\(prefix)\n\(cm) cm /P Do".utf8), k = "\(box)|\(state)|\(prefix)|\(cm)" as NSString
            if let p = cache.object(forKey: k) { return p }
            var w = writer
            let catalog = w.reserve(), pages = w.reserve(), page = w.reserve(), contents = w.reserve()
            w.put(catalog, "<< /Type /Catalog /Pages \(pages) 0 R >>")
            w.put(pages, "<< /Type /Pages /Kids [\(page) 0 R] /Count 1 >>")
            w.put(page, "<< /Type /Page /Parent \(pages) 0 R /MediaBox \(box) /Contents \(contents) 0 R"
                + " /Resources << \(state) /XObject << /P \(id) 0 R >> >> >>")
            w.put(contents, "<< /Length \(content.count) >>\nstream\n", content, "\nendstream")
            guard let data = w.finish(root: catalog), let doc = DL3Renderer.openPDF(data: data),
                  let drawn = DL3Renderer.page(of: doc, at: 1) else { return nil }
            let p = DL3ShadingPage(doc, drawn, bytes: data.count)
            cache.setObject(p, forKey: k)
            return p
        }
    }

    /// The page's content streams, decoded and joined.
    static func content(_ dict: CGPDFDictionaryRef) -> Data? {
        var body = Data()
        var contentsObj: CGPDFObjectRef?
        guard CGPDFDictionaryGetObject(dict, "Contents", &contentsObj), let contentsObj else { return nil }
        var parts: [CGPDFStreamRef] = []
        var one: CGPDFStreamRef?, many: CGPDFArrayRef?
        if CGPDFObjectGetValue(contentsObj, .stream, &one), let one {
            parts = [one]
        } else if CGPDFObjectGetValue(contentsObj, .array, &many), let many {
            for i in 0 ..< CGPDFArrayGetCount(many) {
                var st: CGPDFStreamRef?
                guard CGPDFArrayGetStream(many, i, &st), let st else { return nil }
                parts.append(st)
            }
        } else {
            return nil
        }
        for st in parts {
            var format = CGPDFDataFormat.raw
            guard let d = CGPDFStreamCopyData(st, &format), format == .raw else { return nil }
            body.append(d as Data)
            body.append(0x0A)
        }
        return body
    }

    /// The ExtGState of `alphas` in the copy's resources.
    private static let alphaName = "FlashTeXAlphas"

    /// The page's /Resources, or its nearest ancestor's (inherited).
    static func inheritedResources(_ page: CGPDFDictionaryRef) -> CGPDFDictionaryRef? {
        var node = page
        for _ in 0 ..< 32 {
            var res: CGPDFDictionaryRef?
            if CGPDFDictionaryGetDictionary(node, "Resources", &res), let res { return res }
            var parent: CGPDFDictionaryRef?
            guard CGPDFDictionaryGetDictionary(node, "Parent", &parent), let parent else { return nil }
            node = parent
        }
        return nil
    }

    /// An inherited /MediaBox (the page's own is read above).
    static func pageBox(page: CGPDFDictionaryRef) -> [Double] {
        var node = page
        for _ in 0 ..< 32 {
            var a: CGPDFArrayRef?
            if CGPDFDictionaryGetArray(node, "MediaBox", &a), let a, CGPDFArrayGetCount(a) == 4 {
                return (0 ..< 4).map { i in var v: CGPDFReal = 0; CGPDFArrayGetNumber(a, i, &v); return Double(v) }
            }
            var parent: CGPDFDictionaryRef?
            guard CGPDFDictionaryGetDictionary(node, "Parent", &parent), let parent else { break }
            node = parent
        }
        return [0, 0, 612, 792]
    }

    /// A PDF writer for copied objects: every dictionary reached from a
    /// dictionary and every stream is an object of its own, written once
    /// (by the Core Graphics object's identity, so shared and cyclic
    /// references stay references); arrays are inline.
    struct Writer {
        var out = Data("%PDF-1.7\n%\u{e2}\u{e3}\u{cf}\u{d3}\n".utf8)
        var offsets: [Int?] = []
        var ids: [UnsafeRawPointer: Int] = [:]
        var failed = false

        mutating func reserve() -> Int { offsets.append(nil); return offsets.count }

        mutating func put(_ n: Int, _ head: String, _ data: Data? = nil, _ tail: String = "") {
            offsets[n - 1] = out.count
            out.append(Data("\(n) 0 obj\n\(head)".utf8))
            if let data { out.append(data) }
            out.append(Data("\(tail)\nendobj\n".utf8))
        }

        func finish(root: Int) -> Data? {
            guard !offsets.contains(where: { $0 == nil }) else { return nil }
            var o = out
            let xref = o.count
            var t = "xref\n0 \(offsets.count + 1)\n0000000000 65535 f \n"
            for off in offsets { t += String(format: "%010d 00000 n \n", off!) }
            t += "trailer\n<< /Size \(offsets.count + 1) /Root \(root) 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
            o.append(Data(t.utf8))
            return o
        }

        /// A dictionary as an object reference (`n 0 R`).
        mutating func dictionary(_ d: CGPDFDictionaryRef, depth: Int) -> String? {
            let id = unsafeBitCast(d, to: UnsafeRawPointer.self)
            if let n = ids[id] { return "\(n) 0 R" }
            guard depth < 64 else { failed = true; return nil }
            let n = reserve()
            ids[id] = n
            guard let body = entries(d, skip: [], depth: depth) else { failed = true; return nil }
            put(n, "<<" + body + " >>")
            return "\(n) 0 R"
        }

        mutating func entries(_ d: CGPDFDictionaryRef, skip: Set<String>, depth: Int) -> String? {
            var pairs: [(String, CGPDFObjectRef)] = []
            var raw: [String: [UInt8]] = [:]
            CGPDFDictionaryApplyBlock(d, { key, obj, _ in
                let bytes = Self.bytes(key)
                let k = String(decoding: bytes, as: UTF8.self)
                pairs.append((k, obj))
                raw[k] = bytes
                return true
            }, nil)
            var s = ""
            for (k, obj) in pairs.sorted(by: { $0.0 < $1.0 }) where !skip.contains(k) && k != "Parent" {
                guard let v = value(obj, depth: depth + 1) else { return nil }
                s += " " + name(raw[k] ?? Array(k.utf8)) + " " + v
            }
            return s
        }

        mutating func array(_ a: CGPDFArrayRef, depth: Int) -> String? {
            guard depth < 64 else { failed = true; return nil }
            var parts: [String] = []
            for i in 0 ..< CGPDFArrayGetCount(a) {
                var obj: CGPDFObjectRef?
                guard CGPDFArrayGetObject(a, i, &obj), let obj, let v = value(obj, depth: depth + 1) else { return nil }
                parts.append(v)
            }
            return "[" + parts.joined(separator: " ") + "]"
        }

        mutating func stream(_ st: CGPDFStreamRef, depth: Int) -> String? {
            let id = unsafeBitCast(st, to: UnsafeRawPointer.self)
            if let n = ids[id] { return "\(n) 0 R" }
            guard depth < 64, let dict = CGPDFStreamGetDictionary(st) else { failed = true; return nil }
            let n = reserve()
            ids[id] = n
            var format = CGPDFDataFormat.raw
            guard let data = CGPDFStreamCopyData(st, &format) as Data?,
                  let body = entries(dict, skip: ["Length", "Filter", "DecodeParms", "F", "FFilter", "FDecodeParms", "DL"], depth: depth) else {
                failed = true; return nil
            }
            var filter: String
            switch format {
            case .raw: filter = ""
            case .jpegEncoded: filter = " /Filter /DCTDecode"
            case .JPEG2000: filter = " /Filter /JPXDecode"
            @unknown default: failed = true; return nil
            }
            // The image filter's own parameters (DCTDecode's /ColorTransform):
            // the last filter's entry of /DecodeParms.
            if format != .raw {
                var parms: CGPDFObjectRef?
                var arr: CGPDFArrayRef?
                if CGPDFDictionaryGetArray(dict, "DecodeParms", &arr), let arr, CGPDFArrayGetCount(arr) > 0 {
                    CGPDFArrayGetObject(arr, CGPDFArrayGetCount(arr) - 1, &parms)
                } else {
                    CGPDFDictionaryGetObject(dict, "DecodeParms", &parms)
                }
                if let parms, CGPDFObjectGetType(parms) == .dictionary {
                    guard let v = value(parms, depth: depth + 1) else { failed = true; return nil }
                    filter += " /DecodeParms " + v
                }
            }
            put(n, "<<" + body + filter + " /Length \(data.count) >>\nstream\n", data, "\nendstream")
            return "\(n) 0 R"
        }

        mutating func value(_ obj: CGPDFObjectRef, depth: Int) -> String? {
            switch CGPDFObjectGetType(obj) {
            case .null: return "null"
            case .boolean:
                var b: CGPDFBoolean = 0
                return CGPDFObjectGetValue(obj, .boolean, &b) ? (b != 0 ? "true" : "false") : nil
            case .integer:
                var i: CGPDFInteger = 0
                return CGPDFObjectGetValue(obj, .integer, &i) ? String(i) : nil
            case .real:
                var r: CGPDFReal = 0
                return CGPDFObjectGetValue(obj, .real, &r) ? DL3Renderer.num(Double(r)) : nil
            case .name:
                var p: UnsafePointer<CChar>?
                guard CGPDFObjectGetValue(obj, .name, &p), let p else { return nil }
                return name(Self.bytes(p))
            case .string:
                var s: CGPDFStringRef?
                guard CGPDFObjectGetValue(obj, .string, &s), let s else { return nil }
                let n = CGPDFStringGetLength(s)
                guard let b = CGPDFStringGetBytePtr(s) else { return "<>" }
                return "<" + (0 ..< n).map { String(format: "%02x", b[$0]) }.joined() + ">"
            case .array:
                var a: CGPDFArrayRef?
                guard CGPDFObjectGetValue(obj, .array, &a), let a else { return nil }
                return array(a, depth: depth)
            case .dictionary:
                var d: CGPDFDictionaryRef?
                guard CGPDFObjectGetValue(obj, .dictionary, &d), let d else { return nil }
                return dictionary(d, depth: depth)
            case .stream:
                var st: CGPDFStreamRef?
                guard CGPDFObjectGetValue(obj, .stream, &st), let st else { return nil }
                return stream(st, depth: depth)
            @unknown default: return nil
            }
        }

        /// A C string's bytes, as they are (a name need not be UTF-8).
        static func bytes(_ p: UnsafePointer<CChar>) -> [UInt8] {
            Array(UnsafeBufferPointer(start: UnsafeRawPointer(p).assumingMemoryBound(to: UInt8.self), count: strlen(p)))
        }

        /// `/name`, its bytes outside `!`–`~`, delimiters and `#` as `#xx`.
        func name(_ bytes: [UInt8]) -> String {
            var o = "/"
            for b in bytes {
                if b < 0x21 || b > 0x7E || "()<>[]{}/%#".utf8.contains(b) { o += String(format: "#%02X", b) } else { o.append(Character(UnicodeScalar(b))) }
            }
            return o
        }
    }
}
