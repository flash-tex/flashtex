import Foundation

// display-list-v3 (docs/protocol/display-list-v3.md): the engine host's wire
// format, decoded. MIT, Foundation only: no engine code (DESIGN.md §3: the
// licence boundary is the host's process boundary), no AppKit/Core Graphics,
// so the same decoder serves any client platform. The reference decoder is
// the Rust crate `crates/display-list-v3` (`flashtex-display-list`); this one
// must decode every stream to the same values, which `DL3Canonical` (the
// canonical text of `dl3-dump --canonical`) checks on every parity fixture.
//
// Decoding fails closed (spec §7): a short body, an unknown item opcode, a
// reference to a path/matrix/unsupported entry that does not exist, or a
// colour of other than 1, 3 or 4 components throws; the caller treats the
// connection as broken and never draws a page it could not decode.

public enum DL3 {
    public static let protocolName = "display-list-v3"
    public static let versionMajor = 3
    /// 3.2: `external_tools`, `TOOL`, `cause` (bibtex, biber, makeindex in the host).
    public static let versionMinor = 2
    /// Scaled points per PDF point: 65536 × 72.27 / 72 = 6578176/100.
    public static let spPerBp = 65781.76
    public static let maxFrame = 1 << 28

    /// The `HELLO` `accept` entry for `SPAN_SHIFT` (§5.3.1): a file's later
    /// lines moved by one amount arrive as one shift, not as every later
    /// span re-declared in `SOURCES`.
    public static let spanShiftCapability = "span-shift-v1"
    /// The `HELLO` `accept` entry for `PROGRESS` (§6.8).
    public static let progressCapability = "progress-v1"
    /// `HELLO.accept`: FORMs flagged INHERITS start from where they are drawn (spec §4.3).
    public static let formStateAccept = "form-state"
    /// `HELLO.accept`: an included PDF page (IMAGE `pdf`) starts from the
    /// colours, text render mode and IMAGE_LINE_STATE where it is drawn
    /// (spec §5.2).
    public static let imageStateAccept = "image-state"
    /// The `HELLO` `accept` entry for SHADING items (§4.8).
    public static let shadingCapability = "shading"
    /// The `HELLO` `accept` entry for FILL_ALPHA and STROKE_ALPHA alone
    /// (§11.3): an ExtGState's `ca` and `CA` (pgf's opacity).
    public static let alphaCapability = "alpha"
    /// The `HELLO` `accept` entry for SOFT_MASK (§4.10): a luminosity
    /// `/SMask` (pgf's fadings, beamer's shadows).
    public static let softMaskCapability = "soft-mask"
    /// The `HELLO` `accept` entry for FILL_PATTERN (§4.11): a fill in a
    /// tiling pattern (pgf's `pattern=`).
    public static let patternCapability = "pattern"
    /// The `HELLO` `accept` entry for LINE_STATE (§11.4): the pen stroked
    /// glyphs are drawn with (pdfrender's outlined text, bookcover's titles).
    public static let lineStateCapability = "line-state"
    /// The `HELLO` `accept` entry for FILL_PATTERN of a shading pattern
    /// (§4.11): pgfplots' `shader=interp` meshes.
    public static let shadingPatternCapability = "shading-pattern"
    /// The app preview's `HELLO.accept` (EngineV3Session), without
    /// `progress-v1`: the families whose items it draws. The Unicode-mode
    /// preview-parity sweep (tools/displaylist/unicode_preview_parity.py)
    /// asks for the same, so it measures the display list the app gets.
    public static let previewAccept = [DL3Diag.capability, spanShiftCapability, shadingCapability, formStateAccept,
                                       alphaCapability, softMaskCapability, patternCapability, lineStateCapability,
                                       shadingPatternCapability, imageStateAccept]
    /// The host capability (`HELLO.capabilities`) for `TRIM`: the client
    /// sends TRIM only to a host that lists it.
    public static let trimCapability = "trim-v1"
    /// Host capability for `ATTEND` (§6.10).
    public static let attendCapability = "attend-v1"
    /// Host capability for performance modes (§6.9): `HELLO.profile` and `PROFILE`.
    public static let profileCapability = "profile-v1"

    public enum Kind {
        public static let cHello: UInt8 = 0x01, compile: UInt8 = 0x02, cancel: UInt8 = 0x03, bye: UInt8 = 0x04
        /// `trim-v1`: the system is short of memory, `{"level": "warning"|"critical"}`; no reply.
        public static let trim: UInt8 = 0x08
        /// `attend-v1` (capability-gated, §6.10): where the caret and the visible page are; no reply.
        public static let attend: UInt8 = 0x09
        public static let hello: UInt8 = 0x41, started: UInt8 = 0x42, font: UInt8 = 0x43, image: UInt8 = 0x44
        public static let page: UInt8 = 0x45, form: UInt8 = 0x46, sources: UInt8 = 0x47, diagnostic: UInt8 = 0x48
        public static let done: UInt8 = 0x49, error: UInt8 = 0x4A, pages: UInt8 = 0x4B
        /// `span-shift-v1` (accept-gated, §5.3.1): spans of a file's later lines moved.
        public static let spanShift: UInt8 = 0x52
        /// 3.2: bibtex/biber/makeindex runs of a compile (spec §6.4).
        public static let tool: UInt8 = 0x4C
        /// `progress-v1` (capability-gated, §6.8): a heartbeat while a compile typesets.
        public static let progress: UInt8 = 0x70
        /// `profile-v1` (capability-gated, §6.9): choose a performance mode (client → host),
        /// and the host's reply with the knobs now in effect (host → client).
        public static let cProfile: UInt8 = 0x07, profile: UInt8 = 0x51

