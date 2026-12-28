import AppKit
import SwiftUI

/// The page a reader asks for by its number.
enum PreviewPageNumber {
    /// The page (from 0) that `typed` names, of `count` pages. A number is
    /// the page's place, as the status bar counts them ("212" of 592); one
    /// past the last page can still be printed on a page (a chapter previewed
    /// alone). A Roman number is one of the front matter's. `printed` is the
    /// number TeX gave a page (`\count0`), nil while the preview has not got it.
    static func index(of typed: String, count: Int, printed: (Int) -> Int?) -> Int? {
        let typed = typed.trimmingCharacters(in: .whitespaces)
        if let n = Int(typed) {
            if n < 1 { return nil }
            return n <= count ? n - 1 : (0 ..< count).first { printed($0) == n }
        }
        guard let n = roman(typed) else { return nil }
        // TeX tells the number, not that it is printed in Roman: the pages
        // before the numbers start again are the front matter.
        var found: Int?, last: Int?
        for i in 0 ..< count {
            guard let number = printed(i) else { continue }
            if let last, number <= last, let found { return found }
            if number == n, found == nil { found = i }
            last = number
        }
        return nil
    }

    /// "xii" is 12; nil for anything not written as TeX writes it.
    static func roman(_ s: String) -> Int? {
        let numerals = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"),
                        (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")]
        var rest = Substring(s.lowercased()), n = 0
        for (value, numeral) in numerals {
            let most = numeral.count == 1 && "mcxi".contains(numeral) ? 3 : 1
            for _ in 0 ..< most where rest.hasPrefix(numeral) { rest = rest.dropFirst(numeral.count); n += value }
        }
        return n > 0 && rest.isEmpty ? n : nil
    }
}

/// The page field in the status bar.
@MainActor @Observable
final class PreviewPageField {
    fileprivate(set) var shown = false
    /// What was typed names no page.
    fileprivate(set) var refused: String?
    /// Who had the keyboard, and gets it back.
    @ObservationIgnored fileprivate weak var before: NSResponder?
}

extension ShellModel {
    /// Navigate > Go to Page…, and a click on the page count: the count
    /// becomes a field.
    func presentGoToPage() {
        guard previewPageCount > 0 else { navigationNote = "There are no pages in the preview yet."; return }
        guard !pageField.shown else { return }
        pageField.before = (ProjectWindows.shared.entry(for: self)?.window ?? NSApp?.keyWindow)?.firstResponder
        pageField.refused = nil
        pageField.shown = true
    }

    /// Return in the field: goes there and closes it. A number that is no
    /// page's leaves it open and says so.
    func submitGoToPage(_ typed: String) {
        guard typed.trimmingCharacters(in: .whitespaces).isEmpty || goToPage(typed) else {
            pageField.refused = typed
            NSSound.beep()
            VoiceOver.say("There is no page \(typed) (1 to \(previewPageCount))", .high)
            return
        }
        closeGoToPage()
    }

    func closeGoToPage(keyboardGoesBack: Bool = true) {
        guard pageField.shown else { return }
        pageField.shown = false
        let before = pageField.before
        pageField.before = nil
        guard keyboardGoesBack, let view = before as? NSView, !view.isHiddenOrHasHiddenAncestor else { return }
        view.window?.makeFirstResponder(view)
    }

    /// Puts the page `typed` names at the top of the preview, which stays
    /// there as after a scroll. The caret stays where it is.
    @discardableResult
    func goToPage(_ typed: String) -> Bool {
        guard let page = PreviewPageNumber.index(of: typed, count: previewPageCount, printed: { self.engineV3.pages[$0].map { Int($0.page.counts[0]) } })
        else { return false }
        showPreview()
        if engineV3.view?.scrollToPage(page, announce: true) != true { engineV3.restoreScrollPage = page } // laid out once it shows
        return true
    }

    /// Navigate > Next Page and Previous Page: as Page Down and Page Up in the preview.
    func stepPreviewPage(_ step: PreviewPageStep) {
        showPreview()
        engineV3.view?.pageStep(step)
    }
}

/// "Page 212 of 592"; a click makes it a field to go to another. Its own
/// view: a scroll draws only this again.
struct PreviewPageStatusItem: View {
    @Environment(ShellModel.self) private var model

    var body: some View {
        if let page = PreviewPane.accessibilityValue(page: model.previewVisiblePage, of: model.previewPageCount) {
            if model.pageField.shown {
                PageField(page: model.previewVisiblePage, count: model.previewPageCount)
            } else {
                Button { model.presentGoToPage() } label: { Text(page).foregroundStyle(DS.Colors.textSecondary) }
                    .buttonStyle(.plain)
                    .fixedSize()
                    .help("The page at the top of the preview. Click to go to a page (⌘⌥L)")
                    .accessibilityLabel("Preview: \(page)")
                    .accessibilityHint("Goes to a page you type")
                    .accessibilityIdentifier("status.page")
            }
        }
    }

    private struct PageField: View {
        @Environment(ShellModel.self) private var model
        let page: Int, count: Int
        @State private var typed = ""
        @FocusState private var focused: Bool

        var body: some View {
            let refused = model.pageField.refused
            HStack(spacing: DS.Space.xs) {
                Text("Page").foregroundStyle(DS.Colors.textSecondary)
                TextField("", text: $typed, prompt: Text("\(min(page, count))"))
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .focused($focused)
                    .padding(.horizontal, DS.Space.xs)
                    .frame(width: DS.Size.pageField, height: DS.Size.inlineIconButton)
                    .background(DS.Colors.surfacePrimary, in: RoundedRectangle(cornerRadius: DS.Radius.control))
                    .overlay(RoundedRectangle(cornerRadius: DS.Radius.control)
                        .strokeBorder(refused == nil ? DS.Colors.focus : DS.Colors.severityError, lineWidth: DS.Size.hairline))
                    .onSubmit { model.submitGoToPage(typed) }
                    .onKeyPress(.escape) { model.closeGoToPage(); return .handled }
                    .accessibilityLabel("Go to page, of \(count)")
                    .accessibilityIdentifier("status.page.field")
                Text(refused.map { "There is no page \($0) (1 to \(count))" } ?? "of \(count)")
                    .foregroundStyle(refused == nil ? DS.Colors.textSecondary : DS.Colors.severityError)
                    .lineLimit(1)
            }
            .fixedSize()
            .onAppear { focused = true }
            .onChange(of: typed) { _, _ in model.pageField.refused = nil }
            // Clicked elsewhere: that has the keyboard now.
            .onChange(of: focused) { was, now in if was, !now { model.closeGoToPage(keyboardGoesBack: false) } }
            .onDisappear { model.closeGoToPage(keyboardGoesBack: false) }
        }
    }
}
