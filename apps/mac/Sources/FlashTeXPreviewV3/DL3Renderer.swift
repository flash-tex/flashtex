import CoreGraphics
import CoreText
import Foundation
import CoreImage
import ImageIO
import IOSurface
import ObjectiveC
import FlashTeXDisplayListV3

// The display-list-v3 preview renderer (DESIGN.md §6.2): a decoded page
// drawn through Core Graphics exactly as a PDF viewer paints the engine's
// PDF, so the bitmap equals Core Graphics' own rendering of that PDF
// (`DL3Parity` measures it, zero tolerance).
//
// Type 1 fonts: the FONT resources are the Type 1 programs pdflatex embeds
// (their subsets have the same charstrings), and Core Graphics still loads
// a Type 1 program from memory (`CGFont(CGDataProvider)`), which is also
// the rasteriser that draws the PDF's embedded subsets. So each program is
// loaded once, as sent, and glyphs are drawn by name (`encoding[code]`)
// with the glyph matrix: no conversion, no second rasteriser. A client on
// another platform does the same with FreeType, which reads Type 1 natively;
// the protocol carries nothing platform-specific.
//
// Everything here is safe off the main thread: prepared pages are immutable
// and every raster draws into a private context.

/// sp per bp.
let K = DL3.spPerBp

/// A font program, loaded once per key: Type 1, TrueType and OpenType
/// through Core Graphics (the rasteriser that draws the PDF's embedded
/// programs), Type 3 bitmap fonts as image masks (protocol §5.1.1).
public final class DL3RenderFont: @unchecked Sendable {
    /// One Type 3 glyph: its 1-bit mask and where it sits in glyph space.
    public struct Type3Glyph { public var mask: CGImage?; public var rect: CGRect }

    public let key: String
    /// Outline fonts; nil for Type 3.
    public let cgFont: CGFont?
    /// code → glyph (0: none / .notdef). Empty for a `glyph_ids` font.
    public let glyphs: [CGGlyph]
    /// `glyph_ids` (spec §11.1, the XeTeX and Typst hosts' native fonts): a
    /// code is the glyph id itself, below this count; 0 for a font whose
    /// codes go through `glyphs`.
    public let glyphIdCount: Int
    /// Type 3: code → mask.
    public let type3: [Int: Type3Glyph]?
    /// Glyph space → text space beyond the program's own FontMatrix
    /// (pdfTeX's `font_matrix` for SlantFont/ExtendFont), else identity.
    /// Type 3: the font's whole `/FontMatrix` (bitmap pixels → text space).
    public let fontTransform: CGAffineTransform
    /// The program's bounding box at size 1 in glyph space (text units),
    /// or nil when it is empty or not finite: then a tile never culls the
    /// font's glyphs (`DL3Renderer.rasterizeTile`).
    public let inkBox: CGRect?

    init(key: String, cgFont: CGFont?, glyphs: [CGGlyph], glyphIdCount: Int = 0, type3: [Int: Type3Glyph]? = nil, fontTransform: CGAffineTransform) {
        self.key = key; self.cgFont = cgFont; self.glyphs = glyphs; self.glyphIdCount = glyphIdCount; self.type3 = type3; self.fontTransform = fontTransform
        // Tile culling (DL3Tiles): an outline font's bounding box. A Type 3
        // font has none here, so its glyphs are never culled (and its pages
        // are cut from one whole-page raster, `tilesByTranslation`).
        if let cgFont {
            let box = CTFontGetBoundingBox(CTFontCreateWithGraphicsFont(cgFont, 1, nil, nil)).standardized
            inkBox = box.width.isFinite && box.height.isFinite && box.width > 0 && box.height > 0 ? box : nil
        } else {
            inkBox = nil
        }
    }

    /// Whether `code` draws anything.
    public func draws(_ code: Int) -> Bool {
        if let type3 { return type3[code]?.mask != nil }
        // A glyph id is drawn whatever it is, 0 too: the PDF shows glyph 0
        // (CID 0, the font's .notdef box) where the shaper found no glyph
        // (XeTeX keeps those in a native word with inter-word space shaping:
        // Latin words in an Arabic font were boxes in xelatex's PDF and ours,
        // and blank in the preview).
        if glyphIdCount > 0 { return code >= 0 && code < glyphIdCount }
        return glyph(code) != 0
    }

    /// The outline glyph `code` draws (0: none / .notdef): the glyph id
    /// itself for a `glyph_ids` font, else the code's entry in `glyphs`.
    /// Every outline lookup goes through here: a `glyph_ids` code is not a
    /// character code, and reading it through the cmap drew every letter of
    /// a Unicode-mode page as another (`hello` as `?2HHQ`).
    @inline(__always) public func glyph(_ code: Int) -> CGGlyph {
        if glyphIdCount > 0 { return code >= 0 && code < glyphIdCount ? CGGlyph(code) : 0 }
        return code >= 0 && code < glyphs.count ? glyphs[code] : 0
    }

    /// Loads `font`'s program, or says why it cannot be drawn from the display list.
    static func load(_ font: DL3Font) -> Result<DL3RenderFont, DL3Error> {
        let label = "font \(font.pdfName ?? "\(font.id)") (\(font.psName ?? font.info["tex_name"]?.string ?? "?"))"
        if let problem = font.problem { return .failure(DL3Error("\(label): \(problem)")) }
        switch font.format {
        case "type3": return loadType3(font, label: label)
        case "type1", "truetype", "opentype": break
        default: return .failure(DL3Error("\(label): format \(font.format ?? "?") has no program to draw"))
        }
        var program = font.program
        // A slanted or extended Type 1 font: pdfTeX writes `font_matrix` into
        // the embedded program's /FontMatrix (writet1.c t1_modify_fm), and Core
        // Graphics rasterises the glyphs of that program otherwise than the
        // plain program under the same matrix applied outside (pv-fonts p1:
        // 5 and 10 px apart at 2x and 4x, Δ1). So the program gets the matrix,
        // as in the PDF, and no font transform is applied on top.
        var inProgram = false // the font matrix is the program's own /FontMatrix
        if font.format == "type1", let fm = font.fontMatrix, fm.count == 6,
           let patched = Type1Encoding.withFontMatrix(program, fm) {
            program = patched
            inProgram = true
        }
        guard !program.isEmpty, let cg = outlineFont(program, face: font.format == "type1" ? 0 : font.faceIndex) else {
            return .failure(DL3Error("\(label): the program does not load"))
        }
        if font.glyphIds {
            // Codes are glyph ids in the face (XeTeX's native fonts, Typst):
            // drawn as they are, no encoding, no cmap.
            return .success(DL3RenderFont(key: font.keyHex, cgFont: cg, glyphs: [], glyphIdCount: max(1, cg.numberOfGlyphs),
                                          fontTransform: inProgram ? .identity : fontTransform(font, cg)))
        }
        var glyphs = [CGGlyph](repeating: 0, count: 256)
        if font.format == "type1" {
            // A code the sent encoding leaves at .notdef draws the program's
            // built-in glyph for it, as a viewer does for a font dictionary
            // without /Encoding (pdfTeX writes none for a font map entry without
            // an .enc). This also covers FONT frames whose `encoding` missed
            // built-in entries written `dup 1/name put` (no space before the
            // slash; engine displaylist/mod.rs builtin_encoding).
            var names: [String?] = font.encoding ?? [String?](repeating: nil, count: 256)
            var builtIn: [String?]?
            for code in 0 ..< 256 where names[code] == nil || names[code] == ".notdef" || names[code]!.isEmpty {
                if builtIn == nil { builtIn = Type1Encoding.builtIn(font.program) }
                names[code] = builtIn![code]
            }
            var byName: [String: CGGlyph] = [:]
            for (code, name) in names.enumerated() where code < 256 {
                guard let name, !name.isEmpty, name != ".notdef" else { continue }
                if let g = byName[name] { glyphs[code] = g; continue }
                let g = cg.getGlyphWithGlyphName(name: name as CFString)
                byName[name] = g
                glyphs[code] = g
            }
        } else {
            // TrueType/OpenType (writettf/writeotf): the glyph named
            // encoding[code] (post table / CFF charset), `uniXXXX` through the
            // Unicode cmap, `indexN` as glyph index N; a subfont: the glyph
            // the cmap subtable gives subfont[code]; a whole font without an
            // encoding: the PDF TrueType rule (the code through the cmap).
            let ct = CTFontCreateWithGraphicsFont(cg, 1, nil, nil)
            func unicodeGlyph(_ u: Int) -> CGGlyph {
                guard let scalar = Unicode.Scalar(UInt32(max(0, u))) else { return 0 }
                var units = Array(String(Character(scalar)).utf16)
                var gs = [CGGlyph](repeating: 0, count: units.count)
                return CTFontGetGlyphsForCharacters(ct, &units, &gs, units.count) ? gs[0] : 0
            }
            if let sub = font.subfont {
                let cm = font.cmap ?? [3, 1]
                guard cm.count == 2, cm[0] == 0 || (cm[0] == 3 && [1, 10].contains(cm[1])) else {
                    return .failure(DL3Error("\(label): subfont cmap \(cm) is not Unicode"))
                }
                for code in 0 ..< min(256, sub.count) where sub[code] >= 0 { glyphs[code] = unicodeGlyph(sub[code]) }
            } else if let names = font.encoding {
                for (code, name) in names.enumerated() where code < 256 {
                    guard let name, !name.isEmpty, name != ".notdef" else { continue }
                    var g = cg.getGlyphWithGlyphName(name: name as CFString)
                    if g == 0, name.hasPrefix("uni"), name.count == 7, let u = Int(name.dropFirst(3), radix: 16) { g = unicodeGlyph(u) }
                    if g == 0, name.hasPrefix("index"), let n = Int(name.dropFirst(5)), n < cg.numberOfGlyphs { g = CGGlyph(n) }
                    glyphs[code] = g
                }
            } else {
                for code in 0 ..< 256 { glyphs[code] = unicodeGlyph(code) }
            }
        }
        return .success(DL3RenderFont(key: font.keyHex, cgFont: cg, glyphs: glyphs, fontTransform: inProgram ? .identity : fontTransform(font, cg)))
    }

    /// Not quite 1, for a `glyph_ids` font. At a size of a whole number of
    /// pixels, up to 18, Core Graphics adjusts a font's outlines by the
    /// letters it finds in it. The PDF's font is CID-keyed, so it finds none
    /// there; here the font is the whole file, and every letter's edges
    /// differed (9 bp at 2x). A size a hair off whole is not adjusted.
    /// Not for a font with an encoding: the PDF's subset has its letters'
    /// names and is adjusted too, as the whole font is where the text uses
    /// the alphabet (a subset of a few letters can still differ).
    static let pdfTextUnit = CGAffineTransform(scaleX: Double(Float(0.001)) * 1000, y: Double(Float(0.001)) * 1000)

    /// Whether text drawn through `m` (glyph matrix, then the context's) is a
    /// size Core Graphics adjusts. At any other, `pdfTextUnit` only moves an
    /// edge now and then: a pixel or two a page differed from the PDF's.
    static func isAdjustedSize(_ m: CGAffineTransform) -> Bool {
        let size = abs(m.a * m.d - m.b * m.c).squareRoot()
        return size < 18.5 && abs(size - size.rounded()) < 1e-3
    }

    /// Glyph space → text space beyond the program's own 1/unitsPerEm.
    static func fontTransform(_ font: DL3Font, _ cg: CGFont) -> CGAffineTransform {
        guard let fm = font.fontMatrix else { return .identity }
        // The program's FontMatrix is 1/unitsPerEm (what a size-1 font
        // applies); `font_matrix` replaces it.
        let upem = Double(cg.unitsPerEm)
        return CGAffineTransform(a: fm[0] * upem, b: fm[1] * upem, c: fm[2] * upem, d: fm[3] * upem, tx: fm[4] * upem, ty: fm[5] * upem)
    }

    /// The outline program as Core Graphics loads it: face `face` of a
    /// collection (`.ttc`/`.otc`, which `CGFont(CGDataProvider)` does not
    /// open by face), else the program itself.
    static func outlineFont(_ program: [UInt8], face: Int) -> CGFont? {
        let data = Data(program) as CFData
        let isCollection = program.count >= 4 && program[0] == 0x74 && program[1] == 0x74 && program[2] == 0x63 && program[3] == 0x66 // "ttcf"
        if isCollection || face > 0 {
            guard let descs = CTFontManagerCreateFontDescriptorsFromData(data) as? [CTFontDescriptor],
                  face >= 0, face < descs.count else { return nil }
            return CTFontCopyGraphicsFont(CTFontCreateWithFontDescriptor(descs[face], 1, nil), nil)
        }
        guard let provider = CGDataProvider(data: data) else { return nil }
        return CGFont(provider)
    }

    static func loadType3(_ font: DL3Font, label: String) -> Result<DL3RenderFont, DL3Error> {
        guard let fm = font.fontMatrix else { return .failure(DL3Error("\(label): type3 without font_matrix")) }
        let decoded: [DL3Type3Glyph]
        do { decoded = try DL3Type3.decode(font.program) } catch { return .failure(DL3Error("\(label): \(error)")) }
        var out: [Int: Type3Glyph] = [:]
        for g in decoded {
            let rect = CGRect(x: Double(g.llx), y: Double(g.lly), width: Double(g.width), height: Double(g.height))
            guard g.width > 0, g.height > 0, let provider = CGDataProvider(data: Data(g.rows) as CFData),
                  // PDF /ImageMask true /Decode [1 0]: a 1 bit is ink.
                  let mask = CGImage(maskWidth: Int(g.width), height: Int(g.height), bitsPerComponent: 1, bitsPerPixel: 1,
                                     bytesPerRow: g.bytesPerRow, provider: provider, decode: [1, 0], shouldInterpolate: false) else {
                out[Int(g.code)] = Type3Glyph(mask: nil, rect: rect)
                continue
            }
            out[Int(g.code)] = Type3Glyph(mask: mask, rect: rect)
        }
        let t = CGAffineTransform(a: fm[0], b: fm[1], c: fm[2], d: fm[3], tx: fm[4], ty: fm[5])
        return .success(DL3RenderFont(key: font.keyHex, cgFont: nil, glyphs: [], type3: out, fontTransform: t))
    }
}

/// Built-in `/Encoding` of a Type 1 program (`dup N /name put`), for a FONT
/// that sent no `encoding` (the engine always sends one today).
enum Type1Encoding {
    /// The program with its `/FontMatrix` array replaced by `fm`, as
    /// writet1.c's t1_modify_fm writes SlantFont and ExtendFont (a .pfb's
    /// first segment length follows); nil when it has none to replace.
    static func withFontMatrix(_ program: [UInt8], _ fm: [Double]) -> [UInt8]? {
        let key = Array("/FontMatrix".utf8)
        guard program.count > key.count, let at = (0 ... program.count - key.count).first(where: { Array(program[$0 ..< $0 + key.count]) == key }),
              let open = program[at...].firstIndex(where: { $0 == UInt8(ascii: "[") || $0 == UInt8(ascii: "{") }) else { return nil }
        let close: UInt8 = program[open] == UInt8(ascii: "[") ? UInt8(ascii: "]") : UInt8(ascii: "}")
        guard let end = program[open...].firstIndex(of: close) else { return nil }
        let text = Array((fm.map { String($0) }.joined(separator: " ")).utf8)
        var out = Array(program[..<(open + 1)]) + text + Array(program[end...])
        let delta = out.count - program.count
        if program.count > 6, program[0] == 0x80, program[1] == 1, at > 6 {
            let n = Int(program[2]) | Int(program[3]) << 8 | Int(program[4]) << 16 | Int(program[5]) << 24
            guard at < 6 + n else { return nil }
            let m = n + delta
            out[2] = UInt8(m & 0xFF); out[3] = UInt8(m >> 8 & 0xFF); out[4] = UInt8(m >> 16 & 0xFF); out[5] = UInt8(m >> 24 & 0xFF)
        }
        return out
    }