        /// The names `dl3-dump` and the Rust crate's `kind::name` use.
        public static func name(_ k: UInt8) -> String {
            switch k {
            case cHello: "client-hello"
            case compile: "compile"
            case cancel: "cancel"
            case bye: "bye"
            case trim: "trim"
            case attend: "attend"
            case hello: "hello"
            case started: "started"
            case font: "font"
            case image: "image"
            case page: "page"
            case form: "form"
            case sources: "sources"
            case spanShift: "span-shift"
            case diagnostic: "diagnostic"
            case done: "done"
            case error: "error"
            case pages: "pages"
            case tool: "tool"
            case progress: "progress"
            case cProfile: "client-profile"
            case profile: "profile"
            case DL3Diag.kind: "diag"
            default: "unknown"
            }
        }
    }
}

public struct DL3Error: Error, CustomStringConvertible, Equatable, Sendable {
    public var message: String
    public init(_ message: String) { self.message = message }
    public var description: String { message }
}

// MARK: - Bytes

/// Little-endian reader over a byte array (bounds-checked, never traps).
public struct DL3Reader {
    public let bytes: [UInt8]
    public private(set) var i: Int
    public let end: Int

    public init(_ bytes: [UInt8], from: Int = 0, to: Int? = nil) {
        self.bytes = bytes; i = from; end = to ?? bytes.count
    }

    public var left: Int { end - i }

    @inline(__always) mutating func need(_ n: Int) throws {
        guard n >= 0, i + n <= end else { throw DL3Error("truncated at byte \(i) (need \(n), have \(end - i))") }
    }
    public mutating func u8() throws -> UInt8 { try need(1); defer { i += 1 }; return bytes[i] }
    public mutating func u16() throws -> UInt16 {
        try need(2); defer { i += 2 }
        return UInt16(bytes[i]) | UInt16(bytes[i + 1]) << 8
    }
    public mutating func u32() throws -> UInt32 {
        try need(4); defer { i += 4 }
        return UInt32(bytes[i]) | UInt32(bytes[i + 1]) << 8 | UInt32(bytes[i + 2]) << 16 | UInt32(bytes[i + 3]) << 24
    }
    public mutating func i32() throws -> Int32 { Int32(bitPattern: try u32()) }
    public mutating func u64() throws -> UInt64 {
        let lo = UInt64(try u32()), hi = UInt64(try u32())
        return lo | hi << 32
    }
    public mutating func f64() throws -> Double { Double(bitPattern: try u64()) }
    public mutating func take(_ n: Int) throws -> ArraySlice<UInt8> {
        try need(n); defer { i += n }
        return bytes[i ..< i + n]
    }
    /// A `u32` count checked against the bytes left (each element at least
    /// `min` bytes), so a corrupt count cannot make a decoder allocate.
    public mutating func count(_ min: Int) throws -> Int {
        let n = Int(try u32())
        let (product, overflow) = n.multipliedReportingOverflow(by: Swift.max(min, 1))
        guard !overflow, product <= left else { throw DL3Error("count \(n) exceeds the data at byte \(i)") }
        return n
    }
}

// MARK: - Pages and forms (spec §4)

public struct DL3Matrix: Equatable, Sendable {
    public var a, b, c, d, e, f: Double
    public static let identity = DL3Matrix(a: 1, b: 0, c: 0, d: 1, e: 0, f: 0)
    public init(a: Double, b: Double, c: Double, d: Double, e: Double, f: Double) {
        self.a = a; self.b = b; self.c = c; self.d = d; self.e = e; self.f = f
    }
}

public enum DL3RuleKind: UInt8, Sendable { case fill = 0, strokeH = 1, strokeV = 2 }

