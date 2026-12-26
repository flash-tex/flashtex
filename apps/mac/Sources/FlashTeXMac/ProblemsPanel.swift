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
                // The glyph carries the severity visually; VoiceOver hears the word.
                if errors > 0 {
                    Label("\(errors)", systemImage: "xmark.octagon.fill").foregroundStyle(DS.Colors.severityError).font(DS.Fonts.secondary)
                        .accessibilityLabel("\(errors) error\(errors == 1 ? "" : "s")")
                }
                if warnings > 0 {
                    Label("\(warnings)", systemImage: "exclamationmark.triangle.fill").foregroundStyle(DS.Colors.severityWarning).font(DS.Fonts.secondary)
                        .accessibilityLabel("\(warnings) warning\(warnings == 1 ? "" : "s")")
                }
                if gaps > 0 {
                    Label("\(gaps) not implemented", systemImage: "puzzlepiece.extension").foregroundStyle(DS.Colors.textSecondary).font(DS.Fonts.secondary)
                        .help("Commands, packages or environments FlashTeX does not implement yet — not mistakes in the source")
                        .accessibilityLabel("\(gaps) not implemented")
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
                    .frame(maxWidth: .infinity, minHeight: DS.Layout.diagnosticsListMinHeight, maxHeight: .infinity)
            } else if let hidden = problems.emptyFilterText(model.problemsSeverityFilter) {
                ContentUnavailableView {
                    Text(hidden.title)
                } description: {
                    Text(hidden.detail)
                } actions: {
                    InlineActionButton(title: "Show All") { model.problemsSeverityFilter = nil }
                        .accessibilityIdentifier("problems.show-all")
                }
                .frame(maxWidth: .infinity, minHeight: DS.Layout.diagnosticsListMinHeight, maxHeight: .infinity)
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
            ContentUnavailableView("Not compiled yet", systemImage: "play", description: Text("Press ⌘B to compile \(summary.mainFile)."))
        case .compiling:
            ContentUnavailableView {
                ProgressView().controlSize(.small)
            } description: {
                Text("Compiling \(summary.mainFile)…")
            }
        case .succeeded:
            ContentUnavailableView("No problems", systemImage: "checkmark.circle")
        case .failed:
            ContentUnavailableView {
                Label("Couldn’t typeset \(summary.mainFile)", systemImage: "xmark.octagon")
            } description: {
                Text("TeX stopped without naming a problem. Its log may say why.")
            } actions: {
                InlineActionButton(title: "Open TeX Log") { model.engineV3.showTeXLog() }
            }
        }
    }

    private func problemsList(_ problems: ProblemsModel) -> some View {
        // Grouped rows with a selection, Return / Esc / ⌘C, "N places" and the
        // spoken group count/occurrence (DiagnosticsPanel.swift, mac-diagnostics-3).
        DiagnosticsListView(problems: problems, panel: model.problemsPanel,
                            severityFilter: model.problemsSeverityFilter, showsHeader: false, maxHeight: .infinity)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
