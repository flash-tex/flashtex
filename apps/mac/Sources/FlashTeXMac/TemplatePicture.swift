import SwiftUI

/// New Project's choice of template: a small picture of the page each makes.
/// One keyboard stop, as the radio buttons it replaces: the arrows choose.
struct TemplateChoice: View {
    @Binding var template: ProjectTemplate
    private static let columns = 4

    var body: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: DS.Space.s), count: Self.columns), spacing: DS.Space.s) {
            ForEach(ProjectTemplate.allCases) { choice in
                let chosen = choice == template
                Button { template = choice } label: {
                    VStack(spacing: DS.Space.xs) {
                        TemplatePicture(template: choice).frame(height: 56)
                        Text(choice.title).font(.caption).lineLimit(1).minimumScaleFactor(0.8)
                            .foregroundStyle(chosen ? DS.Colors.textPrimary : DS.Colors.textSecondary)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(DS.Space.s)
                    .background(chosen ? DS.Colors.selectionFocused : .clear, in: RoundedRectangle(cornerRadius: DS.Radius.control))
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressableStyle(cornerRadius: DS.Radius.control, focusRing: chosen))
                .focusable(false)
                .accessibilityLabel(choice.accessibilityLabel)
                .accessibilityAddTraits(chosen ? .isSelected : [])
            }
        }
        .focusable()
        .onMoveCommand { direction in
            template = Self.neighbour(of: template, direction)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Template")
        .accessibilityIdentifier("project.new.template")
    }

    static func neighbour(of template: ProjectTemplate, _ direction: MoveCommandDirection) -> ProjectTemplate {
        let all = ProjectTemplate.allCases
        guard let i = all.firstIndex(of: template) else { return template }
        let step = switch direction {
        case .left: -1
        case .right: 1
        case .up: -columns
        case .down: columns
        @unknown default: 0
        }
        return all.indices.contains(i + step) ? all[i + step] : template
    }
}

/// The page a template makes, as a printer's thumbnail.
struct TemplatePicture: View {
    let template: ProjectTemplate

    var body: some View {
        Canvas { context, size in
            var rest = CGRect(origin: .zero, size: size).insetBy(dx: size.width * 0.12, dy: size.height * 0.09)
            let row = rest.height / 14
            for part in Self.sketch(template).split(separator: "|", omittingEmptySubsequences: false).enumerated() {
                // After a bar the page goes on in two columns.
                let columns = part.offset == 0 ? 1 : 2
                let width = columns == 1 ? rest.width : rest.width * 0.46
                for column in 0 ..< columns {
                    var y = rest.minY
                    for mark in part.element {
                        draw(mark, in: CGRect(x: column == 0 ? rest.minX : rest.maxX - width, y: y, width: width, height: row), context)
                        y += mark == "b" ? row * 3 : row
                    }
                    if columns == 1 { rest = CGRect(x: rest.minX, y: y, width: rest.width, height: rest.maxY - y) }
                }
            }
        }
        .aspectRatio(template == .beamerPresentation ? 4 / 3 : 210 / 297, contentMode: .fit)
        .background(DS.Colors.surfacePrimary)
        .overlay(Rectangle().strokeBorder(DS.Colors.separator))
        .accessibilityHidden(true)
    }

    /// One row a letter: T title, a author, h heading, l line, s short line,
    /// r line at the right, m formula, b box; a space is an empty row.
    static func sketch(_ template: ProjectTemplate) -> String {
        switch template {
        case .blankArticle: "Ta hs"
        case .articleWithSections: "Ta hlls hlls"
        case .exampleArticle: "Ta hl m l bs"
        case .conferencePaper: "Ta |hlllhllls"
        case .reportWithChapters: "  h  llls lls"
        case .thesis: "    T  a    a"
        case .homeworkSheet: "hr hll m hll m"
        case .lectureNotes: "T hll b lls"
        case .beamerPresentation: "h   s  s  s"
        case .poster: "Ta |b b b"
        case .letter: "rr s s llls  s"
        case .cv: "T a hls hls hs"
        }
    }

    private func draw(_ mark: Character, in row: CGRect, _ context: GraphicsContext) {
        /// A bar in the row: its left edge and width as parts of the line.
        func bar(_ x: CGFloat, _ width: CGFloat, height: CGFloat, _ color: Color) {
            context.fill(Path(CGRect(x: row.minX + row.width * x, y: row.minY, width: row.width * width, height: row.height * height)), with: .color(color))
        }
        switch mark {
        case "T": bar(0.15, 0.7, height: 0.8, DS.Colors.textPrimary)
        case "a": bar(0.35, 0.3, height: 0.4, DS.Colors.textTertiary)
        case "h": bar(0, 0.45, height: 0.6, DS.Colors.textPrimary)
        case "l": bar(0, 1, height: 0.4, DS.Colors.textTertiary)
        case "s": bar(0, 0.6, height: 0.4, DS.Colors.textTertiary)
        case "r": bar(0.6, 0.4, height: 0.4, DS.Colors.textTertiary)
        case "m": bar(0.3, 0.4, height: 0.5, DS.Colors.textSecondary)
        case "b": context.stroke(Path(CGRect(x: row.minX, y: row.minY, width: row.width, height: row.height * 2.6)), with: .color(DS.Colors.textTertiary))
        default: break
        }
    }
}