    static let entry = try! NSRegularExpression(pattern: #"dup\s+(\d+)\s*/([^\s/\[\]{}()<>%]+)\s+put"#)

    static func builtIn(_ program: [UInt8]) -> [String?] {
        var names = [String?](repeating: nil, count: 256)
        // The cleartext part (before `eexec`; a PFB's first segment).
        var text = String(decoding: program.prefix(256 << 10), as: UTF8.self)
        if let e = text.range(of: "eexec") { text = String(text[..<e.lowerBound]) }
        guard let enc = text.range(of: "/Encoding") else { return names }
        let tail = String(text[enc.upperBound...])
        if tail.hasPrefix(" StandardEncoding") { return names }
        let ns = tail as NSString
        for m in entry.matches(in: tail, range: NSRange(location: 0, length: ns.length)) {
            if let n = Int(ns.substring(with: m.range(at: 1))), n >= 0, n < 256 { names[n] = ns.substring(with: m.range(at: 2)) }
        }
        return names
    }
}

/// An image resource (spec §5.2), decoded once per key.
public final class DL3RenderImage: @unchecked Sendable {
    /// `.pdf`: an included page drawn as pdfTeX's Form XObject draws it:
    /// `box` is its /BBox, the selected page box in the page's own
    /// coordinates (bp), and `matrix` its /Matrix (identity unless the page
    /// has /Rotate 90, 180 or 270).
    ///
    /// `.image`: pdfTeX's Image XObject itself, the only content of a
    /// one-page PDF (`/I Do` in the unit square), drawn by Core Graphics'
    /// PDF image path as the engine's PDF draws it (a JPEG, `jpegPDF`).
    public enum Payload { case raster(CGImage), pdf(CGPDFPage, box: CGRect, matrix: CGAffineTransform), image(CGPDFPage) }
    public let key: String
    public let payload: Payload
    /// What holding it costs (decoded samples, or the PDF file's size), for
    /// `DL3ResourceCache`'s bound.
    let cost: Int
    /// The document a `.pdf` payload's page belongs to. A `CGPDFPage` does
    /// not retain its document: once the document is released the page draws
    /// nothing (every included PDF page was blank in the preview).
    let document: CGPDFDocument?
    /// `.pdf`: pdfTeX's form has a `/Group` (protocol §5.2 `group`; LaTeX's
    /// pdftex.def gives every included page `/Group <</S/Transparency/K
    /// false/I false>>`), which Core Graphics paints through a transparency
    /// layer.
    let group: Bool
    /// The interpolation quality Core Graphics draws the PDF's image with
    /// (raster only): `.default` for an image without `/Interpolate`, but
    /// `.high` for one of 1 bit per sample (pdfTeX copies a 1-bit grey or
    /// palette PNG as it is: `/BitsPerComponent 1`), which Core Graphics
    /// scales with its high-quality filter and draws with antialiased
    /// edges even when axis-aligned (measured on pv-images' 1-bit grey
    /// page and a 1-bit palette photo at 1, 2 and 4 px/pt: 0 px apart
    /// that way, 521 and 31,255 px at `.default` without antialiasing;
    /// pv-images p5 and p16, runs 43750699156 and 43755355440: `.high` for
    /// every image put p11's 16-bit image 120 px apart).
    let interpolation: CGInterpolationQuality
    /// `.pdf`: the page as a form, for one that cannot be drawn by itself
    /// (`paintsFromPageSpace`).
    let form: DL3PageIsland.Form?
    init(key: String, payload: Payload, document: CGPDFDocument? = nil, cost: Int = 0, group: Bool = false,
         interpolation: CGInterpolationQuality = .default, form: DL3PageIsland.Form? = nil) {
        self.key = key; self.payload = payload; self.document = document; self.cost = cost; self.group = group
        self.form = form
        self.interpolation = interpolation
    }

    static func load(_ info: DL3JSON) -> Result<DL3RenderImage, DL3Error> {
        guard let file = info["file"]?.string, let type = info["type"]?.string else { return .failure(DL3Error("image without file/type")) }
        let key = info["key"]?.string ?? file
        let url = URL(fileURLWithPath: file)
        switch type {
        case "png", "jpeg", "jpg":
            guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
                  let img = CGImageSourceCreateImageAtIndex(src, 0, [kCGImageSourceShouldCache: true] as CFDictionary) else {
                return .failure(DL3Error("\(file): cannot decode"))
            }
            // `/Interpolate true` (graphicx's `interpolate=true`): Core Graphics
            // draws such an XObject smoothed where it shrinks it, as a context
            // draws a CGImage made to interpolate at `.default` quality.
            let interpolate = info["interpolate"]?.bool == true
            // A JPEG pdfTeX writes as it is (its Device space): the XObject
            // pdfTeX writes, drawn through Core Graphics' PDF image path. That
            // path decodes a DCTDecode stream at a reduced size (the DCT's own
            // scaling) chosen from the whole device transform, which a
            // CGImage drawn directly does not match for a rotated image (a
            // 2 cm JPEG turned 30° at 2 px/pt: 2,818 px apart, max Δ 87).
            if type != "png", info["color_space"] == nil, let data = try? Data(contentsOf: url),
               let pdf = jpegPDF(data, interpolate: interpolate), let doc = DL3Renderer.openPDF(data: pdf), let page = DL3Renderer.page(of: doc, at: 1) {
                return .success(DL3RenderImage(key: key, payload: .image(page), document: doc, cost: img.bytesPerRow * img.height))
            }
            var samples = info["color_space"].flatMap { pdfColored(img, $0) } ?? deviceSamples(img)
            // 1 bit per sample, as the PNG has it or as pdfTeX writes it
            // (`pngSamplesAsPDFTeXWrites`): see `interpolation`. Made before
            // the `/Interpolate` copy below, which keeps these samples (a
            // conversion after it would make the image point-sampled again).
            var bilevel = samples.bitsPerComponent == 1
            if type == "png", let header = pngHeader(url) {
                samples = pngSamplesAsPDFTeXWrites(samples, header)
                bilevel = header.depth == 1 || samples.bitsPerComponent == 1
            }
            // A JPEG in the PDF is a DCTDecode stream, which Core Graphics
            // reads through its JPEG data provider; drawn small, that one
            // decodes at a reduced size (the DCT's own scaling) where
            // ImageIO's samples are point-sampled (a frame drawn at 1 px/pt
            // came out black in the preview, grey in the PDF). So the same
            // provider here, in the space chosen above.
            if type != "png", let provider = CGDataProvider(url: url as CFURL), let space = samples.colorSpace,
               let jpeg = CGImage(jpegDataProviderSource: provider, decode: nil, shouldInterpolate: interpolate, intent: samples.renderingIntent),
               jpeg.width == samples.width, jpeg.height == samples.height,
               jpeg.colorSpace?.numberOfComponents == space.numberOfComponents, let recolored = jpeg.copy(colorSpace: space) {
                samples = recolored
            } else if interpolate, let provider = samples.dataProvider, let space = samples.colorSpace,
                      let smooth = CGImage(width: samples.width, height: samples.height, bitsPerComponent: samples.bitsPerComponent,
                                           bitsPerPixel: samples.bitsPerPixel, bytesPerRow: samples.bytesPerRow, space: space,
                                           bitmapInfo: samples.bitmapInfo, provider: provider, decode: samples.decode,
                                           shouldInterpolate: true, intent: samples.renderingIntent) {
                samples = smooth
            }
            return .success(DL3RenderImage(key: key, payload: .raster(samples), cost: img.bytesPerRow * img.height,
                                           interpolation: bilevel ? .high : .default))
        case "pdf":
            guard let doc = DL3Renderer.openPDF(url), let page = DL3Renderer.page(of: doc, at: Int(info["page"]?.int ?? 1)) else {
                return .failure(DL3Error("\(file): cannot open page \(info["page"]?.int ?? 1)"))
            }
            // The PDF has the page as a Form XObject, and Core Graphics maps
            // the patterns of the resources of one with a /Group from the
            // page's default space, not the form's (of one without, from its
            // own): drawn with `drawPDFPage` under
            // the IMAGE's matrix they land elsewhere (arXiv 2201.06128v1
            // p12: cairo's gradients on the A320 figure, 4,192 px at 1x;
            // with each /Matrix taken back through the placement, the same
            // pixels). The soft masks of any form's ExtGStates likewise
            // (slides' fades: beamertheme-mirage's manual, 45,755 px at 2x).
            // A group in CMYK is blended there, for a form only (arXiv
            // 2409.09641v4 p10: Illustrator's figure, 85,176 px at 2x).
            // So such a page is drawn as a form, from a PDF that places it
            // as this one does (`DL3PageIsland.Form`).
            let group = info["group"]?.bool ?? false
            let box = pdfBox(info, page: page)
            let rotate = Int(info["rotate"]?.int ?? Int64(page.rotationAngle))
            var form: DL3PageIsland.Form?
            if (group && blendsOutsideRGB(page)) || paintsFromPageSpace(page, group: group) {
                form = DL3PageIsland.Form(page, box: box, matrix: formMatrix(box: box, rotate: rotate), group: group)
                guard form != nil else {
                    return .failure(DL3Error("\(file): page \(info["page"]?.int ?? 1) has a group, patterns or soft masks and cannot be copied"))
                }
            }
            let size = (try? FileManager.default.attributesOfItem(atPath: file)[.size] as? Int) ?? 0
            return .success(DL3RenderImage(key: key, payload: .pdf(page, box: box, matrix: formMatrix(box: box, rotate: rotate)),
                                           document: doc, cost: size, group: group, form: form))
        default:
            return .failure(DL3Error("\(file): image type \(type) is not drawn"))
        }
    }

    /// Whether the page's /Group blends in a colour space other than RGB.
    static func blendsOutsideRGB(_ page: CGPDFPage) -> Bool {
        var group: CGPDFDictionaryRef?, name: UnsafePointer<CChar>?, space: CGPDFArrayRef?, profile: CGPDFStreamRef?, n: CGPDFInteger = 3
        guard let dict = page.dictionary, CGPDFDictionaryGetDictionary(dict, "Group", &group), let group else { return false }
        if CGPDFDictionaryGetName(group, "CS", &name), let name { return ["DeviceCMYK", "DeviceGray"].contains(String(cString: name)) }
        guard CGPDFDictionaryGetArray(group, "CS", &space), let space, CGPDFArrayGetStream(space, 1, &profile), let profile,
              let info = CGPDFStreamGetDictionary(profile) else { return false }
        return CGPDFDictionaryGetInteger(info, "N", &n) && n != 3
    }

    /// Whether the page's resources, or those of a form XObject it draws,
    /// hold what Core Graphics places from the space of the page that draws
    /// the form: a soft mask, or a pattern where the form has a /Group (a
    /// page's /Resources may come from its /Parent).
    static func paintsFromPageSpace(_ page: CGPDFPage, group: Bool) -> Bool {
        guard var node = page.dictionary else { return false }
        for _ in 0 ..< 32 {
            var res: CGPDFDictionaryRef?
            if CGPDFDictionaryGetDictionary(node, "Resources", &res), let res { return resourcesHave(res, patterns: group, depth: 0) }
            var parent: CGPDFDictionaryRef?
            guard CGPDFDictionaryGetDictionary(node, "Parent", &parent), let parent else { return false }
            node = parent
        }
        return false
    }

    static func resourcesHave(_ res: CGPDFDictionaryRef, patterns: Bool, depth: Int) -> Bool {
        var named: CGPDFDictionaryRef?
        if patterns, CGPDFDictionaryGetDictionary(res, "Pattern", &named), let named, CGPDFDictionaryGetCount(named) > 0 { return true }
        var states: CGPDFDictionaryRef?, masked = false
        if CGPDFDictionaryGetDictionary(res, "ExtGState", &states), let states {
            CGPDFDictionaryApplyBlock(states, { _, object, _ in
                var state: CGPDFDictionaryRef?, mask: CGPDFDictionaryRef?
                masked = CGPDFObjectGetValue(object, .dictionary, &state) && state.map { CGPDFDictionaryGetDictionary($0, "SMask", &mask) } ?? false
                return !masked
            }, nil)
        }
        if masked { return true }
        var xobjects: CGPDFDictionaryRef?
        guard CGPDFDictionaryGetDictionary(res, "XObject", &xobjects), let xobjects else { return false }
        guard depth < 16 else { return true } // (deeper than any real figure: say yes)
        var found = false
        CGPDFDictionaryApplyBlock(xobjects, { _, object, _ in
            var stream: CGPDFStreamRef?
            guard CGPDFObjectGetValue(object, .stream, &stream), let stream, let dict = CGPDFStreamGetDictionary(stream) else { return true }
            var inner: CGPDFDictionaryRef?
            if CGPDFDictionaryGetDictionary(dict, "Resources", &inner), let inner, inner != res,
               resourcesHave(inner, patterns: patterns, depth: depth + 1) {
                found = true
                return false
            }
            return true
        }, nil)
        return found
    }

    /// A one-page PDF whose page draws only pdfTeX's Image XObject for the
    /// JPEG `data` (writejpg.c `write_jpg`: the frame's size, precision and
    /// components; DeviceGray, DeviceRGB, or DeviceCMYK with
    /// `/Decode [1 0 1 0 1 0 1 0]`; the file as the `/DCTDecode` stream),
    /// in the unit square: `/I Do`, as the PDF's own `cm` then `Do`. Nil
    /// for data pdfTeX would not take (no frame header, other components).
    static func jpegPDF(_ data: Data, interpolate: Bool = false) -> Data? {
        let b = [UInt8](data)
        guard b.count > 4, b[0] == 0xFF, b[1] == 0xD8 else { return nil }
        var i = 2
        var frame: (bpc: Int, h: Int, w: Int, n: Int)?
        while i + 3 < b.count {
            guard b[i] == 0xFF else { return nil }
            let m = b[i + 1]
            if m == 0xFF { i += 1; continue }  // fill byte
            if m == 0xD8 || m == 0x01 || (0xD0...0xD7).contains(m) { i += 2; continue }
            if m == 0xD9 || m == 0xDA { break }
            let len = Int(b[i + 2]) << 8 | Int(b[i + 3])
            // SOF0–SOF15 but DHT (C4), JPG (C8) and DAC (CC): pdfTeX's read_jpg_info
            if (0xC0...0xCF).contains(m), m != 0xC4, m != 0xC8, m != 0xCC {
                guard i + 9 < b.count else { return nil }
                frame = (Int(b[i + 4]), Int(b[i + 5]) << 8 | Int(b[i + 6]), Int(b[i + 7]) << 8 | Int(b[i + 8]), Int(b[i + 9]))
                break
            }
            guard len >= 2 else { return nil }
            i += 2 + len
        }
        guard let f = frame, f.w > 0, f.h > 0 else { return nil }
        let space: String
        switch f.n {
        case 1: space = "/DeviceGray"
        case 3: space = "/DeviceRGB"
        case 4: space = "/DeviceCMYK\n/Decode [1 0 1 0 1 0 1 0]"
        default: return nil
        }
        var out = Data("%PDF-1.4\n".utf8)
        var offsets: [Int] = []
        func obj(_ body: Data) { offsets.append(out.count); out.append(Data("\(offsets.count) 0 obj\n".utf8)); out.append(body); out.append(Data("\nendobj\n".utf8)) }
        obj(Data("<< /Type /Catalog /Pages 2 0 R >>".utf8))
        obj(Data("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".utf8))
        obj(Data("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << /XObject << /I 4 0 R >> >> /Contents 5 0 R >>".utf8))
        var image = Data("<<\n/Type /XObject\n/Subtype /Image\n\(interpolate ? "/Interpolate true\n" : "")/Width \(f.w)\n/Height \(f.h)\n/BitsPerComponent \(f.bpc)\n/Length \(data.count)\n/ColorSpace \(space)\n/Filter /DCTDecode\n>>\nstream\n".utf8)
        image.append(data); image.append(Data("\nendstream".utf8))
        obj(image)
        obj(Data("<< /Length 5 >>\nstream\n/I Do\nendstream".utf8))
        let xref = out.count
        var table = "xref\n0 \(offsets.count + 1)\n0000000000 65535 f \n"
        for o in offsets { table += String(format: "%010d 00000 n \n", o) }
        table += "trailer\n<< /Size \(offsets.count + 1) /Root 1 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
        out.append(Data(table.utf8))
        return out
    }