public enum DL3Item: Equatable, Sendable {
    case glyph(font: UInt16, code: UInt16, x: Int32, y: Int32, col: UInt16)
    case rule(kind: DL3RuleKind, x: Int32, y: Int32, w: Int32, h: Int32)
    case path(UInt32)
    case clip(UInt32)
    case image(id: UInt32, matrix: UInt32)
    case form(id: UInt32, matrix: UInt32)
    case save
    case restore
    case fillColor([Double])
    case strokeColor([Double])
    case matrix(UInt32)
    case span(UInt32)
    case textRender(UInt8)
    case unsupported(UInt32)
    /// Paint the clip with the PDF shading `dict` (its dictionary as the
    /// PDF has it) under matrix `matrix` (§4.8, `accept` `shading`).
    case shading(matrix: UInt32, dict: [UInt8])
    /// The constant alpha of what is filled (`ca`) or stroked (`CA`) from
    /// here on, graphics state as the colours are (§11.3, `accept` `alpha`).
    case fillAlpha(Double)
    case strokeAlpha(Double)
    /// From here on, what is painted is masked by the luminosity of FORM
    /// `form` drawn under matrix `matrix` on black, clipped to its box
    /// (§4.10, `accept` `soft-mask`); graphics state.
    case softMask(form: UInt32, matrix: UInt32)
    /// From here on, PATHs fill with the tiling pattern whose stream
    /// dictionary and cell content are `dict` and `content`, as the PDF has
    /// them, in colour `color` (DeviceGray, DeviceRGB or DeviceCMYK by its
    /// count; empty for a coloured pattern), in the stream's default space
    /// (§4.11, `accept` `pattern`); graphics state, as the fill colour.
    case fillPattern(dict: [UInt8], content: [UInt8], color: [Double])
    /// From here on, glyphs drawn in text render mode 1 or 2 are stroked
    /// with this pen, in stream space (§11.4, `accept` `line-state`);
    /// graphics state. Until one, a new graphics state's pen.
    case lineState(DL3Stroke)
    /// From here on, an included PDF page (IMAGE `pdf`) starts from this
    /// line state, as the PDF's `w`, `J`, `j`, `M`, `d` set it: in user
    /// space, the page's form space under the IMAGE's matrix (§5.2,
    /// `accept` `image-state`); graphics state. Not LINE_STATE, which is
    /// the glyphs' pen in stream space. Until one, a new graphics state's.
    case imageLineState(DL3Stroke)
}

public struct DL3Stroke: Equatable, Sendable {
    public var width: Double, cap: UInt8, join: UInt8, miter: Double, dash: [Double], phase: Double
    public init(width: Double, cap: UInt8, join: UInt8, miter: Double, dash: [Double], phase: Double) {
        self.width = width; self.cap = cap; self.join = join; self.miter = miter; self.dash = dash; self.phase = phase
    }
}

public enum DL3Seg: Equatable, Sendable {
    case move(Double, Double)
    case line(Double, Double)
    case curve(Double, Double, Double, Double, Double, Double)
    case close
}

public struct DL3Path: Equatable, Sendable {
    public enum Paint {
        public static let fill: UInt8 = 1, fillEvenOdd: UInt8 = 2, stroke: UInt8 = 4, clip: UInt8 = 8, clipEvenOdd: UInt8 = 16
    }
    public var paint: UInt8
    public var matrix: UInt32
    public var stroke: DL3Stroke?
    public var segs: [DL3Seg]
}

/// A glyph's exact origin in stream space (bp, y up): spec §4.2 ORIGINS.
public struct DL3Origin: Equatable, Sendable {
    public var x: Double, y: Double
    public init(x: Double, y: Double) { self.x = x; self.y = y }
}

public struct DL3Link: Equatable, Sendable {
    /// left, top, right, bottom (page space, sp).
    public var rect: [Int32]
    public var span: UInt32
    /// 1 goto name, 2 goto num, 3 goto page, 4 URI, 5 raw action, 6 thread
    /// (an unknown kind reads as 5, as the reference decoder does).
    public var kind: UInt8
    public var file: [UInt8]
    public var data: [UInt8]
    public var dataString: String { String(decoding: data, as: UTF8.self) }
}

/// The border a viewer draws round a link (spec §4.5 LINK_BORDERS), read
/// from its annotation's `/Border`, `/BS` and `/C`: one per LINKS entry.
public struct DL3LinkBorder: Equatable, Sendable {
    /// `style`: `/BS /S` (ISO 32000-1 Table 166).
    public static let solid: UInt8 = 0, dashed: UInt8 = 1, underline: UInt8 = 2, beveled: UInt8 = 3, inset: UInt8 = 4
    /// The line width in default user space (bp); 0: no border.
    public var width: Double
    /// Solid, dashed, underline, beveled, inset (a client draws the last
    /// two, and a style it does not know, solid).
    public var style: UInt8
    /// A dashed border's dash array (bp, phase 0).
    public var dash: [Double]
    /// DeviceGray (1), DeviceRGB (3) or DeviceCMYK (4) components; empty:
    /// not drawn.
    public var color: [Double]
    public init(width: Double, style: UInt8, dash: [Double], color: [Double]) {
        self.width = width; self.style = style; self.dash = dash; self.color = color
    }
    /// Whether a viewer draws anything for it.
    public var visible: Bool { width > 0 && !color.isEmpty }
}

public struct DL3Dest: Equatable, Sendable {
    public var named: Bool
    public var name: [UInt8]
    public var kind: UInt8
    public var rect: [Int32]
    public var zoom: Int32
}

public struct DL3Page: Equatable, Sendable {
    public enum StreamKind: Sendable { case page, form }
    public static let flagIncomplete: UInt32 = 1, flagNoGeometry: UInt32 = 2
    /// FORM (`form-state`, spec §4.3): starts from the colours and text
    /// render mode where it is drawn, as a PDF form does.
    public static let flagInherits: UInt32 = 4
    /// The stream draws a form in a state other than a new page's (exact
    /// for a `form-state` client; the host sends it INCOMPLETE to others).
    public static let flagFormState: UInt32 = 8
    /// A FORM that is a transparency group (bit 6, spec §4.9): composited
    /// with alphas 1, then painted with the fill alpha where it is drawn.
    public static let flagGroup: UInt32 = 0x40
    /// The stream draws an included PDF page in a state other than a new
    /// page's (bit 7, spec §4.7: exact for an `image-state` client; the
    /// host sends it INCOMPLETE to others).
    public static let flagImageState: UInt32 = 0x80

