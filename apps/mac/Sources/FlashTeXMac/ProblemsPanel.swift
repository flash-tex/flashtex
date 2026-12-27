import SwiftUI
import FlashTeXProtocol

/// The bottom Problems panel (mac-ui-redesign): a header with counts, a
/// severity filter and a close button, above the grouped diagnostics list
/// from DiagnosticsPanel.swift (`DiagnosticsListView`: selection, Return /
/// Esc / ⌘C, "N places", explanation lines and Fix… quick fixes). The list
/// receives the full `displayedDiagnostics` and only hides groups by
/// severity, so explanation and quick-fix indices stay those of the result.
/// View > Toggle Problems (⌘⇧M) and the sidebar's Problems rows show it.
struct ProblemsPanel: View {
    @Environment(ShellModel.self) var model

    static let identifier = "problems.panel"
    /// Split-pane bounds: the header plus two rows at least; the ideal shows ~5 grouped rows.
    static let minHeight: CGFloat = DS.Layout.problemsMinHeight
    static let idealHeight: CGFloat = DS.Layout.problemsIdealHeight

    var body: some View {
        @Bindable var model = model
        // `problems` / `resultStatus` are assigned only when they change
        // (ShellModel); `displayedDiagnostics` reads `result`, which every
        // reply replaces, and this panel's List re-laid out with each one.
        let problems = model.problems, diags = problems.diagnostics
        let summary = model.compileSummary // what the status bar and the preview say too
        let (errors, warnings, gaps) = (summary.errors, summary.warnings, summary.gaps)
        VStack(spacing: 0) {
            HStack(spacing: DS.Space.m) {
                Text("Problems").font(DS.Fonts.base.weight(.semibold)).foregroundStyle(DS.Colors.textPrimary)
                if errors > 0 { ProblemCount(kind: .errors, count: errors) }
                if warnings > 0 { ProblemCount(kind: .warnings, count: warnings) }
                if gaps > 0 {
                    ProblemCount(kind: .gaps, count: gaps, word: "not implemented")
                        .help("Commands, packages or environments FlashTeX does not support yet. They are not mistakes in your document.")
                }
                if summary.state == .failed, let line = summary.line {
                    Text(line).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary).lineLimit(1)
                }
                Spacer()
                // JetBrains-style quiet filter chips, not a stock segmented
                // control (custom-style rule, brief §10).
                HStack(spacing: DS.Space.xxs) {
                    FilterChip(title: "All", selected: model.problemsSeverityFilter == nil) { model.problemsSeverityFilter = nil }
                    FilterChip(title: "Errors", selected: model.problemsSeverityFilter == .error) { model.problemsSeverityFilter = .error }
                    FilterChip(title: "Warnings", selected: model.problemsSeverityFilter == .warning) { model.problemsSeverityFilter = .warning }
                }
                .help("Filter the list by severity; counts above are for every diagnostic")
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Problems severity filter")
                PanelCloseButton(help: "Hide the Problems panel (⌘⇧M shows it again)",
                                 label: "Hide Problems") { model.problemsVisible = false }
            }
            .padding(.horizontal, DS.Space.l)
            .frame(height: DS.Row.toolWindowHeader)
            .background(DS.Colors.surfacePrimary)
            if diags.isEmpty {
                nothingListed(summary)
            } else if let hidden = problems.emptyFilterText(model.problemsSeverityFilter) {
                quietLine("\(hidden.title). \(hidden.detail)") {
                    InlineActionButton(title: "Show All") { model.problemsSeverityFilter = nil }
                        .accessibilityIdentifier("problems.show-all")
                }
            } else {
                problemsList(problems)
            }
        }
        .background(DS.Colors.surfacePrimary)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Problems")
        .accessibilityIdentifier(Self.identifier)
    }

    /// The panel without a row: only a finished compile says there are no problems.
    @ViewBuilder
    private func nothingListed(_ summary: CompileSummary) -> some View {
        switch summary.state {
        case .notCompiled:
            quietLine("Not compiled yet. Press ⌘B to compile \(summary.mainFile).")
        case .compiling:
            quietLine("Compiling \(summary.mainFile)…")
        case .succeeded:
            quietLine("No problems")
        case .failed:
            quietLine("TeX stopped without naming a problem. Its log may say why.") {
                InlineActionButton(title: "Open TeX Log") { model.engineV3.showTeXLog() }
            }
        }
    }

    /// What the panel says in place of rows: one line where the first row would be.
    private func quietLine(_ text: String, @ViewBuilder action: () -> some View = { EmptyView() }) -> some View {
        HStack(spacing: DS.Space.m) {
            Text(text).font(DS.Fonts.base).foregroundStyle(DS.Colors.textSecondary)
            action()
        }
        .frame(minHeight: DS.Row.problem)
        .padding(.horizontal, DS.Space.l)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func problemsList(_ problems: ProblemsModel) -> some View {
        // Grouped rows with a selection, Return / Esc / ⌘C, "N places" and the
        // spoken group count/occurrence (DiagnosticsPanel.swift, mac-diagnostics-3).
        DiagnosticsListView(problems: problems, panel: model.problemsPanel,
                            severityFilter: model.problemsSeverityFilter, showsHeader: false, maxHeight: .infinity)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// How many problems of one kind there are: the kind's symbol close to its
/// number, as the status bar and the Problems header show it. (A `Label`
/// left the number nearer the next symbol than its own.) VoiceOver hears the
/// kind's name.
struct ProblemCount: View {
    enum Kind { case errors, warnings, gaps }
    let kind: Kind
    let count: Int
    /// Where there is room: a word after the number, for the symbol that does not explain itself.
    var word = ""

    private var look: (symbol: String, color: Color) {
        switch kind {
        case .errors: ("xmark.octagon.fill", DS.Colors.severityError)
        case .warnings: ("exclamationmark.triangle.fill", DS.Colors.severityWarning)
        case .gaps: ("puzzlepiece.extension", DS.Colors.textSecondary)
        }
    }

    static func spoken(_ kind: Kind, _ count: Int) -> String {
        switch kind {
        case .errors: "\(count) error\(count == 1 ? "" : "s")"
        case .warnings: "\(count) warning\(count == 1 ? "" : "s")"
        case .gaps: "\(count) not implemented"
        }
    }

    var body: some View {
        HStack(spacing: DS.Space.xs) {
            Image(systemName: look.symbol)
            Text(verbatim: word.isEmpty ? "\(count)" : "\(count) \(word)")
        }
        .font(DS.Fonts.secondary)
        .monospacedDigit()
        .foregroundStyle(look.color)
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Self.spoken(kind, count))
    }
}