    /// pdfTeX's form /Matrix for a page with /Rotate (pdftoepdf.c
    /// `write_epdf`; flashtex-engine `pdftoepdf.rs`): the page turns about
    /// its box, clockwise as /Rotate says, and the turned box keeps its
    /// lower-left corner. Identity for 0 or a rotation that is not a
    /// multiple of 90 (pdfTeX writes no matrix then).
    static func formMatrix(box: CGRect, rotate: Int) -> CGAffineTransform {
        let (x1, y1, x2, y2) = (box.minX, box.minY, box.maxX, box.maxY)
        switch ((rotate % 360) + 360) % 360 {
        case 90: return CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: x1 - y1, ty: y1 + x2)
        case 180: return CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: x1 + x2, ty: y1 + y2)
        case 270: return CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: x1 + y2, ty: y1 - x1)
        default: return .identity
        }
    }

    /// The included page's box in bp, in the page's own coordinates
    /// (protocol §5.2: `orig_x`, `orig_y`, `width`, `height`; pdfTeX's /BBox). A box no PDF page can have (non-positive, or
    /// beyond the 14,400-unit page limit, PDF 32000-1 Annex C) is not used:
    /// a host that sends pdfTeX's internal scaled points (bp × 65,781.76)
    /// would shrink the page to nothing (the title-page logo of a 592-page
    /// book vanished). The box `page_box` names is then read from the file
    /// itself, with the PDF defaults pdfTeX also applies (crop falls back to
    /// media; bleed, trim and art to crop).
    static func pdfBox(_ info: DL3JSON, page: CGPDFPage) -> CGRect {
        let w = info["width"]?.double ?? 0, h = info["height"]?.double ?? 0
        let given = CGRect(x: info["orig_x"]?.double ?? 0, y: info["orig_y"]?.double ?? 0, width: w, height: h)
        let limit = 14_400.0
        if w > 0, h > 0, w <= limit, h <= limit, abs(given.minX) <= limit, abs(given.minY) <= limit { return given }
        let kind: CGPDFBox
        switch info["page_box"]?.string {
        case "media": kind = .mediaBox
        case "bleed": kind = .bleedBox
        case "trim": kind = .trimBox
        case "art": kind = .artBox
        default: kind = .cropBox
        }
        return page.getBoxRect(kind)
    }
}

/// The decoded samples in the colour space the host's PDF gives them
/// (IMAGE `color_space`, spec §5.2; Unicode mode writes dvipdfmx's): `icc`,
/// the profile the file embeds (ImageIO tags the samples with it);
/// `calgray`/`calrgb`, the PDF's CalGray/CalRGB with its numbers; an
/// indexed image keeps its palette over that base. With the PDF's
/// `/Intent`, not interpolated. Nil when the description is not one of
/// these (the caller then takes the device space).
func pdfColored(_ img: CGImage, _ cs: DL3JSON) -> CGImage? {
    let nums = { (k: String) -> [CGFloat] in (cs[k]?.array ?? []).compactMap { $0.double }.map { CGFloat($0) } }
    let indexed = img.colorSpace?.model == .indexed
    var base: CGColorSpace?
    switch cs["type"]?.string {
    case "icc":
        base = indexed ? img.colorSpace?.baseColorSpace : img.colorSpace
        guard base?.model == .rgb || base?.model == .monochrome || base?.model == .cmyk else { return nil }
    case "calgray":
        let white = nums("white_point")
        guard white.count == 3, let g = cs["gamma"]?.double else { return nil }
        base = CGColorSpace(calibratedGrayWhitePoint: white, blackPoint: [0, 0, 0], gamma: CGFloat(g))
    case "calrgb":
        let white = nums("white_point"), m = nums("matrix")
        guard white.count == 3, m.count == 9, let g = cs["gamma"]?.double else { return nil }
        let gg = [CGFloat](repeating: CGFloat(g), count: 3)
        base = CGColorSpace(calibratedRGBWhitePoint: white, blackPoint: [0, 0, 0], gamma: gg, matrix: m)
    default: return nil
    }
    guard var space = base else { return nil }
    if indexed {
        let n = space.numberOfComponents
        guard let src = img.colorSpace, src.baseColorSpace?.numberOfComponents == n,
              let table = src.colorTable, table.count >= n, table.count % n == 0,
              let ix = CGColorSpace(indexedBaseSpace: space, last: table.count / n - 1, colorTable: table) else { return nil }
        space = ix
    } else if img.colorSpace?.numberOfComponents != space.numberOfComponents {
        return nil
    }
    let intent: CGColorRenderingIntent
    switch cs["intent"]?.string {
    case "Perceptual": intent = .perceptual
    case "RelativeColorimetric": intent = .relativeColorimetric
    case "Saturation": intent = .saturation
    case "AbsoluteColorimetric": intent = .absoluteColorimetric
    default: intent = .defaultIntent
    }
    guard let provider = img.dataProvider else { return nil }
    return CGImage(width: img.width, height: img.height, bitsPerComponent: img.bitsPerComponent, bitsPerPixel: img.bitsPerPixel,
                   bytesPerRow: img.bytesPerRow, space: space, bitmapInfo: img.bitmapInfo, provider: provider,
                   decode: nil, shouldInterpolate: false, intent: intent)
}

/// A PNG's IHDR bit depth and colour type (bytes 24 and 25 of the file).
func pngHeader(_ url: URL) -> (depth: Int, colorType: Int)? {
    guard let h = try? FileHandle(forReadingFrom: url) else { return nil }
    defer { try? h.close() }
    guard let d = try? h.read(upToCount: 26), d.count == 26,
          Array(d.prefix(8)) == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] else { return nil }
    return (Int(d[d.startIndex + 24]), Int(d[d.startIndex + 25]))
}

/// ImageIO's samples of a PNG at the precision pdfTeX writes them
/// (writepng.c), where ImageIO's differ:
/// * grey at 1, 2 or 4 bits is copied as it is (`/BitsPerComponent 1`, …),
///   while ImageIO expands it to 8 bits; Core Graphics draws a 1-bit image
///   magnified otherwise than its 8-bit expansion (pv-images p5, p16:
///   up to 1,703 px apart, Δ 252);
/// * so is a 1-bit palette image (`/Indexed` with `/BitsPerComponent 1`),
///   which ImageIO gives as 8-bit indices: a 977 × 393 one drawn 85 pt wide
///   at 1x was 2,375 px apart, Δ 229 (probe-images p2), and 0 px drawn as
///   the 1-bit grey is. (2- and 4-bit palettes were 0 px apart as they are.)
/// * 16-bit grey or RGB with alpha keeps its colour at 16 bits, but the
///   SMask holds only the alpha's high byte (`/BitsPerComponent 8`), while
///   ImageIO keeps all 16 bits of alpha (pv-images p11: Δ 2 over the image).
/// Anything else, or a layout this does not know, is returned as it was.
func pngSamplesAsPDFTeXWrites(_ img: CGImage, _ header: (depth: Int, colorType: Int)) -> CGImage {
    guard !img.bitmapInfo.contains(.floatComponents), let data = img.dataProvider?.data,
          let space = img.colorSpace, let base = CFDataGetBytePtr(data) else { return img }
    let w = img.width, h = img.height, rowBytes = img.bytesPerRow, count = CFDataGetLength(data)
    let grey = header.colorType == 0 && [1, 2, 4].contains(header.depth) && space.model == .monochrome
    let palette = header.colorType == 3 && header.depth == 1 && space.model == .indexed
    if grey || palette, img.bitsPerComponent == 8, img.bitsPerPixel == 8, count >= rowBytes * (h - 1) + w {
        let d = header.depth, top = (1 << d) - 1, packed = (w * d + 7) / 8
        var out = [UInt8](repeating: 0, count: packed * h)
        for y in 0 ..< h {
            for x in 0 ..< w {
                // ImageIO's grey expansion is v·255/top: back to v, exactly;
                // a palette image's samples are its indices.
                let s = Int(base[y * rowBytes + x])
                let v = palette ? min(s, top) : (s * top + 127) / 255
                let bit = x * d
                out[y * packed + bit / 8] |= UInt8(v << (8 - d - bit % 8))
            }
        }
        guard let provider = CGDataProvider(data: Data(out) as CFData),
              let packedImage = CGImage(width: w, height: h, bitsPerComponent: d, bitsPerPixel: d, bytesPerRow: packed,
                                        space: space, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.none.rawValue),
                                        provider: provider, decode: nil, shouldInterpolate: false, intent: img.renderingIntent)
        else { return img }
        return packedImage
    }
    if header.depth == 16, header.colorType == 4 || header.colorType == 6, img.bitsPerComponent == 16,
       img.alphaInfo == .last || img.alphaInfo == .first {
        let n = img.bitsPerPixel / 16
        guard n >= 2, count >= rowBytes * (h - 1) + w * n * 2 else { return img }
        let little = img.bitmapInfo.intersection(.byteOrderMask) == .byteOrder16Little
        var bytes = Array(UnsafeBufferPointer(start: base, count: count))
        let a = img.alphaInfo == .last ? n - 1 : 0
        for y in 0 ..< h {
            for x in 0 ..< w {
                let o = y * rowBytes + (x * n + a) * 2
                // alpha := its high byte · 257 (= hi·256 + hi): the SMask's value.
                if little { bytes[o] = bytes[o + 1] } else { bytes[o + 1] = bytes[o] }
            }
        }
        guard let provider = CGDataProvider(data: Data(bytes) as CFData),
              let out = CGImage(width: w, height: h, bitsPerComponent: 16, bitsPerPixel: img.bitsPerPixel, bytesPerRow: rowBytes,
                                space: space, bitmapInfo: img.bitmapInfo, provider: provider, decode: nil,
                                shouldInterpolate: false, intent: img.renderingIntent)
        else { return img }
        return out
    }
    return img
}

/// The decoded samples in the PDF's device colour space, as pdfTeX embeds
/// PNG/JPEG data (`/DeviceGray`, `/DeviceRGB`, `/DeviceCMYK`; no gamma, no
/// profile), not interpolated (no `/Interpolate`). A palette image keeps
/// its palette over the device space: pdfTeX writes `/Indexed /DeviceRGB`
/// with the PLTE bytes, while ImageIO bases the palette on sRGB, or on
/// linear sRGB for a PNG with gAMA 1.0, which pdfTeX ignores.
func deviceSamples(_ img: CGImage) -> CGImage {
    func device(_ model: CGColorSpaceModel?) -> CGColorSpace? {
        switch model {
        case .monochrome?: CGColorSpaceCreateDeviceGray()
        case .rgb?: CGColorSpaceCreateDeviceRGB()
        case .cmyk?: CGColorSpaceCreateDeviceCMYK()
        default: nil
        }
    }
    let space: CGColorSpace
    if img.colorSpace?.model == .indexed {
        guard let src = img.colorSpace, let base = device(src.baseColorSpace?.model), let table = src.colorTable,
              table.count >= base.numberOfComponents, table.count % base.numberOfComponents == 0,
              let ix = CGColorSpace(indexedBaseSpace: base, last: table.count / base.numberOfComponents - 1, colorTable: table)
        else { return img }
        space = ix
    } else {
        guard let d = device(img.colorSpace?.model) else { return img }
        space = d
    }
    guard let provider = img.dataProvider,
          let out = CGImage(width: img.width, height: img.height, bitsPerComponent: img.bitsPerComponent, bitsPerPixel: img.bitsPerPixel,
                            bytesPerRow: img.bytesPerRow, space: space, bitmapInfo: img.bitmapInfo, provider: provider,
                            decode: nil, shouldInterpolate: false, intent: .defaultIntent) else { return img }
    return out
}

/// A page (or form) with its resource ids resolved as they stood when it
/// arrived (spec §5: a later rebinding never changes a page already held).
public struct DL3PreparedPage: @unchecked Sendable {
    public var page: DL3Page { didSet { (formIDs, glyphSpans) = Self.summary(page) } }
    /// The forms the page draws (`needsPDFFallback(forms:)` runs over every
    /// page at each DONE: it walked every item, ~107 ms on main for 592
    /// pages of text in a debug build).
    public private(set) var formIDs: [UInt32] = []
    /// The span ids the page's GLYPH items carry, sorted and unique: forward
    /// search's page summary (the app's EngineV3GlyphIndexes). Made with the
    /// page, where it is prepared (the reader thread): made on main, the
    /// caret follow after a whole compile summarized every page before the
    /// caret's, 100 ms for page 887 of 1,152.
    public private(set) var glyphSpans: [UInt32] = []
    static func formIDs(_ page: DL3Page) -> [UInt32] { summary(page).forms }
    /// One pass over the items: the form ids, and the glyphs' spans.
    static func summary(_ page: DL3Page) -> (forms: [UInt32], spans: [UInt32]) {
        var ids: [UInt32] = []
        var set = Set<UInt32>()
        var span: UInt32 = 0, added: UInt32? = nil
        for it in page.items {
            switch it {
            case .span(let s): span = s
            case .glyph:
                if added != span { set.insert(span); added = span }
            case .form(let id, _), .softMask(let id, _):
                if !ids.contains(id) { ids.append(id) }
            default: break
            }
        }
        return (ids, set.sorted())
    }
    public var fonts: [UInt16: DL3RenderFont]
    public var images: [UInt32: DL3RenderImage]
    /// Why some item cannot be drawn exactly (a font that did not load,
    /// an image that is missing); empty when every item resolved.
    public var problems: [String]

    public init(page: DL3Page, fonts: [UInt16: DL3RenderFont], images: [UInt32: DL3RenderImage], problems: [String] = []) {
        self.page = page; self.fonts = fonts; self.images = images; self.problems = problems
        (formIDs, glyphSpans) = Self.summary(page)
    }

    /// The page as a viewer shows it: turned by its `/Rotate` (spec §4.7).
    public var widthPt: Double { page.quarterTurns % 2 == 0 ? page.boxWidth : page.boxHeight }
    public var heightPt: Double { page.quarterTurns % 2 == 0 ? page.boxHeight : page.boxWidth }
    /// From the page's own points (bp from its unturned top-left, y down:
    /// links, glyph cells, sources) to the shown page's (`DL3Renderer.shownTurn`).
    public var shownTurn: CGAffineTransform {
        DL3Renderer.shownTurn(width: page.boxWidth, height: page.boxHeight, quarterTurns: page.quarterTurns)
    }
    /// The page point (bp, unturned, y down) shown at `p` (bp from the shown page's top-left, y down).
    public func pagePoint(shown p: CGPoint) -> CGPoint { p.applying(shownTurn.inverted()) }
    /// Where a page rectangle (bp, unturned, y down) is shown on the page.
    public func shownRect(_ r: CGRect) -> CGRect { r.isNull ? r : r.applying(shownTurn) }
    /// Needs the exported PDF to be pixel-exact: the engine could not
    /// express something (INCOMPLETE), or a resource did not resolve.
    public var needsPDFFallback: Bool { page.incomplete || !problems.isEmpty }

    /// The same, counting the forms the page draws (a form flagged
    /// INCOMPLETE, e.g. beamer's shaded balls, makes its page inexact).
    public func needsPDFFallback(forms: [UInt32: DL3PreparedPage], depth: Int = 0) -> Bool {
        if needsPDFFallback { return true }
        guard depth < 16 else { return false }
        for id in formIDs {
            if let f = forms[id], f.needsPDFFallback(forms: forms, depth: depth + 1) { return true }
        }
        return false
    }
}