    public var kind: StreamKind
    /// PAGE: 0-based ship-out index; FORM: the form's id.
    public var index: UInt32
    public var flags: UInt32 = 0
    /// PAGE: page width/height (sp); FORM: box width, height + depth (sp).
    public var width: Int32 = 0, height: Int32 = 0
    public var counts = [Int32](repeating: 0, count: 10)
    /// MediaBox (PAGE) or BBox (FORM), bp.
    public var box = [Double](repeating: 0, count: 4)
    public var hash = [UInt8](repeating: 0, count: 32)
    /// Matrices 1...n (0 is the identity and is not stored).
    public var matrices: [DL3Matrix] = []
    public var paths: [DL3Path] = []
    public var items: [DL3Item] = []
    public var links: [DL3Link] = []
    public var dests: [DL3Dest] = []
    public var unsupported: [String] = []
    /// ORIGINS (spec §4.2): the exact origin of each GLYPH item, in item
    /// order, in stream space (bp, y up); the item's (x, y) is its sp
    /// rounding. Empty when the writer sent none (a writer before ORIGINS):
    /// then the sp position is all there is. Otherwise one per glyph, or
    /// decoding fails.
    public var origins: [DL3Origin] = []
    /// RULE_GEOMETRY (spec §4.4): what the PDF draws each RULE item with, in
    /// item order: `[e, f, x, y, w, h, 0]` for FILL (`re` under the CTM's
    /// translation e, f), `[e, f, x0, y0, x1, y1, lw]` for a stroked rule.
    /// Empty from a writer before it; otherwise one per rule, or decoding fails.
    public var ruleGeometry: [[Double]] = []
    /// LINK_BORDERS (spec §4.5, section 11): the border a viewer draws round
    /// each link, one per `links` entry. Empty when no link of the page has
    /// one drawn (or from a writer before the section); otherwise one per
    /// link, or decoding fails.
    public var linkBorders: [DL3LinkBorder] = []

    public init(kind: StreamKind, index: UInt32) { self.kind = kind; self.index = index }

    public var incomplete: Bool { flags & Self.flagIncomplete != 0 }
    public var noGeometry: Bool { flags & Self.flagNoGeometry != 0 }
    public var inherits: Bool { flags & Self.flagInherits != 0 }
    /// PAGE: its `/Rotate` in quarter turns clockwise, 0–3 (flags bits 4–5, spec §4.7).
    public var quarterTurns: Int { Int((flags >> 4) & 3) }
    /// What the page shows: its content hash and, when it is turned, its
    /// `/Rotate` (outside the hash, spec §4.7), so a rotation-only change
    /// is a change to every bitmap and cache keyed by it. (The turn's byte,
    /// 0xF1–0xF3, is never a byte the keys built on it append: 0 or 1.)
    public var shownHash: [UInt8] { quarterTurns == 0 ? hash : hash + [0xF0 | UInt8(quarterTurns)] }
    public var group: Bool { flags & Self.flagGroup != 0 }
    /// Box width/height in bp.
    public var boxWidth: Double { box[2] - box[0] }
    public var boxHeight: Double { box[3] - box[1] }
    public var hashHex: String { DL3Hex.string(hash) }

    public func matrix(_ n: UInt32) -> DL3Matrix {
        n == 0 || Int(n) > matrices.count ? .identity : matrices[Int(n) - 1]
    }

