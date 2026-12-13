import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXPreviewV3

/// A 16-bit PNG's alpha is drawn at 8 bits, as pdfTeX writes its `/SMask`
/// (writepng.c: the high byte of each sample); the colour keeps 16 bits.
/// pv-images' RGBA 16 page composited up to 2 levels off the PDF with the
/// 16-bit alpha ImageIO decodes.
final class SixteenBitAlphaTests: XCTestCase {
    func testTheAlphaKeepsItsHighByteOnly() throws {
        let img = try PaletteImageSpaceTests().samples("rgba16.png")
        XCTAssertEqual(img.bitsPerComponent, 16)
        let data = try XCTUnwrap(img.dataProvider?.data as Data?)
        let bytes = [UInt8](data)
        let n = img.bitsPerPixel / 16
        let alpha = img.alphaInfo == .last ? n - 1 : 0
        let (hi, lo) = img.byteOrderInfo == .order16Little ? (1, 0) : (0, 1)
        var lowAlpha = 0, lowColour = 0
        for y in 0..<img.height {
            for x in 0..<img.width {
                let a = y * img.bytesPerRow + (x * n + alpha) * 2
                if bytes[a + lo] != bytes[a + hi] { lowAlpha += 1 }
                let c = y * img.bytesPerRow + x * n * 2
                if bytes[c + lo] != bytes[c + hi] { lowColour += 1 }
            }
        }
        XCTAssertEqual(lowAlpha, 0, "alphas with a low byte of their own")
        XCTAssertGreaterThan(lowColour, 0, "the colour keeps its 16 bits")
    }
}
