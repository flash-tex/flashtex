import SwiftUI
import FlashTeXProtocol

/// Status bar item + popover for GH68 (live word count and document
/// statistics). Deliberately self-contained: it reads only `activeText`,
/// `caretUTF16`/`caretLengthUTF16` (already updated live by the editor) and
/// the new `model.wordCount` model, and drives that model's own debounced
/// background scan via `.task`/`.onChange` here — nothing in `ShellModel`
/// besides the `wordCount` property itself, nothing in `ContentView` besides
/// one call to `WordCountStatusItem()`. No coupling to Grok/assistant UI.
struct WordCountStatusItem: View {
    @Environment(ShellModel.self) var model
    @State private var showPopover = false

    var body: some View {
        let _ = ViewBodyProbe.note("WordCountStatusItem") // KeystrokeInvalidationTests
        Button {
            showPopover = true
        } label: {
            Text(labelText).foregroundStyle(DS.Colors.textSecondary).fixedSize()
        }
        .buttonStyle(.plain)
        .help(helpText)
        .accessibilityIdentifier("status.wordCount")
        .popover(isPresented: $showPopover, arrowEdge: .top) {
            WordCountPopover()
                .environment(model)
        }
        // The debounced/background rescan is scheduled from here, not from
        // ShellModel, so this feature stays confined to this one view. It
        // counts the entry and every file it includes, open or not (#2797):
        // the open tabs only seed the scan with their unsaved buffers.
        .task(id: model.activePath) { scheduleCount() }
        // Throttled (ShellChrome; the scan is debounced anyway), and read in a
        // zero-size child so the revision does not re-evaluate this item.
        .background(IsolatedOnChange(of: { model.chrome.editorRevision }) { _ in scheduleCount() })
        .onChange(of: model.documentCount) { _, _ in scheduleCount() }
        // The include tree changed (a file was created, moved or included).
        .background(IsolatedOnChange(of: { model.chrome.closure.paths }) { _ in scheduleCount() })
        // A long selection is counted in the background; read in a zero-size
        // child so a caret move without a selection costs this item nothing.
        .background(IsolatedOnChange(of: { SelectionKey(path: model.activePath, location: model.caretUTF16,
                                                        length: model.caretLengthUTF16, revision: model.editorRevision) }, initial: true) { key in
            model.wordCount.scheduleSelectionCount(text: model.activeText, path: key.path,
                                                   range: NSRange(location: key.location, length: key.length), revision: key.revision)
        })
    }

    /// The texts are read when the debounce fires, not now (`WordCountModel.schedule`).
    private func scheduleCount() {
        model.wordCount.scheduleUpdate(project: { [weak model] in model?.project.discoveryInputs() })
    }

    /// The selection's count: a short selection counted here, a long one
    /// counted off the main thread (`WordCountModel.scheduleSelectionCount`).
    private var selectionCount: Int? {
        guard model.caretLengthUTF16 > 0 else { return nil }
        let range = NSRange(location: model.caretUTF16, length: model.caretLengthUTF16)
        return model.wordCount.selectionWords(text: model.activeText, path: model.activePath, range: range, revision: model.editorRevision)
    }

    private var labelText: String {
        guard let total = model.wordCount.total?.totalWords else { return "…" }
        if let selected = selectionCount { return "\(selected.formatted()) of \(total.formatted()) words" }
        if model.caretLengthUTF16 > 0 { return "… of \(total.formatted()) words" } // a long selection being counted
        return "\(total.formatted()) word\(total == 1 ? "" : "s")"
    }

    private struct SelectionKey: Equatable { var path: String; var location: Int; var length: Int; var revision: Int }

    private var helpText: String {
        if model.wordCount.total?.totalWords == nil { return "Counting words…" }
        let files = model.wordCount.documentCount ?? 1
        return "Word count across \(files <= 1 ? "this document" : "the entry file and the \(files - 1) file\(files == 2 ? "" : "s") it includes"). Click for the count of each section"
    }
}