    public static func decode(kind: StreamKind, body: [UInt8]) throws -> DL3Page {
        var c = DL3Reader(body)
        var p = DL3Page(kind: kind, index: try c.u32())
        p.flags = try c.u32()
        p.width = try c.i32()
        p.height = try c.i32()
        for k in 0 ..< 10 { p.counts[k] = try c.i32() }
        for k in 0 ..< 4 { p.box[k] = try c.f64() }
        p.hash = Array(try c.take(32))
        let n = try c.count(8)
        for _ in 0 ..< n {
            let tag = try c.u32()
            let len = Int(try c.u32())
            try c.need(len)
            var d = DL3Reader(body, from: c.i, to: c.i + len)
            _ = try c.take(len)
            switch tag {
            case 1: // MATRICES
                let m = try d.count(48)
                p.matrices.reserveCapacity(m)
                for _ in 0 ..< m {
                    p.matrices.append(DL3Matrix(a: try d.f64(), b: try d.f64(), c: try d.f64(), d: try d.f64(), e: try d.f64(), f: try d.f64()))
                }
            case 2: p.paths = try decodePaths(&d)
            case 3: p.items = try decodeItems(&d)
            case 4: // LINKS
                let m = try d.count(29)
                for _ in 0 ..< m {
                    let rect = [try d.i32(), try d.i32(), try d.i32(), try d.i32()]
                    let span = try d.u32()
                    let raw = try d.u8()
                    let kind: UInt8 = [1, 2, 3, 4, 6].contains(raw) ? raw : 5
                    let fl = Int(try d.u32()); let file = Array(try d.take(fl))
                    let dl = Int(try d.u32()); let data = Array(try d.take(dl))
                    p.links.append(DL3Link(rect: rect, span: span, kind: kind, file: file, data: data))
                }
            case 5: // DESTS
                let m = try d.count(26)
                for _ in 0 ..< m {
                    let named = try d.u8() != 0
                    let nl = Int(try d.u32()); let name = Array(try d.take(nl))
                    let kind = try d.u8()
                    let rect = [try d.i32(), try d.i32(), try d.i32(), try d.i32()]
                    let zoom = try d.i32()
                    p.dests.append(DL3Dest(named: named, name: name, kind: kind, rect: rect, zoom: zoom))
                }
            case 6: // UNSUPPORTED
                let m = try d.count(2)
                for _ in 0 ..< m {
                    let l = Int(try d.u16())
                    p.unsupported.append(String(decoding: try d.take(l), as: UTF8.self))
                }
            case 7: // ORIGINS
                let m = try d.count(16)
                p.origins.reserveCapacity(m)
                for _ in 0 ..< m { p.origins.append(DL3Origin(x: try d.f64(), y: try d.f64())) }
            case 9: // RULE_GEOMETRY (8 is Typst's PAGE_META, 3.3)
                let m = try d.count(56)
                p.ruleGeometry.reserveCapacity(m)
                for _ in 0 ..< m { p.ruleGeometry.append(try (0 ..< 7).map { _ in try d.f64() }) }
            case 11: // LINK_BORDERS (10 is Typst's COLORSPACES, 3.3)
                let m = try d.count(12)
                p.linkBorders.reserveCapacity(m)
                for _ in 0 ..< m {
                    let width = try d.f64()
                    guard width >= 0, width.isFinite else { throw DL3Error("LINK_BORDERS width \(width)") }
                    let style = try d.u8()
                    let k = Int(try d.u16())
                    var dash: [Double] = []
                    for _ in 0 ..< k { dash.append(try d.f64()) }
                    let nc = Int(try d.u8())
                    guard [0, 1, 3, 4].contains(nc) else { throw DL3Error("LINK_BORDERS colour with \(nc) components") }
                    var color: [Double] = []
                    for _ in 0 ..< nc { color.append(try d.f64()) }
                    p.linkBorders.append(DL3LinkBorder(width: width, style: style, dash: dash, color: color))
                }
            default: break // a later minor version's section: skipped
            }
        }
        if !p.origins.isEmpty {
            let glyphs = p.items.reduce(0) { n, it in if case .glyph = it { return n + 1 }; return n }
            if p.origins.count != glyphs { throw DL3Error("ORIGINS has \(p.origins.count) origins for \(glyphs) glyphs") }
        }
        if !p.ruleGeometry.isEmpty {
            let rules = p.items.reduce(0) { n, it in if case .rule = it { return n + 1 }; return n }
            if p.ruleGeometry.count != rules { throw DL3Error("RULE_GEOMETRY has \(p.ruleGeometry.count) entries for \(rules) rules") }
        }
        if !p.linkBorders.isEmpty, p.linkBorders.count != p.links.count {
            throw DL3Error("LINK_BORDERS has \(p.linkBorders.count) entries for \(p.links.count) links")
        }
        // Every reference must resolve (fail closed).
        for it in p.items {
            switch it {
            case .path(let n), .clip(let n):
                if Int(n) >= p.paths.count { throw DL3Error("item names path \(n) of \(p.paths.count)") }
            case .matrix(let n), .image(_, let n), .form(_, let n), .shading(let n, _), .softMask(_, let n):
                if Int(n) > p.matrices.count { throw DL3Error("item names matrix \(n) of \(p.matrices.count)") }
            case .unsupported(let n):
                if Int(n) >= p.unsupported.count { throw DL3Error("item names unsupported entry \(n)") }
            default: break
            }
        }
        for path in p.paths where Int(path.matrix) > p.matrices.count {
            throw DL3Error("path names matrix \(path.matrix)")
        }
        return p
    }

    /// A path's stroke, or a LINE_STATE (§4.4, §11.4): width, cap, join,
    /// miter limit, the dashes, the phase.
    static func decodeStroke(_ d: inout DL3Reader) throws -> DL3Stroke {
        let width = try d.f64(), cap = try d.u8(), join = try d.u8(), miter = try d.f64()
        let nd = Int(try d.u16())
        var dash: [Double] = []
        for _ in 0 ..< nd { dash.append(try d.f64()) }
        return DL3Stroke(width: width, cap: cap, join: join, miter: miter, dash: dash, phase: try d.f64())
    }