/// Resolves ids to loaded resources, caching fonts and images by key across
/// compiles and connections. Thread-safe.
///
/// Images are kept least-recently-used first out, within `imageLimit`
/// entries and `imageByteLimit` bytes (decoded samples, or the PDF file's
/// size: a `CGPDFDocument` keeps its file mapped). A page that holds an image
/// keeps it alive whatever the cache drops; an id bound again re-reads it.
public final class DL3ResourceCache: @unchecked Sendable {
    public static let shared = DL3ResourceCache()
    private let lock = NSLock()
    private var fonts: [String: Result<DL3RenderFont, DL3Error>] = [:]
    private var images: [String: Result<DL3RenderImage, DL3Error>] = [:]
    /// Image keys, least recently used first.
    private var imageOrder: [String] = []
    private var imageBytes = 0
    public private(set) var imageLimit: Int
    public private(set) var imageByteLimit: Int
    /// Programs by key, so `have_fonts` can name them (the host then sends an empty program).
    private var programs: Set<String> = []

    public init(imageLimit: Int = 256, imageByteLimit: Int = 512 << 20) {
        self.imageLimit = max(1, imageLimit); self.imageByteLimit = max(0, imageByteLimit)
    }

    /// Images held now, and their cost (tests).
    public var heldImages: (count: Int, bytes: Int) { lock.lock(); defer { lock.unlock() }; return (images.count, imageBytes) }

    public var heldFontKeys: [String] { lock.lock(); defer { lock.unlock() }; return programs.sorted() }

    /// New limits for the decoded images (the app's performance mode):
    /// images over them go now, least recently used first.
    public func setImageLimits(count: Int, bytes: Int) {
        lock.lock()
        imageLimit = max(1, count); imageByteLimit = max(0, bytes)
        var gone: [Result<DL3RenderImage, DL3Error>] = []
        while !imageOrder.isEmpty, imageOrder.count > imageLimit || imageBytes > imageByteLimit {
            let old = imageOrder.removeFirst()
            if let g = images.removeValue(forKey: old) { imageBytes -= Self.cost(g); gone.append(g) }
        }
        lock.unlock()
        _ = gone // (released after the lock)
    }

    public func font(_ f: DL3Font) -> Result<DL3RenderFont, DL3Error> {
        let key = f.keyHex
        lock.lock()
        if let hit = fonts[key] { lock.unlock(); return hit }
        lock.unlock()
        if f.program.isEmpty && f.format != "none" && f.problem == nil {
            return .failure(DL3Error("font \(f.pdfName ?? "\(f.id)"): the host sent no program for a key this client does not hold"))
        }
        let r = DL3RenderFont.load(f)
        lock.lock()
        fonts[key] = r
        if case .success = r { programs.insert(key) }
        lock.unlock()
        return r
    }

    public func image(_ info: DL3JSON) -> Result<DL3RenderImage, DL3Error> {
        let key = (info["key"]?.string ?? "") + "|" + (info["file"]?.string ?? "")
        lock.lock()
        if let hit = images[key] {
            if let i = imageOrder.lastIndex(of: key) { imageOrder.remove(at: i) }
            imageOrder.append(key)
            lock.unlock()
            return hit
        }
        lock.unlock()
        let r = DL3RenderImage.load(info)
        lock.lock()
        if images.updateValue(r, forKey: key) == nil {
            imageOrder.append(key)
            imageBytes += Self.cost(r)
        }
        // Drop the least recently used, never the one just loaded.
        while imageOrder.count > 1, imageOrder.count > imageLimit || imageBytes > imageByteLimit {
            let old = imageOrder.removeFirst()
            if let gone = images.removeValue(forKey: old) { imageBytes -= Self.cost(gone) }
        }
        lock.unlock()
        return r
    }

    /// Memory pressure: forgets every cached image. A page that holds one
    /// keeps it (what is on screen stays); the rest are freed, and an id
    /// bound again decodes its image again.
    public func trimImages() {
        lock.lock(); defer { lock.unlock() }
        images = [:]; imageOrder = []; imageBytes = 0
    }

    private static func cost(_ r: Result<DL3RenderImage, DL3Error>) -> Int {
        if case .success(let i) = r { return i.cost }
        return 0
    }
}

/// Per-connection resource ids (spec §5): a FONT/IMAGE (re)binds an id; a
/// page resolves its ids when it arrives.
public struct DL3Bindings: Sendable {
    public var fonts: [UInt16: Result<DL3RenderFont, DL3Error>] = [:]
    public var images: [UInt32: Result<DL3RenderImage, DL3Error>] = [:]
    public init() {}

    public mutating func bind(font: DL3Font, cache: DL3ResourceCache) { fonts[font.id] = cache.font(font) }
    public mutating func bind(image: DL3JSON, cache: DL3ResourceCache) {
        guard let id = image["id"]?.int else { return }
        images[UInt32(truncatingIfNeeded: id)] = cache.image(image)
    }
    public mutating func reset() { fonts = [:]; images = [:] }

    public func prepare(_ page: DL3Page) -> DL3PreparedPage {
        var usedFonts: [UInt16: DL3RenderFont] = [:], usedImages: [UInt32: DL3RenderImage] = [:], problems: [String] = []
        var seenFonts = Set<UInt16>(), seenImages = Set<UInt32>()
        for it in page.items {
            switch it {
            case .glyph(let f, _, _, _, _):
                guard seenFonts.insert(f).inserted else { continue }
                switch fonts[f] {
                case .success(let rf)?: usedFonts[f] = rf
                case .failure(let e)?: problems.append(e.message)
                case nil: problems.append("font id \(f) was never sent")
                }
            case .image(let id, _):
                guard seenImages.insert(id).inserted else { continue }
                switch images[id] {
                case .success(let ri)?: usedImages[id] = ri
                case .failure(let e)?: problems.append(e.message)
                case nil: problems.append("image id \(id) was never sent")
                }
            default: break
            }
        }
        return DL3PreparedPage(page: page, fonts: usedFonts, images: usedImages, problems: problems)
    }
}

/// How a page is painted on screen. `.light` is the PDF exactly (the
/// zero-tolerance parity gate); `.dark` is a reading aid: a dark page, and
/// every colour the page's own items set (text, rules, paths) with its
/// lightness inverted and its hue and saturation kept (black ink becomes
/// near-white, a dark blue link becomes a light blue, a pale box becomes a
/// dark one). A dark area as wide as a title bar keeps its colour, and light
/// text on a dark area contrasts with it (`DL3Renderer.DarkSurfaces`).
/// Images keep their own pixels.
public enum DL3Appearance: Sendable, Equatable {
    case light, dark

    /// The page ground.
    public var background: CGColor {
        switch self {
        case .light: CGColor(gray: 1, alpha: 1)
        // In sRGB, as `darken`'s colours are: `CGColor(gray:)` is generic
        // gray (gamma 1.8), which made a page's own white box a darker
        // patch on the ground (0.125 was 43 of 255 there, 32 in the box).
        case .dark: CGColor(srgbRed: Self.groundLightness, green: Self.groundLightness, blue: Self.groundLightness, alpha: 1)
        }
    }

    /// The dark ground's lightness: white ink maps onto it, so a page's own
    /// white boxes (beamer's background) become the ground, not black. The
    /// app's dark page (`DS.Preview.darkPage`), lighter than the ground
    /// around the pages (`darkGround`, 0.12), so that a page has an edge.
    public static let groundLightness = 0.16

    /// Lightness inversion in HSL onto [ground, 1], hue and saturation kept.
    /// `minLightness`: text keeps at least this lightness (a pure blue link,
    /// lightness 0.5, would otherwise stay dark blue on the dark ground).
    public static func darken(r: Double, g: Double, b: Double, minLightness: Double = 0) -> (Double, Double, Double) {
        let mx = max(r, g, b), mn = min(r, g, b)
        let l = (mx + mn) / 2, d = mx - mn
        let inverted = max(minLightness, groundLightness + (1 - groundLightness) * (1 - l))
        guard d > 1e-9 else { return (inverted, inverted, inverted) }
        let sat = l > 0.5 ? d / (2 - mx - mn) : d / (mx + mn)
        var h: Double
        if mx == r { h = (g - b) / d + (g < b ? 6 : 0) } else if mx == g { h = (b - r) / d + 2 } else { h = (r - g) / d + 4 }
        h /= 6
        let l2 = inverted
        let q = l2 < 0.5 ? l2 * (1 + sat) : l2 + sat - l2 * sat, pp = 2 * l2 - q
        func hue(_ t0: Double) -> Double {
            var t = t0
            if t < 0 { t += 1 }
            if t > 1 { t -= 1 }
            if t < 1.0 / 6 { return pp + (q - pp) * 6 * t }
            if t < 1.0 / 2 { return q }
            if t < 2.0 / 3 { return pp + (q - pp) * (2.0 / 3 - t) * 6 }
            return pp
        }
        return (hue(h + 1.0 / 3), hue(h), hue(h - 1.0 / 3))
    }
}

public enum DL3Renderer {
    /// Colour spaces as a PDF renderer maps the PDF's device spaces.
    static let gray = CGColorSpaceCreateDeviceGray()
    static let rgb = CGColorSpaceCreateDeviceRGB()
    static let cmyk = CGColorSpaceCreateDeviceCMYK()

    /// A device colour as RGB (CMYK naively, as the dark appearance maps it).
    static func rgbComponents(_ c: [Double]) -> (Double, Double, Double) {
        switch c.count {
        case 1: return (c[0], c[0], c[0])
        case 3: return (c[0], c[1], c[2])
        default: // CMYK → RGB (naive), then as RGB
            let k = c[3]
            return ((1 - c[0]) * (1 - k), (1 - c[1]) * (1 - k), (1 - c[2]) * (1 - k))
        }
    }

    static func lightness(_ c: [Double]) -> Double {
        let (r, g, b) = rgbComponents(c)
        return (max(r, g, b) + min(r, g, b)) / 2
    }

    /// `c` as it is, in sRGB, as the dark appearance paints what it keeps.
    static func kept(_ c: [Double]) -> CGColor {
        let (r, g, b) = rgbComponents(c)
        return CGColor(srgbRed: r, green: g, blue: b, alpha: 1)
    }

    /// Dark appearance: text's lightness is at least this on the ground.
    static let textFloor = 0.72

    /// Dark appearance: the large filled areas drawn so far, so that light
    /// text stays readable on the one it sits on (#2806). `color` inverts a
    /// dark area to a pale one, and light text, kept above `textFloor` for
    /// the dark ground, vanished there: metropolis' frame titles, white text
    /// in a black box. One for a page's draw, its forms included; none in the
    /// light appearance.
    final class DarkSurfaces {
        /// Both sides at least this long (bp): an area text can sit on, not
        /// a rule or a mark.
        static let minSide = 8.0
        /// The page's width (bp) times its scale in the context.
        let pageWidth: Double
        /// In device space, in drawing order; `original`, the lightness the
        /// page gives it, and `shown`, the one it is drawn with.
        private(set) var areas: [(box: CGRect, original: Double, shown: Double)] = []

        init(pageWidth: Double, ctm: CGAffineTransform) { self.pageWidth = pageWidth * Self.scale(ctm) }

        static func scale(_ m: CGAffineTransform) -> Double { Double(abs(m.a * m.d - m.b * m.c)).squareRoot() }

        /// Whether an area of lightness `l` and this share of the page's width
        /// keeps its colour: a title bar or a standout slide, dark but told
        /// apart from the dark ground, is a dark-mode surface already. A
        /// narrower one (a chart's bar, a chessboard's square) would sink into
        /// the ground, and is inverted like ink; so is black.
        static func keeps(_ l: Double, widthShare: Double) -> Bool { l >= 0.15 && l < 0.45 && widthShare >= 0.5 }

        /// Notes an area filled with `color` at `alpha`: `box` in user space.
        /// True: it keeps its colour.
        func fill(_ box: CGRect, color c: [Double], alpha: CGFloat, ctm: CGAffineTransform) -> Bool {
            let s = Self.scale(ctm)
            // (at half its colour or less, the area is mostly what is under it)
            guard box.width >= Self.minSide, box.height >= Self.minSide, alpha > 0.5, pageWidth > 0 else { return false }
            let l = DL3Renderer.lightness(c), keep = Self.keeps(l, widthShare: Double(box.width) * s / pageWidth)
            let inverted = DL3Appearance.groundLightness + (1 - DL3Appearance.groundLightness) * (1 - l)
            areas.append((box.applying(ctm), l, keep ? l : inverted))
            return keep
        }

        enum Ink { case onGround, inverted, kept }

        /// How text of lightness `l` is painted at `p` (device space).
        func ink(lightness l: Double, at p: CGPoint) -> Ink {
            guard l >= DL3Renderer.textFloor, let area = areas.last(where: { $0.box.contains(p) }), area.original < DL3Renderer.textFloor else { return .onGround }
            // The further of the two from the area: the inverted text is
            // about the ground's lightness, the kept one nearly white.
            let dark = DL3Appearance.groundLightness + (1 - DL3Appearance.groundLightness) * (1 - l)
            return abs(area.shown - dark) > abs(l - area.shown) ? .inverted : .kept
        }
    }

    static func color(_ c: [Double], _ appearance: DL3Appearance = .light, text: Bool = false) -> CGColor {
        if appearance == .dark {
            let (r, g, b) = rgbComponents(c)
            let d = DL3Appearance.darken(r: r, g: g, b: b, minLightness: text ? textFloor : 0)
            return CGColor(srgbRed: d.0, green: d.1, blue: d.2, alpha: 1)
        }
        let comps = c.map { CGFloat($0) } + [1]
        let space = c.count == 1 ? gray : c.count == 3 ? rgb : cmyk
        return comps.withUnsafeBufferPointer { CGColor(colorSpace: space, components: $0.baseAddress!)! }
    }


    static func affine(_ m: DL3Matrix) -> CGAffineTransform { CGAffineTransform(a: m.a, b: m.b, c: m.c, d: m.d, tx: m.e, ty: m.f) }

    struct GState {
        var fill: CGColor; var stroke: CGColor; var textRender: UInt8
        /// Dark appearance: the fill colour for text, kept readable on the ground.
        var textFill: CGColor?
        /// The stroke colour as the stream gives it (DeviceGray, RGB or CMYK
        /// components), for a hairline drawn as the PDF draws it.
        var strokeComponents: [Double] = [0]
        /// FILL_ALPHA and STROKE_ALPHA (the PDF's `ca` and `CA`, §11.3):
        /// the colours above carry them, as Core Graphics paints a PDF's
        /// constant alpha; an image or a shading is drawn with the fill one.
        var fillAlpha: CGFloat = 1, strokeAlpha: CGFloat = 1
        /// FILL_PATTERN (§4.11): PATHs fill with this tiling pattern (its
        /// stream dictionary, its cell, its colour as the PDF has it) until
        /// a FILL_COLOR.
        var fillPattern: (dict: [UInt8], content: [UInt8], color: [CGFloat])?
        /// The fill colour as the stream gives it (as `strokeComponents`),
        /// and the IMAGE_LINE_STATE (nil: a new graphics state's): what an
        /// included PDF page starts from (`image-state`, spec §5.2).
        var fillComponents: [Double] = [0]
        var imagePen: DL3Stroke?
    }

    /// `c` with the constant alpha `a` (the PDF's range, 0...1).
    static func alpha(_ c: CGColor, _ a: CGFloat) -> CGColor {
        a == 1 ? c : (c.copy(alpha: min(max(a, 0), 1)) ?? c)
    }

    /// Draws `prepared` into `ctx`, whose user space is the page's PDF user
    /// space (bp, y up, the MediaBox's origin at the context's origin).
    /// `forms` are the forms the page may draw (by id).
    public static func draw(_ prepared: DL3PreparedPage, forms: [UInt32: DL3PreparedPage] = [:], in ctx: CGContext,
                            appearance: DL3Appearance = .light) {
        draw(prepared, forms: forms, in: ctx, appearance: appearance, cull: [])
    }