/// The per-section breakdown popover: total counts (body/header/caption
/// words, math blocks), then one row per heading in document order: the
/// entry's, then each included file's in reading order. A project of more
/// than one file labels rows with their path
/// (`SectionBreakdown.documentPath`); a single document does not.
struct WordCountPopover: View {
    @Environment(ShellModel.self) var model
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.m) {
            Text("Document Statistics").font(.headline)
            if let total = model.wordCount.total {
                Grid(alignment: .leading, horizontalSpacing: DS.Space.m, verticalSpacing: DS.Space.xxs) {
                    statRow("Words", total.totalWords)
                    partRow("Body", total.bodyWords)
                    if total.tableWords > 0 { partRow("Tables", total.tableWords) }
                    partRow("Headers", total.headerWords)
                    partRow("Captions", total.captionWords)
                    if total.footnoteWords > 0 { partRow("Footnotes", total.footnoteWords) }
                    statRow("Inline math", total.inlineMath)
                    statRow("Display math", total.displayMath)
                }
                .font(DS.Fonts.secondary)
                if model.wordCount.sections.isEmpty {
                    Text("No sections in this document.").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                } else {
                    Divider()
                    ScrollView {
                        VStack(alignment: .leading, spacing: DS.Space.xs) {
                            ForEach(Array(model.wordCount.sections.enumerated()), id: \.offset) { _, section in
                                sectionRow(section)
                            }
                        }
                    }
                    .frame(maxHeight: DS.Layout.popoverListMaxHeight)
                }
            } else {
                ProgressView().controlSize(.small)
                Text("Counting…").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            }
        }
        .padding(DS.Space.l)
        .frame(minWidth: DS.Layout.popoverMinWidth)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Document statistics")
    }

    private func statRow(_ label: String, _ value: Int) -> some View {
        GridRow {
            Text(label).foregroundStyle(DS.Colors.textPrimary).frame(maxWidth: .infinity, alignment: .leading)
            Text(value.formatted()).monospacedDigit().gridColumnAlignment(.trailing)
        }
    }

    /// Words of one kind, under the words they are part of.
    private func partRow(_ label: String, _ value: Int) -> some View {
        GridRow {
            Text(label).padding(.leading, DS.Space.m)
            Text(value.formatted()).monospacedDigit()
        }
        .foregroundStyle(DS.Colors.textSecondary)
    }

    @ViewBuilder
    private func sectionRow(_ section: DocumentStatistics.SectionBreakdown) -> some View {
        Button {
            dismiss()
            Task { await model.reveal(counted: section) }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: DS.Space.s) {
                if let path = section.documentPath {
                    Text(path).font(DS.Fonts.header).foregroundStyle(DS.Colors.textSecondary)
                }
                Text(section.title)
                    .lineLimit(1)
                    .padding(.leading, CGFloat(max(0, section.level)) * DS.Space.m)
                Spacer(minLength: 8)
                Text(section.counts.totalWords.formatted()).monospacedDigit().foregroundStyle(DS.Colors.textSecondary)
            }
            .font(DS.Fonts.secondary)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help("Go to this section")
    }
}

extension ShellModel {
    /// A row of the word count: its heading in the editor, the nearest of its
    /// level to where the count found it (it may have been edited since).
    func reveal(counted section: DocumentStatistics.SectionBreakdown) async {
        let path = section.documentPath ?? project.entryPath
        if path != activePath {
            guard await openAndSwitch(path, role: .included(from: project.entryPath), onRefusal: { navigationNote = $0 }),
                  activePath == path else { return } // refused, or the user went elsewhere meanwhile
        }
        let text = activeText
        let place = text.utf8.index(text.startIndex, offsetBy: section.offset, limitedBy: text.endIndex) ?? text.endIndex
        let at = place.utf16Offset(in: text)
        let headings = DocumentOutline.scan(text).filter { $0.kind == .section && $0.level == section.level }
        guard let item = headings.min(by: { abs($0.utf16.location - at) < abs($1.utf16.location - at) }) else {
            navigationNote = "\(section.title) is no longer in \(path)."
            return
        }
        reveal(outlineItem: item)
    }
}