    static func decodePaths(_ d: inout DL3Reader) throws -> [DL3Path] {
        let n = try d.count(9)
        var out: [DL3Path] = []
        out.reserveCapacity(n)
        for _ in 0 ..< n {
            let paint = try d.u8()
            let matrix = try d.u32()
            var stroke: DL3Stroke?
            if paint & DL3Path.Paint.stroke != 0 { stroke = try decodeStroke(&d) }
            let ns = try d.count(1)
            var segs: [DL3Seg] = []
            segs.reserveCapacity(ns)
            for _ in 0 ..< ns {
                switch try d.u8() {
                case 0: segs.append(.move(try d.f64(), try d.f64()))
                case 1: segs.append(.line(try d.f64(), try d.f64()))
                case 2: segs.append(.curve(try d.f64(), try d.f64(), try d.f64(), try d.f64(), try d.f64(), try d.f64()))
                case 3: segs.append(.close)
                case let o: throw DL3Error("unknown path segment \(o)")
                }
            }
            out.append(DL3Path(paint: paint, matrix: matrix, stroke: stroke, segs: segs))
        }
        return out
    }

    static func decodeItems(_ d: inout DL3Reader) throws -> [DL3Item] {
        var out: [DL3Item] = []
        out.reserveCapacity(d.left / 12)
        while d.left > 0 {
            let o = try d.u8()
            switch o {
            case 0x01: out.append(.glyph(font: try d.u16(), code: try d.u16(), x: try d.i32(), y: try d.i32(), col: try d.u16()))
            case 0x02:
                let k = try d.u8()
                guard let kind = DL3RuleKind(rawValue: k) else { throw DL3Error("unknown rule kind \(k)") }
                out.append(.rule(kind: kind, x: try d.i32(), y: try d.i32(), w: try d.i32(), h: try d.i32()))
            case 0x03: out.append(.path(try d.u32()))
            case 0x04: out.append(.clip(try d.u32()))
            case 0x05: out.append(.image(id: try d.u32(), matrix: try d.u32()))
            case 0x06: out.append(.form(id: try d.u32(), matrix: try d.u32()))
            case 0x07: out.append(.save)
            case 0x08: out.append(.restore)
            case 0x09, 0x0A:
                let n = Int(try d.u8())
                guard n == 1 || n == 3 || n == 4 else { throw DL3Error("colour with \(n) components") }
                var v: [Double] = []
                for _ in 0 ..< n { v.append(try d.f64()) }
                out.append(o == 0x09 ? .fillColor(v) : .strokeColor(v))
            case 0x0B: out.append(.matrix(try d.u32()))
            case 0x0C: out.append(.span(try d.u32()))
            case 0x0D: out.append(.textRender(try d.u8()))
            case 0x0E: out.append(.unsupported(try d.u32()))
            case 0x11: out.append(.fillAlpha(try d.f64()))
            case 0x12: out.append(.strokeAlpha(try d.f64()))
            case 0x15: out.append(.softMask(form: try d.u32(), matrix: try d.u32()))
            case 0x14:
                let m = try d.u32()
                let n = Int(try d.u32())
                out.append(.shading(matrix: m, dict: Array(try d.take(n))))
            case 0x13: out.append(.lineState(try decodeStroke(&d)))
            case 0x17: out.append(.imageLineState(try decodeStroke(&d)))
            case 0x16:
                let dict = Array(try d.take(Int(try d.u32())))
                let content = Array(try d.take(Int(try d.u32())))
                let n = Int(try d.u8())
                guard [0, 1, 3, 4].contains(n) else { throw DL3Error("pattern colour with \(n) components") }
                var v: [Double] = []
                for _ in 0 ..< n { v.append(try d.f64()) }
                out.append(.fillPattern(dict: dict, content: content, color: v))
            default: throw DL3Error("unknown item opcode 0x\(String(o, radix: 16))")
            }
        }
        return out
    }
}

// MARK: - JSON (control messages)

/// A JSON value, Sendable (control messages cross threads).
public enum DL3JSON: Equatable, Sendable {
    case null
    case bool(Bool)
    case int(Int64)
    case double(Double)
    case string(String)
    case array([DL3JSON])
    case object([String: DL3JSON])

    public static func parse(_ bytes: some Collection<UInt8>) throws -> DL3JSON {
        let data = Data(bytes)
        guard String(data: data, encoding: .utf8) != nil else { throw DL3Error("JSON body is not UTF-8") }
        do {
            return from(try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]))
        } catch {
            throw DL3Error("bad JSON: \(error.localizedDescription)")
        }
    }

    static func from(_ any: Any) -> DL3JSON {
        switch any {
        case is NSNull: return .null
        case let s as String: return .string(s)
        case let n as NSNumber:
            if CFGetTypeID(n) == CFBooleanGetTypeID() { return .bool(n.boolValue) }
            if CFNumberIsFloatType(n) {
                let d = n.doubleValue
                return d == d.rounded() && abs(d) < 9e15 ? .int(Int64(d)) : .double(d)
            }
            return .int(n.int64Value)
        case let a as [Any]: return .array(a.map(from))
        case let o as [String: Any]: return .object(o.mapValues(from))
        default: return .null
        }
    }

    public subscript(key: String) -> DL3JSON? { if case .object(let o) = self { o[key] } else { nil } }
    public var string: String? { if case .string(let s) = self { s } else { nil } }
    public var int: Int64? {
        switch self {
        case .int(let i): i
        case .double(let d) where d == d.rounded(): Int64(d)
        default: nil
        }
    }
    public var double: Double? {
        switch self {
        case .int(let i): Double(i)
        case .double(let d): d
        default: nil
        }
    }
    public var bool: Bool? { if case .bool(let b) = self { b } else { nil } }
    public var array: [DL3JSON]? { if case .array(let a) = self { a } else { nil } }

    /// Serialises for the socket (JSONSerialization; keys sorted, so a
    /// request's bytes are deterministic).
    public func data() -> Data {
        (try? JSONSerialization.data(withJSONObject: foundation, options: [.fragmentsAllowed, .sortedKeys, .withoutEscapingSlashes])) ?? Data("null".utf8)
    }

    var foundation: Any {
        switch self {
        case .null: NSNull()
        case .bool(let b): b
        case .int(let i): i
        case .double(let d): d
        case .string(let s): s
        case .array(let a): a.map(\.foundation)
        case .object(let o): o.mapValues(\.foundation)
        }
    }
}