    /// `cull`: the context is clipped to these rects (user space, bp):
    /// glyphs whose ink meets none of them are skipped, nothing else changes
    /// (`clippedTiles`). Empty: draw everything.
    static func draw(_ prepared: DL3PreparedPage, forms: [UInt32: DL3PreparedPage] = [:], in ctx: CGContext,
                     appearance: DL3Appearance = .light, cull: [CGRect]) {
        ctx.saveGState()
        ctx.concatenate(turn(width: prepared.page.boxWidth, height: prepared.page.boxHeight, quarterTurns: prepared.page.quarterTurns))
        ctx.translateBy(x: -prepared.page.box[0], y: -prepared.page.box[1])
        drawStream(prepared, forms: forms, in: ctx, depth: 0, appearance: appearance, cull: cull)
        ctx.restoreGState()
    }

    /// `tile`: the context is a tile of the page raster (`rasterizeTile`):
    /// items outside it are skipped and glyph origins and rule edges are
    /// handed over as the whole page rounds them. `cull`: see `draw`.
    /// `inherited`: a FORM flagged INHERITS starts from the state where it
    /// is drawn (spec §4.3, `form-state`), else from a new page's.
    /// `pageSize`: the page's (bp) when this is a form it draws; nil, this
    /// stream's box. `alphas`: the fill and stroke alpha it starts with (a
    /// FORM's are those where it is drawn, spec §4.9). `surfaces`: the page's,
    /// when this is a form it draws.
    static func drawStream(_ prepared: DL3PreparedPage, forms: [UInt32: DL3PreparedPage], in ctx: CGContext, depth: Int,
                           appearance: DL3Appearance = .light, tile: Tile? = nil, cull: [CGRect] = [], inherited: GState? = nil,
                           pageSize: CGSize? = nil, alphas: (fill: CGFloat, stroke: CGFloat) = (1, 1), surfaces: DarkSurfaces? = nil,
                           patternBase: CGAffineTransform? = nil) {
        let page = prepared.page
        let pageSize = pageSize ?? CGSize(width: page.box[2] - page.box[0], height: page.box[3] - page.box[1])
        let H = page.box[3]
        let black = color([0], appearance)
        var gs = inherited ?? GState(fill: black, stroke: black, textRender: 0, textFill: appearance == .dark ? color([0], appearance, text: true) : nil)
        // (the alphas it starts with: a FORM's are those where it is drawn,
        // 1 in a transparency group)
        if gs.fillAlpha != alphas.fill {
            gs.fillAlpha = alphas.fill
            gs.fill = alpha(gs.fill.copy(alpha: 1) ?? gs.fill, alphas.fill)
            if let t = gs.textFill { gs.textFill = alpha(t.copy(alpha: 1) ?? t, alphas.fill) }
        }
        if gs.strokeAlpha != alphas.stroke {
            gs.strokeAlpha = alphas.stroke
            gs.stroke = alpha(gs.stroke.copy(alpha: 1) ?? gs.stroke, alphas.stroke)
        }
        let surfaces = surfaces ?? (appearance == .dark ? DarkSurfaces(pageWidth: Double(pageSize.width), ctm: ctx.ctm) : nil)
        var inText = false // dark: the text fill is set on the context
        var textInk = DarkSurfaces.Ink.onGround // which of the text's colours that is
        /// Paints an area of the fill colour (`box`, in the stream's space).
        func fillArea(_ box: CGRect, _ paint: () -> Void) {
            guard let surfaces, gs.fillPattern == nil,
                  surfaces.fill(box, color: gs.fillComponents, alpha: gs.fillAlpha, ctm: ctx.ctm) else { return paint() }
            ctx.setFillColor(alpha(kept(gs.fillComponents), gs.fillAlpha))
            paint()
            ctx.setFillColor(gs.fill)
        }
        var stack: [GState] = []
        var glyphMatrix = CGAffineTransform.identity
        // (`glyph_ids` fonts, under the glyph matrix now)
        var offWhole = false
        var lastFont: DL3RenderFont?
        var ink = TileInk()
        // The k-th GLYPH's exact origin (ORIGINS, spec §4.2), when the writer sent them.
        let origins = page.origins
        var glyphIndex = 0
        // The k-th RULE's geometry (RULE_GEOMETRY, spec §4.4), when sent.
        let ruleGeometry = page.ruleGeometry
        var ruleIndex = 0
        ctx.setFillColor(gs.fill)
        ctx.setStrokeColor(gs.stroke)
        ctx.setTextDrawingMode(mode(gs.textRender))
        // Stroked glyphs' pen: a new graphics state's until a LINE_STATE
        // (§11.4); a FORM starts from it too, whatever pen draws it (one
        // that inherits its mode is told its pen as a stroking one would).
        setPen(DL3Stroke(width: 1, cap: 0, join: 0, miter: 10, dash: [], phase: 0), in: ctx)
        // A pattern's space (§4.11): the stream's default space, a page's or
        // a form's where it is drawn; for a transparency group, that of the
        // stream that draws it, as Core Graphics has it.
        let base = patternBase ?? ctx.ctm
        for item in page.items {
            switch item {
            case .glyph(let f, let code, let x, let y, _):
                let gi = glyphIndex
                glyphIndex += 1
                // Stream space (bp, y up): the PDF's own origin, else its sp rounding.
                let ox: Double, oy: Double
                if gi < origins.count { ox = origins[gi].x; oy = origins[gi].y } else { ox = Double(x) / K; oy = snap(H - Double(y) / K) }
                guard gs.textRender != 3, let font = prepared.fonts[f], font.draws(Int(code)) else { continue }
                if let t = gs.textFill {
                    var on = DarkSurfaces.Ink.onGround
                    if let surfaces, !surfaces.areas.isEmpty {
                        on = surfaces.ink(lightness: lightness(gs.fillComponents), at: CGPoint(x: ox, y: oy).applying(ctx.ctm))
                    }
                    if !inText || on != textInk {
                        switch on {
                        case .onGround: ctx.setFillColor(t)
                        case .inverted: ctx.setFillColor(gs.fill)
                        case .kept: ctx.setFillColor(alpha(kept(gs.fillComponents), gs.fillAlpha))
                        }
                        inText = true
                        textInk = on
                    }
                }
                if let t3 = font.type3?[Int(code)], let mask = t3.mask {
                    // Type 3 (writet3): the glyph procedure's `w 0 0 h llx lly cm`
                    // image mask, through the FontMatrix and the text matrix.
                    ctx.saveGState()
                    ctx.concatenate(CGAffineTransform(a: glyphMatrix.a, b: glyphMatrix.b, c: glyphMatrix.c, d: glyphMatrix.d,
                                                      tx: ox, ty: oy))
                    ctx.concatenate(font.fontTransform)
                    // Core Graphics smooths a Type 3 glyph's mask as .medium does
                    // (measured on the PK documents: .none/.low/.default differ).
                    ctx.interpolationQuality = .medium
                    ctx.draw(mask, in: t3.rect)
                    ctx.restoreGState()
                    lastFont = nil
                    continue
                }
                guard let cgFont = font.cgFont else { continue }
                let g = font.glyph(Int(code))
                var tm = font.fontTransform.concatenating(glyphMatrix)
                if offWhole, font.glyphIdCount > 0 { tm = DL3RenderFont.pdfTextUnit.concatenating(tm) }
                tm.tx = ox
                tm.ty = oy
                if !cull.isEmpty, !cull.contains(where: { ink.meets($0, font: font, matrix: tm) }) { continue }
                if let tile {
                    guard ink.meets(tile.visible, font: font, matrix: tm) else { continue }
                    tm.tx = tileCoordinate(tm.tx, scale: tile.scale)
                    tm.ty = tileCoordinate(tm.ty, scale: tile.scale)
                }
                if lastFont !== font { ctx.setFont(cgFont); ctx.setFontSize(1); lastFont = font }
                ctx.textMatrix = tm
                ctx.showGlyphs([g], at: [.zero])
            case .rule(let kind, let x, let y, let w, let h):
                if inText { ctx.setFillColor(gs.fill); inText = false }
                let ri = ruleIndex
                ruleIndex += 1
                if ri < ruleGeometry.count {
                    // As the PDF draws it: the CTM's translation, then `re f`, or `m l S`.
                    let g = ruleGeometry[ri]
                    if let tile, kind == .fill { // (a tile by translation has only filled rules)
                        // The page's edges: `re`'s corners through the CTM's translation.
                        let s = tile.scale
                        func edge(_ t: Double, _ v: Double) -> Double { Double(Float(s * v + s * t)) / s }
                        fillArea(CGRect(x: g[0] + g[2], y: g[1] + g[3], width: g[4], height: g[5])) {
                            tileRule(left: edge(g[0], g[2]), right: edge(g[0], g[2] + g[4]),
                                     top: edge(g[1], g[3] + g[5]), bottom: edge(g[1], g[3]), tile: tile, in: ctx)
                        }
                        continue
                    }
                    ctx.saveGState()
                    ctx.concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: 1, tx: g[0], ty: g[1]))
                    ctx.beginPath()
                    if kind == .fill {
                        let rect = CGRect(x: g[2], y: g[3], width: g[4], height: g[5])
                        fillArea(rect) { ctx.addRect(rect); ctx.fillPath() }
                    } else {
                        ctx.setLineWidth(g[6]); ctx.setLineCap(.butt)
                        ctx.move(to: CGPoint(x: g[2], y: g[3])); ctx.addLine(to: CGPoint(x: g[4], y: g[5]))
                        ctx.strokePath()
                    }
                    ctx.restoreGState()
                    continue
                }
                let left = snap(Double(x) / K), top = snap(H - Double(y) / K)
                // In Double: `x + w` overflows Int32 for a rule at the edge of the range.
                let right = snap((Double(x) + Double(w)) / K), bottom = snap(H - (Double(y) + Double(h)) / K)
                if let tile, kind == .fill { // (a tile by translation has only filled rules)
                    fillArea(CGRect(x: left, y: bottom, width: right - left, height: top - bottom)) {
                        tileRule(left: left, right: right, top: top, bottom: bottom, tile: tile, in: ctx)
                    }
                    continue
                }
                switch kind {
                case .fill:
                    let rect = CGRect(x: left, y: bottom, width: right - left, height: top - bottom)
                    ctx.beginPath()
                    fillArea(rect) { ctx.addRect(rect); ctx.fillPath() }
                case .strokeH:
                    let mid = (top + bottom) / 2
                    ctx.saveGState()
                    ctx.setLineWidth(top - bottom); ctx.setLineCap(.butt)
                    ctx.beginPath(); ctx.move(to: CGPoint(x: left, y: mid)); ctx.addLine(to: CGPoint(x: right, y: mid))
                    ctx.strokePath()
                    ctx.restoreGState()
                case .strokeV:
                    let mid = (left + right) / 2
                    ctx.saveGState()
                    ctx.setLineWidth(right - left); ctx.setLineCap(.butt)
                    ctx.beginPath(); ctx.move(to: CGPoint(x: mid, y: bottom)); ctx.addLine(to: CGPoint(x: mid, y: top))
                    ctx.strokePath()
                    ctx.restoreGState()
                }
            case .path(let n):
                if inText { ctx.setFillColor(gs.fill); inText = false }
                let p = page.paths[Int(n)]
                if let pat = gs.fillPattern, p.paint & (DL3Path.Paint.fill | DL3Path.Paint.fillEvenOdd) != 0 {
                    patternFill(p, pattern: pat, page: page, base: base, alpha: gs.fillAlpha, in: ctx)
                    if p.paint & DL3Path.Paint.stroke != 0 {
                        var s = p
                        s.paint = DL3Path.Paint.stroke
                        if let pen = s.stroke, pen.width == 0 {
                            hairline(s, page: page, components: gs.strokeComponents, appearance: appearance, in: ctx)
                        } else {
                            paint(s, page: page, in: ctx)
                        }
                    }
                    continue
                }
                /// `q`'s paint, its fill an area (dark appearance only: the
                /// box is not worked out in the light one).
                func paintPath(_ q: DL3Path) {
                    guard surfaces != nil, q.paint & (DL3Path.Paint.fill | DL3Path.Paint.fillEvenOdd) != 0 else { return paint(q, page: page, in: ctx) }
                    let box = cgPath(q.segs).boundingBoxOfPath
                    guard !box.isNull else { return paint(q, page: page, in: ctx) }
                    fillArea(box.applying(affine(page.matrix(q.matrix)))) { paint(q, page: page, in: ctx) }
                }
                if let pen = p.stroke, pen.width == 0, p.paint & DL3Path.Paint.stroke != 0 {
                    // A PDF's `0 w`: the thinnest line the device draws, which a
                    // context's line width of 0 does not draw at all.
                    var f = p
                    f.paint &= ~DL3Path.Paint.stroke
                    paintPath(f)
                    hairline(p, page: page, components: gs.strokeComponents, appearance: appearance, in: ctx)
                    continue
                }
                paintPath(p)
            case .clip(let n):
                let p = page.paths[Int(n)]
                var t = affine(page.matrix(p.matrix))
                guard let cg = cgPath(p.segs).copy(using: &t) else { continue }
                ctx.beginPath()
                ctx.addPath(cg)
                ctx.clip(using: p.paint & DL3Path.Paint.clipEvenOdd != 0 ? .evenOdd : .winding)
            case .image(let id, let m):
                guard let img = prepared.images[id] else { continue }
                ctx.saveGState()
                ctx.concatenate(affine(page.matrix(m)))
                // Every tile walks the whole page: an image outside this
                // tile is skipped (a PDF one would cost its document's draw).
                switch img.payload {
                case .raster: if Self.outsideClip(CGRect(x: 0, y: 0, width: 1, height: 1), in: ctx) { ctx.restoreGState(); continue }
                case .pdf(_, let box, let matrix): if Self.outsideClip(box.applying(matrix), in: ctx) { ctx.restoreGState(); continue }
                case .image: if Self.outsideClip(CGRect(x: 0, y: 0, width: 1, height: 1), in: ctx) { ctx.restoreGState(); continue }
                }
                // An included PDF page drawn in a colour, mode or pen other
                // than a new page's (IMAGE_STATE), or, without a /Group,
                // under an alpha: the PDF's form inherits them, so the page
                // is drawn from a copy whose content sets them first
                // (`DL3PageIsland`).
                var island: DL3ShadingPage?
                if case .pdf(let pdfPage, _, _) = img.payload {
                    let prefix = page.flags & DL3Page.flagImageState == 0 ? ""
                        : DL3PageIsland.prefix(fill: gs.fillComponents, stroke: gs.strokeComponents, textRender: gs.textRender, line: gs.imagePen)
                    let alphas = img.group || (gs.fillAlpha == 1 && gs.strokeAlpha == 1) ? nil
                        : (fill: Double(gs.fillAlpha), stroke: Double(gs.strokeAlpha))
                    if let form = img.form {
                        // drawn from the space its patterns start in, which
                        // the copy's content places it in
                        let place: CGAffineTransform
                        if patternBase == nil {
                            place = affine(page.matrix(m))
                            ctx.restoreGState()
                            ctx.saveGState()
                        } else {
                            place = ctx.ctm.concatenating(base.inverted())
                            ctx.concatenate(place.inverted())
                        }
                        island = form.placed(place, prefix: prefix, alphas: alphas, page: pageSize)
                    } else if !prefix.isEmpty || alphas != nil {
                        island = DL3PageIsland.page(pdfPage, key: img.key, prefix: prefix, alphas: alphas)
                    }
                }
                defer { withExtendedLifetime(island) {} }
                // An image under a constant alpha: Core Graphics paints the
                // PDF's XObject as a transparency group at that alpha (an
                // included PDF page and an indexed PNG come out otherwise);
                // a form without a /Group, each of its objects.
                let layered = gs.fillAlpha != 1 && (img.group || island == nil)
                if layered { ctx.setAlpha(min(max(gs.fillAlpha, 0), 1)); ctx.beginTransparencyLayer(auxiliaryInfo: nil) }
                switch img.payload {
                case .image(let pdfPage):
                    // The XObject in the unit square, as the PDF's `cm` then `Do`.
                    DL3Renderer.drawPDFPage(pdfPage, in: ctx)
                case .raster(let cgImage):
                    ctx.interpolationQuality = img.interpolation // what Core Graphics uses for this PDF image (see `interpolation`)
                    // Core Graphics draws a PDF's image XObject whose device
                    // transform is axis-aligned (0/90/180/270°) without edge
                    // antialiasing: an edge pixel the image only partly covers
                    // is all image, not a blend with the page (measured: 0 px
                    // apart that way at 1–4.25 px/pt, ~1,500 edge pixels apart
                    // antialiased at the pane's 2.86 px/pt; lane BEAMER-V3).
                    // A rotated image keeps its antialiased edges, as there.
                    // A 1-bit image keeps them (measured; see `interpolation`).
                    if Self.axisAligned(ctx.ctm), img.interpolation != .high { ctx.setShouldAntialias(false) }
                    ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: 1, height: 1))
                case .pdf where img.form != nil:
                    if let island { DL3Renderer.drawPDFPage(island.page, in: ctx) }
                case .pdf(let original, let box, let matrix):
                    let pdfPage = island?.page ?? original
                    // pdfTeX includes a PDF page as a Form XObject: its space
                    // is the page's own coordinates (bp), its /BBox the
                    // selected page box there, its /Matrix the rotation (if
                    // any), and its `cm` (this item's matrix) already carries
                    // the scaled −origin. So: the form matrix, the clip to
                    // the box, then the page's content stream as it is
                    // (`drawPDFPage` neither rotates nor clips).
                    ctx.concatenate(matrix)
                    if !img.group {
                        ctx.clip(to: box)
                        DL3Renderer.drawPDFPage(pdfPage, in: ctx)
                    } else {
                        // A form with a /Group (LaTeX's pdftex.def gives
                        // every included page `/Group <</S/Transparency/K
                        // false/I false>>`) Core Graphics paints through a
                        // transparency layer, the /BBox clip inside it:
                        // drawn straight, edge pixels were 1 level off
                        // (pv-pdf-inclusion p1–p8); clipped before the
                        // layer, the ink the box cuts was (p5, a crop box
                        // inside the media box). The layer is the box's
                        // size, not the whole page's (measured: the same
                        // pixels; run 43750699156).
                        ctx.beginTransparencyLayer(in: box, auxiliaryInfo: nil)
                        ctx.clip(to: box)
                        DL3Renderer.drawPDFPage(pdfPage, in: ctx)
                        ctx.endTransparencyLayer()
                    }
                }
                if layered { ctx.endTransparencyLayer() }
                ctx.restoreGState()
                lastFont = nil
            case .form(let id, let m):
                guard depth < 16, let form = forms[id] else { continue }
                ctx.saveGState()
                ctx.concatenate(affine(page.matrix(m)))
                let b = form.page.box
                // A transparency group (§4.9): its content starts from alphas 1
                // and is composited, and the result painted with the fill alpha
                // (and under the soft mask) where it is drawn, as Core Graphics
                // paints a group XObject: a transparency layer, begun before the
                // box clip as for an included PDF's group (§5.2).
                let group = form.page.group
                if group { ctx.setAlpha(min(max(gs.fillAlpha, 0), 1)); ctx.beginTransparencyLayer(auxiliaryInfo: nil) }
                ctx.clip(to: CGRect(x: b[0], y: b[1], width: b[2] - b[0], height: b[3] - b[1]))
                // A form starts from the graphics state where it is drawn (PDF `Do`),
                // but its items set their own colours; mirror the current ones.
                let alphas: (fill: CGFloat, stroke: CGFloat) = group ? (1, 1) : (gs.fillAlpha, gs.strokeAlpha)
                ctx.setFillColor(alpha(gs.fill.copy(alpha: 1) ?? gs.fill, alphas.fill))
                ctx.setStrokeColor(alpha(gs.stroke.copy(alpha: 1) ?? gs.stroke, alphas.stroke)); inText = false
                // (a FORM inherits the colours and the mode, not the line state)
                var formState = gs
                formState.imagePen = nil
                drawStream(form, forms: forms, in: ctx, depth: depth + 1, appearance: appearance,
                           inherited: form.page.inherits ? formState : nil, pageSize: pageSize, alphas: alphas, surfaces: surfaces,
                           patternBase: group ? base : nil)
                if group { ctx.endTransparencyLayer() }
                ctx.restoreGState()
                lastFont = nil
                ctx.setFillColor(gs.fill); ctx.setStrokeColor(gs.stroke); inText = false
            case .save:
                stack.append(gs)
                ctx.saveGState()
            case .restore:
                if let s = stack.popLast() { gs = s }
                ctx.restoreGState()
                lastFont = nil
                ctx.setFillColor(gs.fill); ctx.setStrokeColor(gs.stroke); inText = false
                ctx.setTextDrawingMode(mode(gs.textRender))
            case .fillColor(let c):
                gs.fillPattern = nil
                gs.fill = alpha(color(c, appearance), gs.fillAlpha); ctx.setFillColor(gs.fill); inText = false
                gs.fillComponents = c
                if appearance == .dark { gs.textFill = alpha(color(c, appearance, text: true), gs.fillAlpha) }
            case .strokeColor(let c):
                gs.stroke = alpha(color(c, appearance), gs.strokeAlpha); ctx.setStrokeColor(gs.stroke); gs.strokeComponents = c
            case .fillAlpha(let a):
                gs.fillAlpha = a
                gs.fill = alpha(gs.fill.copy(alpha: 1) ?? gs.fill, a); ctx.setFillColor(gs.fill); inText = false
                if let t = gs.textFill { gs.textFill = alpha(t.copy(alpha: 1) ?? t, a) }
            case .strokeAlpha(let a):
                gs.strokeAlpha = a
                gs.stroke = alpha(gs.stroke.copy(alpha: 1) ?? gs.stroke, a); ctx.setStrokeColor(gs.stroke)
            case .lineState(let pen):
                // Glyphs drawn in mode 1 or 2 are stroked with the context's
                // pen, in user space: the stream's (graphics state, so
                // RESTORE gives the one before back).
                setPen(pen, in: ctx)
            case .imageLineState(let pen):
                gs.imagePen = pen
            case .fillPattern(let dict, let content, let c):
                // An uncoloured pattern's colour as a fill colour would be
                // drawn (the dark appearance maps it alike).
                let comps = c.isEmpty ? [] : Array((color(c, appearance).components ?? []).dropLast())
                gs.fillPattern = (dict, content, comps)
            case .softMask(let id, let m):
                guard depth < 16, let form = forms[id] else { continue }
                softMask(form, matrix: affine(page.matrix(m)), forms: forms, depth: depth, pageSize: pageSize, in: ctx)
            case .matrix(let n):
                let m = page.matrix(n)
                glyphMatrix = CGAffineTransform(a: m.a, b: m.b, c: m.c, d: m.d, tx: 0, ty: 0)
                offWhole = DL3RenderFont.isAdjustedSize(glyphMatrix.concatenating(ctx.ctm))
            case .span, .unsupported:
                break
            case .textRender(let m):
                gs.textRender = m
                ctx.setTextDrawingMode(mode(m))
            case .shading(let m, let dict):
                // §4.8: the PDF's `sh`, drawn by Core Graphics' own PDF
                // shading code from a one-page PDF of `/Sh sh`.
                guard let sh = shadingPage(dict) else { continue }
                ctx.saveGState()
                if gs.fillAlpha != 1 { ctx.setAlpha(min(max(gs.fillAlpha, 0), 1)) }
                ctx.concatenate(affine(page.matrix(m)))
                _ = drawPDFPage(sh.page, in: ctx)
                ctx.restoreGState()
                lastFont = nil
                ctx.setFillColor(gs.fill); ctx.setStrokeColor(gs.stroke); inText = false
            }
        }
    }

    /// SOFT_MASK (§4.10): Core Graphics paints a PDF's luminosity soft mask
    /// as the group drawn in device space on black, in DeviceGray, its box
    /// clipped without antialiasing (what it draws inside is antialiased as
    /// anywhere), the samples then the alpha of what is painted. Of the box,
    /// it keeps no more than the page's width and height, in the group's
    /// units, from the box's lower left corner: a group wider than the page
    /// placed left of it (beamer's headline shadows) masks nothing past the
    /// page's width from its left edge (measured against Core Graphics'
    /// rendering of pgf's fadings and of synthetic masks at several CTMs).
    /// Here that mask is a clip of the context (graphics state: RESTORE
    /// ends it).
    static func softMask(_ form: DL3PreparedPage, matrix: CGAffineTransform, forms: [UInt32: DL3PreparedPage], depth: Int,
                         pageSize: CGSize, in ctx: CGContext) {
        let dev = ctx.ctm
        let (w, h) = (ctx.width, ctx.height)
        guard w > 0, h > 0, let g = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
                                              space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return }
        g.setFillColor(gray: 0, alpha: 1)
        g.fill(CGRect(x: 0, y: 0, width: w, height: h))
        g.concatenate(dev)
        g.concatenate(matrix)
        g.setShouldAntialias(false)
        let b = form.page.box
        g.clip(to: CGRect(x: b[0], y: b[1], width: min(b[2] - b[0], pageSize.width), height: min(b[3] - b[1], pageSize.height)))
        g.setShouldAntialias(true)
        drawStream(form, forms: forms, in: g, depth: depth + 1, appearance: .light, pageSize: pageSize)
        guard let mask = g.makeImage() else { return }
        ctx.concatenate(dev.inverted())
        ctx.clip(to: CGRect(x: 0, y: 0, width: w, height: h), mask: mask)
        ctx.concatenate(dev)
    }

    /// The one-page PDFs SHADING items are drawn from, by dictionary.
    private static let shadingPages: NSCache<DL3PageKey, DL3ShadingPage> = DL3ShadingPage.cache()
    private static let patternPages: NSCache<DL3PageKey, DL3ShadingPage> = DL3ShadingPage.cache()

    /// FILL_PATTERN (§4.11): fills `p` with `pattern` as Core Graphics fills
    /// the PDF's path, by drawing a one-page PDF of the fill (`q … cm <path>
    /// f Q` in the pattern's colour space) with the stream's default space
    /// `base` as the page's: Core Graphics' own pattern code tiles the cell
    /// there, at the phase and resolution it does for the PDF. The clip of
    /// the context stays.
    static func patternFill(_ p: DL3Path, pattern: (dict: [UInt8], content: [UInt8], color: [CGFloat]), page: DL3Page,
                            base: CGAffineTransform, alpha: CGFloat, in ctx: CGContext) {
        // The path's matrix in the default space: where the stream's own
        // space is not that (never, for a writer's items), relative to it.
        let here = ctx.ctm
        var m = affine(page.matrix(p.matrix))
        if here != base { m = m.concatenating(here).concatenating(base.inverted()) }
        // A constant alpha as the PDF sets it, an ExtGState's `/ca` (on the
        // context instead, the pattern's edges came out 2 levels off).
        let a = min(max(alpha, 0), 1)
        var c = a != 1 ? "q /A0 gs " : "q "
        if !pattern.color.isEmpty { c += "/CS0 cs " + pattern.color.map { num(Double($0)) }.joined(separator: " ") + " " }
        else { c += "/Pattern cs " }
        c += "/P0 scn " + [m.a, m.b, m.c, m.d, m.tx, m.ty].map { num(Double($0)) }.joined(separator: " ") + " cm\n"
        for s in p.segs {
            switch s {
            case .move(let x, let y): c += "\(num(x)) \(num(y)) m\n"
            case .line(let x, let y): c += "\(num(x)) \(num(y)) l\n"
            case .curve(let a, let b, let d, let e, let f, let g):
                c += [a, b, d, e, f, g].map(num).joined(separator: " ") + " c\n"
            case .close: c += "h\n"
            }
        }
        c += p.paint & DL3Path.Paint.fillEvenOdd != 0 ? "f* Q" : "f Q"
        let space = ["", "/DeviceGray", "", "/DeviceRGB", "/DeviceCMYK"][pattern.color.count]
        guard let island = patternPage(pattern.dict, cell: pattern.content, space: space, alpha: a, content: Data(c.utf8))
        else { return }
        ctx.saveGState()
        if here != base { ctx.concatenate(base.concatenating(here.inverted())) }
        _ = drawPDFPage(island.page, in: ctx)
        ctx.restoreGState()
    }

    /// A number as a PDF content stream writes it (no exponent).
    static func num(_ v: Double) -> String {
        guard v.isFinite, abs(v) >= 1e-12 else { return "0" }
        var s = String(format: "%.12f", v)
        while s.hasSuffix("0") { s.removeLast() }
        if s.hasSuffix(".") { s.removeLast() }
        return s == "-0" ? "0" : s
    }

    /// The one-page PDF of a pattern fill (`patternFill`): `content` with
    /// the pattern (`dict`, the stream's dictionary without its `/Length`,
    /// and `cell`) as `/P0`, `[/Pattern <space>]` as `/CS0` and an
    /// ExtGState of `/ca alpha` as `/A0`. A shading pattern's `dict` (`<<
    /// /PatternType 2 … /Shading 6 0 R >>`) is object 5 as it is, and
    /// `cell` its shading, object 6 (§4.11).
    static func patternPage(_ dict: [UInt8], cell: [UInt8], space: String, alpha: CGFloat, content: Data) -> DL3ShadingPage? {
        guard dict.count >= 2, dict[0] == UInt8(ascii: "<"), dict[1] == UInt8(ascii: "<") else { return nil }
        var keyData = Data(dict)
        keyData += Data([0]) + Data(cell) + Data([0]) + Data("\(space) \(Double(alpha))".utf8) + Data([0]) + content
        let key = DL3PageKey(keyData)
        if let p = patternPages.object(forKey: key) { return p }
        let cs = space.isEmpty ? "" : " /ColorSpace << /CS0 [/Pattern \(space)] >>"
        let gs = alpha == 1 ? "" : " /ExtGState << /A0 << /ca \(num(Double(alpha))) >> >>"
        let resources = Data("<< /Pattern << /P0 5 0 R >>\(cs)\(gs) >>".utf8)
        let objects: [Data]
        if dict.starts(with: Array("<< /PatternType 2 ".utf8)) {
            objects = [Data(dict), Data(cell)]
        } else {
            objects = [Data("<< /Length \(cell.count)".utf8) + Data(dict[2...]) + Data("\nstream\n".utf8) + Data(cell)
                + Data("\nendstream".utf8)]
        }
        guard let held = islandPDF(resources: resources, content: content, objects: objects) else { return nil }
        patternPages.setObject(held, forKey: key, cost: held.bytes)
        return held
    }

    /// A one-page PDF of `content` with `resources`, objects 5… being
    /// `objects`, opened with `openPDF` (so `drawPDFPage` draws it from this
    /// thread's own document); its MediaBox covers any page.
    static func islandPDF(resources: Data, content: Data, objects: [Data]) -> DL3ShadingPage? {
        var out = Data("%PDF-1.4\n".utf8)
        var offsets: [Int] = []
        func object(_ body: Data) {
            offsets.append(out.count)
            out += Data("\(offsets.count) 0 obj\n".utf8) + body + Data("\nendobj\n".utf8)
        }
        object(Data("<< /Type /Catalog /Pages 2 0 R >>".utf8))
        object(Data("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".utf8))
        object(Data("<< /Type /Page /Parent 2 0 R /MediaBox [-32000 -32000 32000 32000] /Resources ".utf8) + resources
               + Data(" /Contents 4 0 R >>".utf8))
        object(Data("<< /Length \(content.count) >>\nstream\n".utf8) + content + Data("\nendstream".utf8))
        for o in objects { object(o) }
        let xref = out.count
        var tail = "xref\n0 \(offsets.count + 1)\n0000000000 65535 f \n"
        for o in offsets { tail += String(format: "%010d 00000 n \n", o) }
        tail += "trailer\n<< /Size \(offsets.count + 1) /Root 1 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
        out += Data(tail.utf8)
        guard let doc = openPDF(data: out), let p = Self.page(of: doc, at: 1) else { return nil }
        return DL3ShadingPage(doc, p, bytes: out.count)
    }

    /// A one-page PDF whose content is `/Sh sh` and whose resources hold
    /// `dict` as `/Sh` (§4.8), opened with `openPDF` (so `drawPDFPage` draws
    /// it from this thread's own document). Its MediaBox is the largest PDF
    /// readers take: the shading paints the clip the page is drawn into.
    private static let hairlinePages: NSCache<DL3PageKey, DL3ShadingPage> = DL3ShadingPage.cache()

    /// Strokes `p`, whose pen has width 0 (a PDF's `0 w`, PDF 8.4.3.2: the
    /// thinnest line the device can render), as Core Graphics strokes it in
    /// the PDF: a one-page PDF of the stroke (`q <colour> <matrix> cm <pen>
    /// 0 w <path> S Q`) drawn in the stream's current space, its colour the
    /// stream's DeviceGray, DeviceRGB or DeviceCMYK one. In the dark
    /// appearance (colours remapped), a stroke one device pixel wide.
    static func hairline(_ p: DL3Path, page: DL3Page, components c: [Double], appearance: DL3Appearance, in ctx: CGContext) {
        guard let pen = p.stroke else { return }
        let m = affine(page.matrix(p.matrix))
        if appearance != .light || ![1, 3, 4].contains(c.count) {
            let t = m.concatenating(ctx.ctm)
            let det = abs(t.a * t.d - t.b * t.c)
            guard det > 0 else { return }
            var q = p
            q.paint = DL3Path.Paint.stroke
            q.stroke?.width = 1 / det.squareRoot()
            paint(q, page: page, in: ctx)
            return
        }
        func n(_ v: Double) -> String { num(v) }
        var s = "q " + c.map(n).joined(separator: " ") + [" ", " G ", "", " RG ", " K "][c.count]
        s += [m.a, m.b, m.c, m.d, m.tx, m.ty].map { n(Double($0)) }.joined(separator: " ") + " cm "
        s += "[" + pen.dash.map(n).joined(separator: " ") + "] \(n(pen.phase)) d \(pen.cap) J \(pen.join) j \(n(pen.miter)) M 0 w\n"
        for g in p.segs {
            switch g {
            case .move(let x, let y): s += "\(n(x)) \(n(y)) m\n"
            case .line(let x, let y): s += "\(n(x)) \(n(y)) l\n"
            case .curve(let a, let b, let d, let e, let f, let h): s += [a, b, d, e, f, h].map(n).joined(separator: " ") + " c\n"
            case .close: s += "h\n"
            }
        }
        s += "S Q"
        let content = Data(s.utf8)
        let key = DL3PageKey(content)
        let island: DL3ShadingPage
        if let held = hairlinePages.object(forKey: key) { island = held } else {
            var out = Data("%PDF-1.4\n".utf8)
            var offsets: [Int] = []
            func object(_ body: Data) {
                offsets.append(out.count)
                out += Data("\(offsets.count) 0 obj\n".utf8) + body + Data("\nendobj\n".utf8)
            }
            object(Data("<< /Type /Catalog /Pages 2 0 R >>".utf8))
            object(Data("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".utf8))
            object(Data("<< /Type /Page /Parent 2 0 R /MediaBox [-32000 -32000 32000 32000] /Resources << >> /Contents 4 0 R >>".utf8))
            object(Data("<< /Length \(content.count) >>\nstream\n".utf8) + content + Data("\nendstream".utf8))
            let xref = out.count
            var tail = "xref\n0 \(offsets.count + 1)\n0000000000 65535 f \n"
            for o in offsets { tail += String(format: "%010d 00000 n \n", o) }
            tail += "trailer\n<< /Size \(offsets.count + 1) /Root 1 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
            out += Data(tail.utf8)
            guard let doc = openPDF(data: out), let pg = Self.page(of: doc, at: 1) else { return }
            island = DL3ShadingPage(doc, pg, bytes: out.count)
            hairlinePages.setObject(island, forKey: key, cost: island.bytes)
        }
        _ = drawPDFPage(island.page, in: ctx)
    }

    static func shadingPage(_ dict: [UInt8]) -> DL3ShadingPage? {
        let key = DL3PageKey(Data(dict))
        if let p = shadingPages.object(forKey: key) { return p }
        var out = Data("%PDF-1.4\n".utf8)
        var offsets: [Int] = []
        func object(_ body: Data) {
            offsets.append(out.count)
            out += Data("\(offsets.count) 0 obj\n".utf8) + body + Data("\nendobj\n".utf8)
        }
        let content = Data("/Sh sh".utf8)
        object(Data("<< /Type /Catalog /Pages 2 0 R >>".utf8))
        object(Data("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".utf8))
        object(Data("<< /Type /Page /Parent 2 0 R /MediaBox [-32000 -32000 32000 32000] /Resources << /Shading << /Sh ".utf8)
               + Data(dict) + Data(" >> >> /Contents 4 0 R >>".utf8))
        object(Data("<< /Length \(content.count) >>\nstream\n".utf8) + content + Data("\nendstream".utf8))
        let xref = out.count
        var tail = "xref\n0 \(offsets.count + 1)\n0000000000 65535 f \n"
        for o in offsets { tail += String(format: "%010d 00000 n \n", o) }
        tail += "trailer\n<< /Size \(offsets.count + 1) /Root 1 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
        out += Data(tail.utf8)
        guard let doc = openPDF(data: out), let p = Self.page(of: doc, at: 1) else { return nil }
        let held = DL3ShadingPage(doc, p, bytes: out.count)
        shadingPages.setObject(held, forKey: key, cost: held.bytes)
        return held
    }

    /// Draws a PDF page (a fallback page, an included PDF image) from this
    /// thread's own copy of its document when the document was opened with
    /// `openPDF` (every document the app draws from), else from the page as
    /// given. Core Graphics draws one `CGPDFDocument`'s pages wrongly when
    /// two threads use it at once: shadings (beamer's balls, headlines and
    /// frame titles) came out up to 75 levels off, at random, and the pane
    /// draws fallback pages on a concurrent raster queue, the tile queue and
    /// `concurrentPerform` tile batches at the same time (lane BEAMER-V3). A
    /// lock around the draw was not enough (3 of ~52 test runs still failed:
    /// the page lookup and box reads of the shared document stayed
    /// concurrent). Each page drawn from its own document is exact, so each
    /// thread opens its own document from the same bytes, once, and keeps the
    /// last ones it drew (`PDFThreadDocuments`).
    ///
    /// A CGPDFPage does not keep its document: the session lets go of the
    /// fallback document when a DONE replaces it, while a raster job may
    /// still hold its pages (`page.document` is then nil). A page taken with
    /// `page(of:at:)` carries the bytes too, so such a page is still drawn
    /// from this thread's own document, never from the shared page;
    /// a page whose own document cannot be opened is not drawn. A page not
    /// opened with `openPDF` is drawn as given (its caller draws it from one
    /// thread). Returns whether the page was drawn.
    ///
    /// Take an `openPDF` document's pages with `page(of:at:)`, never
    /// `CGPDFDocument.page(at:)`: a page without the bytes is drawn only
    /// while its document lives (a debug build asserts on one).
    @discardableResult
    public static func drawPDFPage(_ page: CGPDFPage, in ctx: CGContext) -> Bool {
        assert(!takenWithoutBytes(page), "a page of an openPDF document taken with CGPDFDocument.page(at:): take it with DL3Renderer.page(of:at:)")
        guard let bytes = DL3PDFBytes.of(page) ?? page.document.flatMap(DL3PDFBytes.of) else {
            ctx.drawPDFPage(page)
            return true
        }
        // The bytes (and so this thread's document of them: `retire` drops it
        // when they go, from any thread) live until the draw is over, also
        // when they came from `page.document`, which nothing else may hold.
        // A CGPDFPage does not keep its document, so the document is held too.
        return withExtendedLifetime(bytes) {
            guard let doc = PDFThreadDocuments.current.document(for: bytes) else { return false }
            return withExtendedLifetime(doc) {
                guard let own = doc.page(at: page.pageNumber) else { return false }
                ctx.drawPDFPage(own)
                return true
            }
        }
    }

    /// Whether `page` is of an `openPDF` document but was taken without its
    /// bytes (`CGPDFDocument.page(at:)` rather than `page(of:at:)`).
    static func takenWithoutBytes(_ page: CGPDFPage) -> Bool {
        DL3PDFBytes.of(page) == nil && page.document.flatMap(DL3PDFBytes.of) != nil
    }

    /// Whether `rect` (user space) lies wholly outside what `ctx` can draw
    /// into: its clip, which in a bitmap context is at most the bitmap (a
    /// tile). Compared in device space, the clip grown by a pixel, so an
    /// image that could touch any pixel of the context is drawn.
    static func outsideClip(_ rect: CGRect, in ctx: CGContext) -> Bool {
        let clip = ctx.boundingBoxOfClipPath
        guard !clip.isNull, !clip.isInfinite, !rect.isNull, !rect.isInfinite else { return clip.isNull }
        let device = ctx.convertToDeviceSpace(clip).insetBy(dx: -1, dy: -1)
        return !ctx.convertToDeviceSpace(rect).intersects(device)
    }

    /// Opens a PDF for drawing: the file's bytes are read once (a later
    /// rewrite of the file does not change what is drawn) and kept with the
    /// document, so `drawPDFPage` can open a private copy per thread.
    public static func openPDF(_ url: URL) -> CGPDFDocument? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        return openPDF(data: data)
    }

    /// Whether `data` ends as a whole PDF from the engine does: `%%EOF`, then
    /// only ends of line (never the spaces a blanked end is made of). The
    /// host writes the compile's PDF in place: a cold run truncates it and
    /// writes it from the start, and a resident run blanks the old run's last
    /// 1,024 bytes (`BLANK_END` in the engine's system.rs) before it writes
    /// over the old bytes. `%%EOF` is the last thing a run writes, so bytes
    /// read while the next compile was writing do not end in it. Opened
    /// anyway, CGPDF repairs such a file from its objects and can draw a
    /// page that mixes two runs' objects (REVIEW-B on #1971): not a missing
    /// page, a wrong one.
    public static func endsWhole(_ data: Data) -> Bool {
        let eof = Array("%%EOF".utf8)
        var end = data.endIndex
        while end > data.startIndex, data[end - 1] == 0x0A || data[end - 1] == 0x0D { end -= 1 }
        guard end - data.startIndex >= eof.count else { return false }
        return data[(end - eof.count) ..< end].elementsEqual(eof)
    }

    public static func openPDF(data: Data) -> CGPDFDocument? {
        guard let provider = CGDataProvider(data: data as CFData), let doc = CGPDFDocument(provider) else { return nil }
        DL3PDFBytes.attach(DL3PDFBytes(data), to: doc)
        return doc
    }

    /// Page `k` (1-based) of `doc`, carrying the document's bytes when it
    /// was opened with `openPDF` (a page outlives its document's last
    /// reference: `drawPDFPage`). Only the pages taken get them: opening
    /// the compile's PDF at a DONE stays O(1) in its pages (it attached
    /// them to every page up front, on the main thread).
    public static func page(of doc: CGPDFDocument, at k: Int) -> CGPDFPage? {
        guard let p = doc.page(at: k) else { return nil }
        if let bytes = DL3PDFBytes.of(doc), DL3PDFBytes.of(p) == nil { DL3PDFBytes.attach(bytes, to: p) }
        return p
    }

    /// Whether `m` maps the unit square's edges onto device rows and columns
    /// (no rotation, or a quarter turn; flips included).
    static func axisAligned(_ m: CGAffineTransform) -> Bool { (m.b == 0 && m.c == 0) || (m.a == 0 && m.d == 0) }

    /// A page's `/Rotate` as a viewer applies it (PDF 32000-1 §7.7.3.3: the
    /// page turned clockwise for display): from the unturned page's space
    /// (bp, y up, its box's corner at the origin) to the shown page's, whose
    /// size is `width × height` turned. One transform for the display list
    /// and for every rendering of the PDF page (the parity reference, the
    /// fallback), so the two stay pixel-comparable.
    public static func turn(width w: Double, height h: Double, quarterTurns q: Int) -> CGAffineTransform {
        switch ((q % 4) + 4) % 4 {
        case 1: CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: 0, ty: w)
        case 2: CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: w, ty: h)
        case 3: CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: h, ty: 0)
        default: .identity
        }
    }

    /// `turn` in the preview's page coordinates (bp from the top-left
    /// corner, y down), which links, glyph cells and sources use: from the
    /// unturned page (`width × height`) to the shown one. The image, a
    /// click (its inverse) and a highlight all go through `turn`, so they
    /// cannot disagree.
    public static func shownTurn(width w: Double, height h: Double, quarterTurns q: Int) -> CGAffineTransform {
        let sideways = (((q % 4) + 4) % 4) % 2 == 1
        let upFromDown = CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: h)
        let downFromUp = CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: sideways ? w : h)
        return upFromDown.concatenating(turn(width: w, height: h, quarterTurns: q)).concatenating(downFromUp)
    }

    /// A PDF page's `/Rotate` in quarter turns clockwise.
    public static func quarterTurns(_ page: CGPDFPage) -> Int { ((Int(page.rotationAngle) / 90) % 4 + 4) % 4 }

    /// The size a PDF page is shown at: its media box, turned by `/Rotate`.
    public static func shownSize(_ page: CGPDFPage) -> CGSize {
        let box = page.getBoxRect(.mediaBox)
        return quarterTurns(page) % 2 == 0 ? box.size : CGSize(width: box.height, height: box.width)
    }

    /// Draws `page` as it is shown (turned by `/Rotate`) into `ctx`, whose
    /// user space is the shown page's (bp, y up).
    @discardableResult
    static func drawShown(_ page: CGPDFPage, in ctx: CGContext) -> Bool {
        let box = page.getBoxRect(.mediaBox)
        ctx.concatenate(turn(width: box.width, height: box.height, quarterTurns: quarterTurns(page)))
        ctx.translateBy(x: -box.minX, y: -box.minY)
        return drawPDFPage(page, in: ctx)
    }

    /// A position rounded to sp is within 7.6e-6 bp of the PDF's. pdfTeX
    /// writes positions with three decimals, so a value that close to the
    /// 0.001 grid is the PDF's exact number: restoring it keeps a glyph that
    /// sits exactly on a rasteriser's subpixel boundary on the PDF's side of
    /// it (measured: whole lines otherwise shift one subpixel step).
    @inline(__always) static func snap(_ v: Double) -> Double {
        let g = (v * 1000).rounded() / 1000
        return abs(g - v) < 8e-6 ? g : v
    }

    static func mode(_ m: UInt8) -> CGTextDrawingMode {
        switch m { case 1: .stroke; case 2: .fillStroke; case 3: .invisible; default: .fill }
    }

    static func cgPath(_ segs: [DL3Seg]) -> CGPath {
        let p = CGMutablePath()
        for s in segs {
            switch s {
            case .move(let x, let y): p.move(to: CGPoint(x: x, y: y))
            case .line(let x, let y): p.addLine(to: CGPoint(x: x, y: y))
            case .curve(let a, let b, let c, let d, let e, let f):
                p.addCurve(to: CGPoint(x: e, y: f), control1: CGPoint(x: a, y: b), control2: CGPoint(x: c, y: d))
            case .close: p.closeSubpath()
            }
        }
        return p
    }

    /// Sets `pen` (a LINE_STATE, §11.4) as the context's line state.
    static func setPen(_ s: DL3Stroke, in ctx: CGContext) {
        ctx.setLineWidth(s.width)
        ctx.setLineCap(s.cap == 1 ? .round : s.cap == 2 ? .square : .butt)
        ctx.setLineJoin(s.join == 1 ? .round : s.join == 2 ? .bevel : .miter)
        ctx.setMiterLimit(s.miter)
        ctx.setLineDash(phase: s.phase, lengths: s.dash.map { CGFloat($0) })
    }

    static func paint(_ p: DL3Path, page: DL3Page, in ctx: CGContext) {
        let fill = p.paint & (DL3Path.Paint.fill | DL3Path.Paint.fillEvenOdd) != 0
        let evenOdd = p.paint & DL3Path.Paint.fillEvenOdd != 0
        let stroke = p.paint & DL3Path.Paint.stroke != 0
        guard fill || stroke else { return }
        ctx.saveGState()
        ctx.concatenate(affine(page.matrix(p.matrix)))
        ctx.beginPath()
        ctx.addPath(cgPath(p.segs))
        if let s = p.stroke { setPen(s, in: ctx) }
        if fill && stroke { ctx.drawPath(using: evenOdd ? .eoFillStroke : .fillStroke) }
        else if fill { ctx.fillPath(using: evenOdd ? .evenOdd : .winding) }
        else { ctx.strokePath() }
        ctx.restoreGState()
    }

    /// A fresh sRGB bitmap context in PDF space (y up) for a page at
    /// `scale` pixels per point, filled white: the configuration the v2
    /// renderer's zero-tolerance parity was measured in.
    /// Pixel layouts: `.rgba` (premultiplied-last, what the parity tests
    /// compare) and `.screen` (BGRA premultiplied-first, little-endian 32-bit:
    /// Core Animation's native layout, so installing a bitmap as layer
    /// contents needs no conversion at commit). Same colour space and
    /// rasteriser, so the same pixels (checked by `FlashTeXPreviewV3Tests`).
    public enum Layout: Sendable { case rgba, screen
        var bitmapInfo: UInt32 {
            switch self {
            case .rgba: CGImageAlphaInfo.premultipliedLast.rawValue
            case .screen: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
            }
        }
    }

    /// `background`: the ground, over every pixel (the page's partial last
    /// column and row included), as `rasterizeToSurface` lays it.
    public static func bitmapContext(widthPt: Double, heightPt: Double, scale: Double, layout: Layout = .rgba,
                                     smoothFonts: Bool = false, background: CGColor = CGColor(gray: 1, alpha: 1)) -> CGContext? {
        // Checked in Double first: a non-finite or absurd box (a corrupt
        // page) sizes nothing instead of trapping in `Int(_:)`.
        guard let (w, h, _) = DL3PageRaster.checkedSize(widthPt: widthPt, heightPt: heightPt, scale: scale),
              let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                  bitmapInfo: layout.bitmapInfo) else { return nil }
        ctx.setFillColor(background)
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.scaleBy(x: scale, y: scale)
        ctx.setShouldAntialias(true)
        setFontSmoothing(smoothFonts, in: ctx)
        ctx.setAllowsFontSubpixelPositioning(true)
        ctx.setShouldSubpixelPositionFonts(true)
        return ctx
    }

    /// Settings > "Smooth fonts in preview". Off (the default) is the
    /// configuration zero-tolerance parity is measured in, and leaves the
    /// context exactly as before the setting existed. On draws glyphs with
    /// Core Graphics font smoothing, the way Preview.app draws the exported
    /// PDF; ligatures such as fi/ffi then differ from the parity reference.
    public static func setFontSmoothing(_ on: Bool, in ctx: CGContext) {
        if on { ctx.setAllowsFontSmoothing(true) } // without it, `setShouldSmoothFonts(true)` draws nothing different
        ctx.setShouldSmoothFonts(on)
    }

    /// One page's bitmap (off-main safe).
    public static func rasterize(_ prepared: DL3PreparedPage, forms: [UInt32: DL3PreparedPage] = [:], scale: Double, layout: Layout = .rgba,
                                 appearance: DL3Appearance = .light, smoothFonts: Bool = false) -> CGImage? {
        // The ground over every pixel: a dark page's partial last column and
        // row are dark too, as `rasterizeToSurface`'s (and its tiles').
        guard let ctx = bitmapContext(widthPt: prepared.widthPt, heightPt: prepared.heightPt, scale: scale, layout: layout,
                                      smoothFonts: smoothFonts, background: appearance.background) else { return nil }
        draw(prepared, forms: forms, in: ctx, appearance: appearance)
        return ctx.makeImage()
    }

    /// The page drawn straight into an IOSurface (BGRA, `.screen` layout,
    /// tagged sRGB): a layer shows it without the copy Core Animation makes
    /// of a CGImage at commit (measured 3.5 ms for a 1.4-megapixel page).
    /// Same context configuration, so the same pixels as `rasterize`.
    public static func rasterizeToSurface(_ prepared: DL3PreparedPage, forms: [UInt32: DL3PreparedPage] = [:], scale: Double,
                                          appearance: DL3Appearance = .light, smoothFonts: Bool = false) -> IOSurface? {
        surface(widthPt: prepared.widthPt, heightPt: prepared.heightPt, scale: scale, background: appearance.background,
                smoothFonts: smoothFonts) {
            draw(prepared, forms: forms, in: $0, appearance: appearance)
        }
    }

    /// A PDF page (the fallback for pages the display list cannot express).
    /// Dark: the light rendering through `darkPDF`, images included, as the
    /// PDF's pixels cannot be told apart from its ink.
    public static func rasterizeToSurface(pdfPage: CGPDFPage, scale: Double, appearance: DL3Appearance = .light,
                                          smoothFonts: Bool = false) -> IOSurface? {
        let box = shownSize(pdfPage)
        let s = surface(widthPt: box.width, heightPt: box.height, scale: scale, smoothFonts: smoothFonts) { ctx in
            DL3Renderer.drawShown(pdfPage, in: ctx)
        }
        guard appearance == .dark, let s else { return s }
        let ci = darkPDF(CIImage(ioSurface: s))
        let out = surface(widthPt: box.width, heightPt: box.height, scale: scale) { _ in }
        if let out {
            Self.ciContext.render(ci, to: out, bounds: CGRect(x: 0, y: 0, width: s.width, height: s.height),
                                  colorSpace: CGColorSpace(name: CGColorSpace.sRGB))
        }
        return out
    }

    static let ciContext = CIContext(options: [.workingColorSpace: CGColorSpace(name: CGColorSpace.sRGB)!])

    /// A PDF page's pixels in the dark appearance: every colour through
    /// `DL3Appearance.darken`, the mapping display-list pages draw their
    /// colours with, as a colour cube. White becomes the dark ground (0.16)
    /// and black ink light. It was an inversion with the hue turned back
    /// (#2709): white went to pure black and colours came out lighter than
    /// on display-list pages, so a beamer frame drawn from its PDF (a block)
    /// flashed black with a pale title bar between dark-grey frames.
    static func darkPDF(_ image: CIImage) -> CIImage {
        image.applyingFilter("CIColorCubeWithColorSpace", parameters: [
            "inputCubeDimension": darkCube.dimension,
            "inputCubeData": darkCube.data,
            "inputColorSpace": CGColorSpace(name: CGColorSpace.sRGB)!,
        ])
    }

    /// `darkPDF`'s cube: `DL3Appearance.darken` sampled on a 32³ grid (red
    /// fastest), opaque.
    static let darkCube: (dimension: Int, data: Data) = {
        let n = 32
        var values = [Float]()
        values.reserveCapacity(n * n * n * 4)
        for b in 0..<n {
            for g in 0..<n {
                for r in 0..<n {
                    let d = DL3Appearance.darken(r: Double(r) / Double(n - 1), g: Double(g) / Double(n - 1), b: Double(b) / Double(n - 1))
                    values += [Float(d.0), Float(d.1), Float(d.2), 1]
                }
            }
        }
        return (n, values.withUnsafeBufferPointer { Data(buffer: $0) })
    }()

    static func surface(widthPt: Double, heightPt: Double, scale: Double, background: CGColor = CGColor(gray: 1, alpha: 1),
                        smoothFonts: Bool = false, _ body: (CGContext) -> Void) -> IOSurface? {
        guard let (w, h, _) = DL3PageRaster.checkedSize(widthPt: widthPt, heightPt: heightPt, scale: scale), // as `bitmapContext`
              let s = IOSurface(properties: [.width: w, .height: h, .bytesPerElement: 4,
                                             .pixelFormat: 0x4247_5241 /* 'BGRA' */]) else { return nil }
        s.lock(options: [], seed: nil)
        defer { s.unlock(options: [], seed: nil) }
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        guard let ctx = CGContext(data: s.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: s.bytesPerRow,
                                  space: space, bitmapInfo: Layout.screen.bitmapInfo) else { return nil }
        ctx.setFillColor(background)
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.scaleBy(x: scale, y: scale)
        ctx.setShouldAntialias(true)
        setFontSmoothing(smoothFonts, in: ctx)
        ctx.setAllowsFontSubpixelPositioning(true)
        ctx.setShouldSubpixelPositionFonts(true)
        body(ctx)
        ctx.flush()
        if let plist = space.copyPropertyList() { IOSurfaceSetValue(s, kIOSurfaceColorSpace, plist) }
        return s
    }

    /// A surface's pixels as a CGImage (tests, evidence).
    public static func image(of s: IOSurface) -> CGImage? {
        s.lock(options: .readOnly, seed: nil)
        defer { s.unlock(options: .readOnly, seed: nil) }
        guard let ctx = CGContext(data: s.baseAddress, width: s.width, height: s.height, bitsPerComponent: 8, bytesPerRow: s.bytesPerRow,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: Layout.screen.bitmapInfo) else { return nil }
        return ctx.makeImage()
    }

    /// A page of a PDF rendered the same way (the fallback for INCOMPLETE
    /// pages, and the parity reference).
    public static func rasterize(pdfPage: CGPDFPage, scale: Double, layout: Layout = .rgba, smoothFonts: Bool = false) -> CGImage? {
        let box = shownSize(pdfPage)
        guard let ctx = bitmapContext(widthPt: box.width, heightPt: box.height, scale: scale, layout: layout,
                                      smoothFonts: smoothFonts) else { return nil }
        DL3Renderer.drawShown(pdfPage, in: ctx)
        return ctx.makeImage()
    }
}

