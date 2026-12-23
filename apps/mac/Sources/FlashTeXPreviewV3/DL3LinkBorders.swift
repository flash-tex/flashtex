import CoreGraphics
import Foundation
import FlashTeXDisplayListV3

/// The borders PDF viewers draw round link annotations (display-list-v3
/// §4.5 LINK_BORDERS: hyperref's red, green and cyan boxes,
/// `/Border[0 0 1]/H/I/C[1 0 0]`), drawn over the page, never into its
/// raster: Core Graphics' `drawPDFPage`, the zero-tolerance parity
/// reference, draws no annotations, so the raster `DL3Renderer` makes stays
/// exactly what it was, and a client caching rasters by the content hash
/// (which does not cover the borders) draws them from the page it holds.
///
/// Where a viewer puts them: inside the annotation's rectangle, the stroke
/// centred half its width in (ISO 32000-1 §12.5.4); an underline along the
/// rectangle's bottom edge, as far in; a dashed border in its dash array
/// from phase 0; beveled, inset and unknown styles solid; the corner radii
/// of `/Border` are not carried (square corners). The page's `/Rotate`
/// turns them with it (the annotation turns with the page).
public enum DL3LinkBorders {
    /// One border, in the shown page's points (bp from its top-left
    /// corner, y down: the coordinates of `DL3PreparedPage.shownTurn`).
    public struct Stroke: Equatable, Sendable {
        public enum Shape: Equatable, Sendable {
            /// A rectangle stroked along its edges (its corners are the
            /// stroke's centre line).
            case rect(CGRect)
            /// A line from one point to the other, butt caps.
            case line(CGPoint, CGPoint)
        }
        public var shape: Shape
        /// Line width (bp).
        public var width: Double
        /// Dash array (bp, phase 0); empty: solid.
        public var dash: [Double]
        /// The PDF's colour components (DeviceGray, DeviceRGB, DeviceCMYK).
        public var color: [Double]
    }

    /// The link's rectangle (page space, sp) in the unturned page's points, y down.
    static func rect(_ r: [Int32]) -> CGRect {
        guard r.count == 4 else { return .null }
        let s = DL3.spPerBp
        let l = Double(r[0]) / s, t = Double(r[1]) / s, rr = Double(r[2]) / s, b = Double(r[3]) / s
        return CGRect(x: min(l, rr), y: min(t, b), width: abs(rr - l), height: abs(b - t))
    }

    /// The strokes of `page`'s link borders, in link order; none for a page
    /// without LINK_BORDERS or for a link whose border is not drawn.
    public static func strokes(_ page: DL3Page) -> [Stroke] {
        guard !page.linkBorders.isEmpty, page.linkBorders.count == page.links.count else { return [] }
        let turn = DL3Renderer.shownTurn(width: page.boxWidth, height: page.boxHeight, quarterTurns: page.quarterTurns)
        var out: [Stroke] = []
        for (link, b) in zip(page.links, page.linkBorders) where b.visible && b.width.isFinite {
            let r = rect(link.rect)
            let half = CGFloat(b.width / 2)
            guard !r.isNull, r.width > 0 || r.height > 0 else { continue }
            let shape: Stroke.Shape
            if b.style == DL3LinkBorder.underline {
                let y = r.maxY - half
                shape = .line(CGPoint(x: r.minX, y: y).applying(turn), CGPoint(x: r.maxX, y: y).applying(turn))
            } else {
                // (a border wider than the rectangle: its centre line collapses to the middle)
                let dx = min(half, r.width / 2), dy = min(half, r.height / 2)
                shape = .rect(r.insetBy(dx: dx, dy: dy).applying(turn).standardized)
            }
            let dashed = b.style == DL3LinkBorder.dashed && b.dash.contains { $0 > 0 } && !b.dash.contains { $0 < 0 }
            out.append(Stroke(shape: shape, width: b.width, dash: dashed ? b.dash : [], color: b.color))
        }
        return out
    }

    /// The colour a border is stroked in: the PDF's device colour, or, in
    /// the dark appearance, mapped as the page's own colours are
    /// (`DL3Appearance.darken`).
    public static func color(_ c: [Double], appearance: DL3Appearance) -> CGColor {
        DL3Renderer.color(c, appearance)
    }

    /// `strokes` as one path each (in the same coordinates), scaled by
    /// `scale` and, when `flipY` is given, with y measured up from it.
    public static func path(_ s: Stroke, scale: Double = 1, flipY height: Double? = nil) -> CGPath {
        var t = CGAffineTransform(scaleX: scale, y: scale)
        if let h = height { t = t.concatenating(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: h)) }
        let p = CGMutablePath()
        switch s.shape {
        case .rect(let r): p.addRect(r, transform: t)
        case .line(let a, let b):
            p.move(to: a, transform: t)
            p.addLine(to: b, transform: t)
        }
        return p
    }

    /// Strokes `page`'s link borders into `ctx`, whose user space is the
    /// shown page's PDF space (bp, y up, as `DL3Renderer.bitmapContext`
    /// makes it): what the preview's border layer shows, for tests and
    /// captures. The page's raster is not touched.
    public static func draw(_ page: DL3Page, in ctx: CGContext, appearance: DL3Appearance = .light) {
        let shownHeight = page.quarterTurns % 2 == 0 ? page.boxHeight : page.boxWidth
        for s in strokes(page) {
            ctx.saveGState()
            ctx.addPath(path(s, flipY: shownHeight))
            ctx.setStrokeColor(color(s.color, appearance: appearance))
            ctx.setLineWidth(s.width)
            ctx.setLineCap(.butt)
            ctx.setLineJoin(.miter)
            ctx.setLineDash(phase: 0, lengths: s.dash.map { CGFloat($0) })
            ctx.strokePath()
            ctx.restoreGState()
        }
    }
}
