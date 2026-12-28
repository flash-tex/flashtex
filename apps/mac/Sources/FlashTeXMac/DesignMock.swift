import AppKit
import FlashTeXProtocol
import SwiftUI

// MOCK-UP ONLY (lane design-fable, never merged as is): the proposals of
// ~/.cache/flashtex-agents/design-fable/REPORT.md drawn with the app's own
// views, behind one switch so a picture test can take "now" and "proposed"
// in one run.
enum DesignMock {
    /// Read inside a view's body, so flipping it draws the views again.
    @MainActor static var on: Bool {
        get { DesignMockSwitch.shared.on }
        set { DesignMockSwitch.shared.on = newValue }
    }
    /// Proposal: the editor's text column is at most this many characters wide.
    nonisolated(unsafe) static var measureColumns: CGFloat = 92
    static let changed = Notification.Name("FlashTeX.designMockChanged")

    /// The worst thing the last compile said about `path`; nil when nothing.
    /// (A real build keeps this per file in the problems model, made once per result.)
    static func worst(in path: String, of rows: [RuntimeV1.Diagnostic]) -> RuntimeV1.Severity? {
        var worst: RuntimeV1.Severity?
        for row in rows where row.source?.path == path {
            if row.severity == .error { return .error }
            if row.severity == .warning { worst = .warning }
        }
        return worst
    }
}

// MARK: proposal "always a page"

/// A sheet of paper the size the pages will have, for the moments the
/// preview has no page: the engine starting, a first compile that failed, no
/// engine. The pane never shows a grey void or a generic placeholder.
struct PreviewSheet<Content: View>: View {
    var dark = false
    @ViewBuilder var content: Content

    /// A4 outside North America, US Letter inside: what a new document's
    /// class defaults to there. (A real build would keep the last page size.)
    private var ratio: CGFloat {
        let letter = ["US", "CA", "MX"].contains(Locale.current.region?.identifier ?? "")
        return letter ? 11 / 8.5 : 297.0 / 210.0
    }

    var body: some View {
        GeometryReader { geo in
            let margin = DS.Preview.pageSpacing
            let width = max(120, geo.size.width - 2 * margin)
            VStack(alignment: .leading, spacing: 0) { content }
                .padding(.horizontal, width * 0.17) // article's side margins on A4
                .padding(.top, width * 0.19)
                .frame(width: width, height: width * ratio, alignment: .topLeading)
                .background(dark ? DS.Preview.darkPage : Color.white)
                .environment(\.colorScheme, dark ? .dark : .light) // ink on paper, whatever the window's appearance
                .shadow(color: .black.opacity(0.18), radius: 3, y: 1)
                .padding(margin)
        }
        .clipped()
    }
}

/// What a sheet says, in the document's own type for the one line that
/// names the state and the interface's type for the rest.
struct PreviewSheetMessage<Actions: View>: View {
    let title: String
    let detail: String
    @ViewBuilder var actions: Actions

    static var titleFont: Font {
        _ = PreviewFonts.latinModernRegistered
        return .custom("LMRoman12-Bold", size: 22)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text(title).font(Self.titleFont).foregroundStyle(DS.Colors.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
            Text(detail).font(DS.Fonts.base).foregroundStyle(DS.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            HStack(spacing: DS.Space.m) { actions }.padding(.top, DS.Space.xs)
        }
    }
}

// MARK: proposal "the preview says how current it is"

/// One line across the preview's top edge, drawn only when the pages are not
/// the document as typed: a rule in the state's colour and, under it, what
/// happened and the one thing to do. It lies over the 24 pt of ground above
/// the first page, so nothing moves when it comes and goes.
struct PreviewStateStrip: View {
    enum Tone { case waiting, behind, stopped }
    let tone: Tone
    let text: String
    var detail: String?
    var action: (title: String, run: () -> Void)?

    private var color: Color {
        switch tone {
        case .waiting: DS.Colors.accentSelection
        case .behind: Color(nsColor: DS.Palette.warningMark)
        case .stopped: Color(nsColor: DS.Palette.errorMark)
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            Rectangle().fill(color).frame(height: 2)
            HStack(spacing: DS.Space.m) {
                if tone == .waiting { ProgressView().controlSize(.small) }
                Text(text).font(DS.Fonts.secondary.weight(.semibold)).foregroundStyle(DS.Colors.textPrimary).lineLimit(1)
                if let detail {
                    Text(detail).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary).lineLimit(1).truncationMode(.tail)
                        .layoutPriority(-1)
                }
                Spacer(minLength: DS.Space.m)
                if let action { InlineActionButton(title: action.title, action: action.run) }
            }
            .padding(.horizontal, DS.Space.l)
            .frame(height: DS.Preview.pageSpacing - 2)
            .background(.regularMaterial)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .accessibilityElement(children: .contain)
    }
}

@MainActor @Observable final class DesignMockSwitch {
    static let shared = DesignMockSwitch()
    var on = ProcessInfo.processInfo.environment["DESIGN_MOCK"] == "1"
}