/// A PDF's bytes, kept with the `CGPDFDocument` opened from them
/// (`DL3Renderer.openPDF`), so a thread can open its own document of the
/// same PDF. `id` is unique per opened PDF (never reused, unlike an address).
public final class DL3PDFBytes: @unchecked Sendable {
    public let data: Data
    public let id: UInt64
    private static let counter = NSLock()
    nonisolated(unsafe) private static var next: UInt64 = 0

    init(_ data: Data) {
        self.data = data
        Self.counter.lock(); Self.next &+= 1; id = Self.next; Self.counter.unlock()
    }

    /// The PDF is no longer held (its document and pages are gone: a DONE
    /// replaced the fallback PDF, an image left the cache): every thread's
    /// own document of it goes too, rather than staying until 16 others
    /// push it out of an idle worker thread's cache.
    deinit { PDFThreadDocuments.retire(id) }

    nonisolated(unsafe) private static var key: UInt8 = 0
    static func attach(_ bytes: DL3PDFBytes, to doc: AnyObject) {
        withUnsafePointer(to: &key) { objc_setAssociatedObject(doc, $0, bytes, .OBJC_ASSOCIATION_RETAIN) }
    }
    static func of(_ doc: AnyObject) -> DL3PDFBytes? {
        withUnsafePointer(to: &key) { objc_getAssociatedObject(doc, $0) as? DL3PDFBytes }
    }
}

