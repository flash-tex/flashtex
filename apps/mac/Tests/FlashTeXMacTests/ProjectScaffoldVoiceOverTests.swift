import XCTest
@testable import FlashTeXMac

/// File › New Project's template picker as VoiceOver hears it
/// (lane `ux-project-scaffold-template-voiceover`): each Template radio
/// option speaks its name AND description. SwiftUI materialises its
/// accessibility tree only for an assistive client (see
/// `PanelAccessibilityTests`), so the wording is pinned through the pure
/// rule the picker calls and the wiring is pinned at the source level, the
/// way `PreviewPaneAccessibilityTests` pins the pane's container label.
@MainActor
final class ProjectScaffoldVoiceOverTests: XCTestCase {
    static let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().appendingPathComponent("Sources")

    /// Every template option exposes a non-empty label containing its display
    /// name and its description (the `title`/`summary` strings, reused — no
    /// new text invented for the screen reader).
    func testEveryTemplateOptionLabelContainsItsNameAndDescription() {
        for template in ProjectTemplate.allCases {
            let label = template.accessibilityLabel
            XCTAssertFalse(label.isEmpty, template.rawValue)
            XCTAssertTrue(label.contains(template.title), "\(template.rawValue): label \(label)")
            XCTAssertTrue(label.contains(template.summary), "\(template.rawValue): label \(label)")
        }
    }

    /// The choice of template wires each picture to that rule (source-level pin:
    /// the live AX tree is unavailable without an assistive client).
    func testTemplateChoiceWiresEachOptionToItsAccessibilityLabel() throws {
        let sheet = try String(contentsOf: Self.sources.appendingPathComponent("FlashTeXMac/ProjectScaffoldViews.swift"), encoding: .utf8)
        XCTAssertTrue(sheet.contains("TemplateChoice(template: $state.template)"), "New Project shows this choice")
        let source = try String(contentsOf: Self.sources.appendingPathComponent("FlashTeXMac/TemplatePicture.swift"), encoding: .utf8)
        XCTAssertTrue(source.contains("ForEach(ProjectTemplate.allCases) { choice in"), "every template is an option")
        XCTAssertTrue(source.contains(".accessibilityLabel(choice.accessibilityLabel)"), "each option speaks name + description")
        XCTAssertTrue(source.contains(".accessibilityAddTraits(chosen ? .isSelected : [])"), "and whether it is the one chosen")
    }
}