// MARK: - Resources (spec §5)

public struct DL3Font: Sendable {
    public var id: UInt16
    public var key: [UInt8]
    public var info: DL3JSON
    public var program: [UInt8]

    public init(id: UInt16, key: [UInt8], info: DL3JSON, program: [UInt8]) {
        self.id = id; self.key = key; self.info = info; self.program = program
    }

    public var keyHex: String { DL3Hex.string(key) }
    public var format: String? { info["format"]?.string }
    public var pdfName: String? { info["pdf_name"]?.string }
    public var psName: String? { info["ps_name"]?.string }
    /// 3.3 `glyph_ids` (spec §11.1): a GLYPH's `code` is the glyph id in
    /// the face, not a character code (the XeTeX and Typst hosts' native
    /// OpenType/TrueType fonts).
    public var glyphIds: Bool { info["glyph_ids"]?.bool ?? false }
    /// The face of a collection (`.ttc`/`.otc`) the program means; 0 otherwise.
    public var faceIndex: Int { Int(info["face_index"]?.int ?? 0) }
    /// 256 glyph names (code → name), or nil when the font sent none.
    public var encoding: [String?]? {
        guard let a = info["encoding"]?.array else { return nil }
        return (0 ..< 256).map { $0 < a.count ? a[$0].string : nil }
    }
    /// The map's SlantFont/ExtendFont × 1000 (0 = none).
    public var slant: Int { Int(info["slant"]?.int ?? 0) }
    public var extend: Int { Int(info["extend"]?.int ?? 0) }
    /// When slanted or extended: the `/FontMatrix` pdfTeX writes, six numbers.
    public var fontMatrix: [Double]? {
        guard let s = info["font_matrix"]?.string else { return nil }
        let v = s.split(whereSeparator: { $0 == " " || $0 == "[" || $0 == "]" }).compactMap { Double($0) }
        return v.count == 6 ? v : nil
    }

    public static func decode(_ body: [UInt8]) throws -> DL3Font {
        var c = DL3Reader(body)
        let id = try c.u32()
        guard id <= UInt32(UInt16.max) else { throw DL3Error("font id \(id) out of range") }
        let key = Array(try c.take(32))
        let jl = Int(try c.u32())
        let info = try DL3JSON.parse(try c.take(jl))
        let pl = Int(try c.u32())
        let program = Array(try c.take(pl))
        return DL3Font(id: UInt16(id), key: key, info: info, program: program)
    }
}

/// `SPAN_SHIFT` (§5.3.1): `{"shifts": [[file, from, delta], ...]}`. In
/// order, each moves every span the client holds in `file` on a line
/// `>= from` by `delta` lines; `from + delta >= 1` (no line goes below 1).
public struct DL3SpanShifts: Equatable, Sendable {
    public struct Shift: Equatable, Sendable {
        public var file: UInt32, from: UInt32, delta: Int
        public init(file: UInt32, from: UInt32, delta: Int) { self.file = file; self.from = from; self.delta = delta }

        /// Where a span at `line` of `file` is after this shift.
        public func apply(file f: UInt32, line: UInt32) -> UInt32 {
            guard f == file, line >= from else { return line }
            return UInt32(max(1, Int(line) + delta))
        }
    }
    public var shifts: [Shift] = []
    public init(_ shifts: [Shift] = []) { self.shifts = shifts }

    public static func from(_ j: DL3JSON) throws -> DL3SpanShifts {
        var s = DL3SpanShifts()
        for e in j["shifts"]?.array ?? [] {
            guard let a = e.array, a.count == 3 else { throw DL3Error("shifts entry is not [file, from, delta]") }
            guard case .int(let f) = a[0], f >= 0, f <= Int64(UInt32.max),
                  case .int(let from) = a[1], from >= 0, from <= Int64(UInt32.max),
                  case .int(let d) = a[2] else { throw DL3Error("bad shift") }
            guard from + d >= 1 else { throw DL3Error("a shift moves a line below 1") }
            s.shifts.append(.init(file: UInt32(f), from: UInt32(from), delta: Int(d)))
        }
        return s
    }
}

public struct DL3Sources: Equatable, Sendable {
    public var files: [(UInt32, String)] = []
    public var spans: [(UInt32, UInt32, UInt32)] = []

    public static func == (a: DL3Sources, b: DL3Sources) -> Bool {
        a.files.elementsEqual(b.files, by: { $0 == $1 }) && a.spans.elementsEqual(b.spans, by: { $0 == $1 })
    }