/// One thread's own documents of the PDFs it drew last, opened from the
/// shared bytes: at most `limit` documents and `byteLimit` bytes of PDF
/// (least recently used out; the newest always stays). Each thread has its
/// own (`Thread.threadDictionary`): a document is only ever drawn on its
/// thread. The lock is for `retire`, which drops a PDF no longer held from
/// every thread's cache (GCD keeps its worker threads, and their caches).
///
/// A tile draws every included PDF its rectangle meets, so the limit is
/// above the PDFs one page shows: with 4, a page of 5 or more PDFs (a
/// figure grid) opened each document again on every tile, 54-360 ms each.
final class PDFThreadDocuments {
    static let limit = 16
    static let byteLimit = 128 << 20
    let maxCount: Int, maxBytes: Int
    init(maxCount: Int = limit, maxBytes: Int = byteLimit) { self.maxCount = maxCount; self.maxBytes = maxBytes }
    private let lock = NSLock()
    private var entries: [(id: UInt64, doc: CGPDFDocument, bytes: Int)] = []
    /// Documents opened on this thread (tests).
    private(set) var opened = 0
    /// The documents kept and their PDFs' bytes (tests).
    var kept: (count: Int, bytes: Int) { lock.lock(); defer { lock.unlock() }; return (entries.count, entries.reduce(0) { $0 + $1.bytes }) }
    /// Whether a document of PDF `id` is kept (tests).
    func holds(_ id: UInt64) -> Bool { lock.lock(); defer { lock.unlock() }; return entries.contains { $0.id == id } }

    static var current: PDFThreadDocuments {
        let d = Thread.current.threadDictionary
        if let c = d["flashtex.dl3.pdf-documents"] as? PDFThreadDocuments { return c }
        let c = PDFThreadDocuments()
        d["flashtex.dl3.pdf-documents"] = c
        registryLock.lock()
        registry.removeAll { $0.cache == nil }
        registry.append(Weak(cache: c))
        registryLock.unlock()
        return c
    }

    private struct Weak { weak var cache: PDFThreadDocuments? }
    private static let registryLock = NSLock()
    nonisolated(unsafe) private static var registry: [Weak] = []

    /// Drops PDF `id` from every thread's cache (`DL3PDFBytes.deinit`).
    static func retire(_ id: UInt64) {
        registryLock.lock()
        let caches = registry.compactMap(\.cache)
        registryLock.unlock()
        for c in caches {
            c.lock.lock()
            let gone = c.entries.filter { $0.id == id } // (released after the lock)
            c.entries.removeAll { $0.id == id }
            c.lock.unlock()
            _ = gone
        }
    }

    func document(for bytes: DL3PDFBytes) -> CGPDFDocument? {
        lock.lock()
        if let i = entries.firstIndex(where: { $0.id == bytes.id }) {
            let e = entries.remove(at: i)
            entries.append(e)
            lock.unlock()
            return e.doc
        }
        lock.unlock()
        guard let provider = CGDataProvider(data: bytes.data as CFData), let doc = CGPDFDocument(provider) else { return nil }
        lock.lock()
        opened += 1
        entries.append((bytes.id, doc, bytes.data.count))
        var out: [CGPDFDocument] = []
        while entries.count > 1, entries.count > maxCount || entries.reduce(0, { $0 + $1.bytes }) > maxBytes { out.append(entries.removeFirst().doc) }
        lock.unlock()
        _ = out
        return doc
    }
}

/// The bytes a one-page PDF is cached by. (`NSData`'s hash is of the first
/// 80 bytes, which every placement of one pattern shares: a lookup compared
/// the key with each of them in turn.)
final class DL3PageKey: NSObject {
    private let bytes: Data
    private let bytesHash: Int
    init(_ bytes: Data) {
        self.bytes = bytes
        var h = Hasher()
        bytes.withUnsafeBytes { h.combine(bytes: $0) }
        bytesHash = h.finalize()
    }
    override var hash: Int { bytesHash }
    override func isEqual(_ other: Any?) -> Bool { (other as? DL3PageKey)?.bytes == bytes }
}

/// A SHADING's one-page PDF, held by `DL3Renderer.shadingPages` (with its
/// document: a CGPDFPage does not keep it).
final class DL3ShadingPage {
    let doc: CGPDFDocument, page: CGPDFPage
    /// The PDF's size.
    let bytes: Int
    init(_ doc: CGPDFDocument, _ page: CGPDFPage, bytes: Int) { self.doc = doc; self.page = page; self.bytes = bytes }

    /// A cache of them with a limit. Many are keyed by where on the page they
    /// are drawn (a pattern fill, a hairline), so every edit that moves the
    /// lines below it leaves a page's worth that is not drawn again: an
    /// `NSCache` with no limit kept them all until the Mac ran short of
    /// memory (40 hatched bars: 0.4 MB per edit). `countLimit` is above
    /// what a page shows; each takes about 10 KB beside its bytes.
    static let countLimit = 2048
    static let byteLimit = 64 << 20
    static func cache<Key: AnyObject>() -> NSCache<Key, DL3ShadingPage> {
        let c = NSCache<Key, DL3ShadingPage>()
        c.countLimit = countLimit
        c.totalCostLimit = byteLimit
        return c
    }
}