    public static func from(_ j: DL3JSON) throws -> DL3Sources {
        var s = DL3Sources()
        func u32(_ v: DL3JSON) -> UInt32? {
            guard case .int(let i) = v, i >= 0, i <= Int64(UInt32.max) else { return nil }
            return UInt32(i)
        }
        for f in j["files"]?.array ?? [] {
            guard let a = f.array else { throw DL3Error("files entry is not an array") }
            guard a.count == 2 else { throw DL3Error("files entry is not [id, path]") }
            guard let id = u32(a[0]) else { throw DL3Error("bad file id") }
            guard let p = a[1].string else { throw DL3Error("bad path") }
            s.files.append((id, p))
        }
        for e in j["spans"]?.array ?? [] {
            guard let a = e.array else { throw DL3Error("spans entry is not an array") }
            guard a.count == 3 else { throw DL3Error("spans entry is not [id, file, line]") }
            guard let id = u32(a[0]) else { throw DL3Error("bad span id") }
            guard let f = u32(a[1]) else { throw DL3Error("bad span file") }
            guard let l = u32(a[2]) else { throw DL3Error("bad span line") }
            s.spans.append((id, f, l))
        }
        return s
    }
}

// MARK: - Events

/// One decoded host message.
public enum DL3Event: Sendable {
    case hello(DL3JSON)
    case started(DL3JSON)
    case font(DL3Font)
    case image(DL3JSON)
    case page(DL3Page)
    case form(DL3Page)
    case sources(DL3Sources)
    /// `span-shift-v1` (§5.3.1), for a client that accepted it.
    case spanShift(DL3SpanShifts)
    case diagnostic(DL3JSON)
    case done(DL3JSON)
    case error(DL3JSON)
    case pages(DL3JSON)
    /// 3.2: `{"id", "event": run|done|skip|settled, ...}` (§6.4).
    case tool(DL3JSON)
    /// `diag-v1` (§6.7), for a client that accepted it.
    case diag(DL3Diag)
    /// `progress-v1` (§6.8), for a client that accepted it: `{"id", "pass", "page"}`.
    case progress(DL3JSON)
    /// A kind this version does not know (a later minor version's): skipped.
    case other(UInt8, Int)

    public static func decode(kind k: UInt8, body: [UInt8]) throws -> DL3Event {
        switch k {
        case DL3.Kind.hello: .hello(try DL3JSON.parse(body))
        case DL3.Kind.started: .started(try DL3JSON.parse(body))
        case DL3.Kind.font: .font(try DL3Font.decode(body))
        case DL3.Kind.image: .image(try DL3JSON.parse(body))
        case DL3.Kind.page: .page(try DL3Page.decode(kind: .page, body: body))
        case DL3.Kind.form: .form(try DL3Page.decode(kind: .form, body: body))
        case DL3.Kind.sources: .sources(try DL3Sources.from(try DL3JSON.parse(body)))
        case DL3.Kind.spanShift: .spanShift(try DL3SpanShifts.from(try DL3JSON.parse(body)))
        case DL3.Kind.diagnostic: .diagnostic(try DL3JSON.parse(body))
        case DL3.Kind.done: .done(try DL3JSON.parse(body))
        case DL3.Kind.error: .error(try DL3JSON.parse(body))
        case DL3.Kind.pages: .pages(try DL3JSON.parse(body))
        case DL3.Kind.tool: .tool(try DL3JSON.parse(body))
        case DL3Diag.kind: .diag(try DL3Diag.decode(body))
        case DL3.Kind.progress: .progress(try DL3JSON.parse(body))
        default: .other(k, body.count)
        }
    }
}

// MARK: - Frames

public enum DL3Frames {
    /// Splits a file of frames (back to back, no HELLO: spec §6.6).
    public static func split(_ bytes: [UInt8]) throws -> [(kind: UInt8, body: [UInt8])] {
        var out: [(UInt8, [UInt8])] = []
        var r = DL3Reader(bytes)
        while r.left > 0 {
            guard r.left >= 5 else { throw DL3Error("truncated frame header") }
            let len = Int(try r.u32())
            guard len >= 1, len <= DL3.maxFrame else { throw DL3Error("bad frame length \(len)") }
            guard r.left >= len else { throw DL3Error("truncated frame") }
            let k = try r.u8()
            out.append((k, Array(try r.take(len - 1))))
        }
        return out
    }

    /// One frame's bytes.
    public static func encode(kind: UInt8, body: Data) -> Data {
        var d = Data(capacity: body.count + 5)
        let len = UInt32(body.count + 1)
        d.append(contentsOf: [UInt8(len & 0xFF), UInt8(len >> 8 & 0xFF), UInt8(len >> 16 & 0xFF), UInt8(len >> 24), kind])
        d.append(body)
        return d
    }
}

public enum DL3Hex {
    static let digits = Array("0123456789abcdef".utf8)
    public static func string(_ bytes: some Sequence<UInt8>) -> String {
        var out: [UInt8] = []
        for b in bytes { out.append(digits[Int(b >> 4)]); out.append(digits[Int(b & 15)]) }
        return String(decoding: out, as: UTF8.self)
    }
}
