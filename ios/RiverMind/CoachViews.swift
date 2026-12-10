import RiverMindKit
import SwiftUI

/// Renders strategy coaching for a single decision (P8.6, P10.6, P15.3): basic-strategy
/// principles, pot odds / equity, optional verdict with exact EV loss in BB, `rivermind-solver`
/// exact postflop solver breakdown + interactive 13×13 range matrix, and "What RiverMind Hard
/// plays here" with an honest D-7 evaluation link. Practice and replay ONLY.
struct CoachCardView: View {
    let advice: DeepCoachAdvice
    var server: Server = .live
    var solvingExact = false
    var onExactSolve: (() async -> Void)?
    @State private var reading: URL?

    init(
        advice: DeepCoachAdvice,
        server: Server = .live,
        solvingExact: Bool = false,
        onExactSolve: (() async -> Void)? = nil
    ) {
        self.advice = advice
        self.server = server
        self.solvingExact = solvingExact
        self.onExactSolve = onExactSolve
    }

    init(advice: CoachAdvice, server: Server = .live) {
        self.advice = DeepCoachAdvice(base: advice)
        self.server = server
        self.solvingExact = false
        self.onExactSolve = nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    Tag(text: advice.position, colour: Palette.ink, ink: Palette.goldLight)
                    Tag(text: advice.handLabel, colour: Palette.ink, ink: Palette.paper)
                    Text("\(Self.formatDecimal(advice.effectiveBB)) bb")
                        .foregroundStyle(Palette.paperShade.text)
                    if let odds = advice.potOddsPct {
                        Text("Odds \(Self.formatDecimal(odds))%")
                            .foregroundStyle(Palette.paperShade.text)
                    }
                    if let eq = advice.equityPct {
                        Text("Str \(Self.formatDecimal(eq))%")
                            .foregroundStyle(Palette.paperShade.text)
                    }
                }
                .kitFont(Metrics.textXS)
            }

            if let verdict = advice.verdict {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(CoachWords.ratingLabel(verdict.rating))
                            .bold()
                            .foregroundStyle(Self.ratingColour(verdict.rating))
                        if let grade = verdict.solverGrade {
                            Tag(
                                text: CoachSolverWords.gradeLabel(grade),
                                colour: Self.gradeBackground(grade),
                                ink: Self.gradeInk(grade))
                        }
                        Spacer()
                        Text("You played: \(verdict.label)")
                            .foregroundStyle(Palette.paperShade.text)
                    }
                    if let loss = verdict.evLossBB {
                        HStack(spacing: 8) {
                            Text("EV loss: \(CoachSolverWords.formatEVLossBB(loss))")
                                .font(.system(size: Metrics.textXS, weight: .semibold).monospacedDigit())
                                .foregroundStyle(loss <= 0.05 ? Palette.greenLight.color : Palette.goldLight.color)
                            if let pct = verdict.evLossPctOfPot {
                                Text("(\(Self.formatDecimal(pct))% of pot)")
                                    .kitFont(Metrics.textXS)
                                    .foregroundStyle(Palette.paperShade.text)
                            }
                        }
                        .accessibilityIdentifier("coach.verdict.evLoss")
                    }
                    Text(verdict.summary)
                        .foregroundStyle(Palette.mist.text)
                }
                .kitFont(Metrics.textS)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.ink.color, in: .rect(cornerRadius: 6))
                .accessibilityIdentifier("coach.verdict")
            }

            if !advice.principles.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(advice.principles.enumerated()), id: \.offset) { _, line in
                        Text("• \(line)")
                            .foregroundStyle(Palette.paper.color)
                    }
                }
                .kitFont(Metrics.textS)
            }

            if let solver = advice.solver {
                CoachSolverSection(solver: solver)
            } else {
                if let onExactSolve, advice.street != .preFlop {
                    Button {
                        Task { await onExactSolve() }
                    } label: {
                        Label(
                            solvingExact ? "Solving postflop spot…" : "Exact postflop solve (rivermind-solver)",
                            systemImage: "cpu"
                        )
                    }
                    .buttonStyle(.kit(.blue, small: true, wide: true))
                    .disabled(solvingExact)
                    .accessibilityIdentifier("coach.solver.run")
                }
                if let note = advice.solverNote {
                    Text(note)
                        .kitFont(Metrics.textXS)
                        .foregroundStyle(Palette.paperShade.text)
                        .accessibilityIdentifier("coach.solver.note")
                }
            }

            if let bot = advice.bot {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text(CoachWords.botHeading)
                            .foregroundStyle(Palette.goldLight.color)
                            .bold()
                        Spacer()
                        Text("\(bot.champion) (\(bot.depthUsed) bb)")
                            .foregroundStyle(Palette.paperShade.text)
                    }
                    .kitFont(Metrics.textS)

                    if bot.searched == true, let action = bot.searchAction {
                        HStack(spacing: 6) {
                            Tag(text: "Live search", colour: Palette.blueDeep, ink: Palette.blueLight)
                            Text("Chose \(action)" + (bot.searchSeconds.map { " (\(String(format: "%.2f", $0))s)" } ?? ""))
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.paper.color)
                        }
                        .accessibilityIdentifier("coach.liveSearch")
                    }

                    if bot.approximate, !bot.notes.isEmpty {
                        Text("Approximate: \(bot.notes.joined(separator: " "))")
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.gold.color)
                    } else if !bot.notes.isEmpty {
                        Text(bot.notes.joined(separator: " "))
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.paperShade.text)
                    }

                    if !bot.actions.isEmpty {
                        VStack(spacing: 6) {
                            ForEach(Array(bot.actions.enumerated()), id: \.offset) { _, item in
                                HStack(spacing: 8) {
                                    Text(item.label)
                                        .foregroundStyle(Palette.paper.color)
                                        .lineLimit(1)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                    ProbBar(probability: item.probability, colour: Palette.gold.color)
                                        .frame(width: 72, height: 10)
                                    Text(CoachWords.formatProb(item.probability))
                                        .foregroundStyle(Palette.goldLight.color)
                                        .frame(width: 38, alignment: .trailing)
                                }
                                .kitFont(Metrics.textS)
                            }
                        }
                    } else if let reason = bot.unavailableReason {
                        Text(reason)
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.paperShade.text)
                    }

                    Text(CoachWords.disclaimer)
                        .kitFont(Metrics.textXS)
                        .foregroundStyle(Palette.haze.text)

                    HStack(spacing: 8) {
                        Button("About the bots") { reading = server.url("/bots") }
                            .buttonStyle(.plain)
                            .underline()
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.goldLight.color)
                            .accessibilityIdentifier("coach.aboutBots")
                        if let report = bot.report, let url = ContentWords.reportURL(report) {
                            Text("·")
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.haze.text)
                            Button("Published evaluation") { reading = url }
                                .buttonStyle(.plain)
                                .underline()
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.goldLight.color)
                                .accessibilityIdentifier("coach.evaluation")
                        }
                    }
                }
                .padding(10)
                .kitFrame(.inset)
            } else {
                Text(CoachWords.disclaimer)
                    .kitFont(Metrics.textXS)
                    .foregroundStyle(Palette.haze.text)
            }
        }
        .sheet(item: $reading) { url in
            SafariView(url: url).ignoresSafeArea()
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("coach.card")
    }

    static func ratingColour(_ rating: CoachRating) -> Color {
        switch rating {
        case .solid: Palette.greenLight.color
        case .mixed: Palette.goldLight.color
        case .unusual: Palette.redLight.color
        default: Palette.paper.color
        }
    }

    static func gradeBackground(_ grade: String) -> RGB {
        switch grade.lowercased() {
        case "best", "good": Palette.greenDark
        case "inaccuracy": Palette.amber
        case "mistake", "blunder": Palette.redDark
        default: Palette.slate
        }
    }

    static func gradeInk(_ grade: String) -> RGB {
        switch grade.lowercased() {
        case "inaccuracy": Palette.ink
        default: Palette.paper
        }
    }

    static func formatDecimal(_ value: Double) -> String {
        value.truncatingRemainder(dividingBy: 1) == 0 ? String(Int(value)) : String(format: "%.1f", value)
    }
}

/// Exact `rivermind-solver` postflop solver breakdown (P15.3): per-action EV (chips & BB),
/// EV-loss in BB, solver frequencies, range-vs-range equity, interactive 13×13 range matrix,
/// and honest D-7 caveats (practice & replay ONLY).
struct CoachSolverSection: View {
    let solver: CoachSolverBreakdown
    @State private var showMatrix = true
    @State private var showCaveats = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Text("Exact postflop solver")
                    .kitFont(Metrics.textS, weight: .bold)
                    .foregroundStyle(Palette.goldLight.color)
                Tag(text: solver.engine, colour: Palette.blueDeep, ink: Palette.blueLight)
                Spacer()
                Tag(text: solver.actingPosition.uppercased(), colour: Palette.ink, ink: Palette.paper)
            }

            HStack(spacing: 8) {
                Text("\(solver.street.capitalized) · Pot \(CoachSolverWords.formatChips(solver.pot)) · Eff \(CoachSolverWords.formatChips(solver.effectiveStack))")
                Spacer()
                Text("\(solver.iterations) iters · \(CoachCardView.formatDecimal(solver.exploitabilityPctOfPot))% pot · \(solver.elapsedMs) ms")
            }
            .kitFont(Metrics.textXS)
            .foregroundStyle(Palette.paperShade.text)

            if let rangeEq = solver.rangeEquity {
                let oppEq = solver.opponentRangeEquity ?? max(0, 100 - rangeEq)
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("Range equity \(CoachCardView.formatDecimal(rangeEq))% vs \(CoachCardView.formatDecimal(oppEq))%")
                            .foregroundStyle(Palette.paper.color)
                        Spacer()
                        if let evBB = solver.rangeEvBB {
                            Text("Range EV \(CoachSolverWords.formatEVBB(evBB))")
                                .foregroundStyle(Palette.goldLight.color)
                        }
                    }
                    .kitFont(Metrics.textXS)
                    GeometryReader { geo in
                        let frac = CGFloat(min(1, max(0, rangeEq / 100)))
                        HStack(spacing: 0) {
                            Rectangle().fill(Palette.greenLight.color).frame(width: geo.size.width * frac)
                            Rectangle().fill(Palette.slate.color)
                        }
                        .clipShape(.rect(cornerRadius: 3))
                    }
                    .frame(height: 6)
                    if let eqr = solver.rangeEqr {
                        Text("Range equity realization (EQR): \(String(format: "%.2f", eqr))×")
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.paperShade.text)
                    }
                }
                .accessibilityIdentifier("coach.solver.rangeEquity")
            }

            if let hero = solver.hero {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text("Hero \(hero.cards) (\(hero.handClass))")
                            .bold()
                            .foregroundStyle(Palette.goldLight.color)
                        if !hero.madeHand.isEmpty {
                            Text("· \(hero.madeHand)")
                                .foregroundStyle(Palette.paper.color)
                        }
                        Spacer()
                        if let eq = hero.equity {
                            Text("Eq \(CoachCardView.formatDecimal(eq * 100))%")
                                .foregroundStyle(Palette.greenLight.color)
                        }
                    }
                    HStack(spacing: 10) {
                        if let evBB = hero.evBB, let evChips = hero.evChips {
                            Text("Combo EV \(CoachSolverWords.formatEVBB(evBB)) (\(CoachSolverWords.formatChips(evChips)) chips)")
                                .foregroundStyle(Palette.mist.text)
                        }
                        if let bestBB = hero.bestEvBB {
                            Text("Best \(CoachSolverWords.formatEVBB(bestBB))")
                                .foregroundStyle(Palette.goldLight.color)
                        }
                    }
                    if !hero.draws.isEmpty {
                        Text("Draws: \(hero.draws.joined(separator: ", "))")
                            .foregroundStyle(Palette.blueLight.color)
                    }
                }
                .kitFont(Metrics.textXS)
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.ink.color, in: .rect(cornerRadius: 6))
                .accessibilityIdentifier("coach.solver.hero")
            }

            if !solver.actions.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Per-action solver frequencies & EV")
                        .kitFont(Metrics.textXS, weight: .bold)
                        .foregroundStyle(Palette.paperShade.text)
                    ForEach(solver.actions) { action in
                        let freq = action.heroFrequency ?? action.rangeFrequency
                        let tint = Self.actionColour(action)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Circle().fill(tint).frame(width: 7, height: 7)
                                Text(action.label)
                                    .foregroundStyle(Palette.paper.color)
                                    .lineLimit(1)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                if let grade = action.grade {
                                    Tag(
                                        text: CoachSolverWords.gradeLabel(grade),
                                        colour: CoachCardView.gradeBackground(grade),
                                        ink: CoachCardView.gradeInk(grade))
                                }
                                ProbBar(probability: freq, colour: tint)
                                    .frame(width: 56, height: 9)
                                Text(CoachWords.formatProb(freq))
                                    .font(.system(size: Metrics.textXS, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(Palette.goldLight.color)
                                    .frame(width: 34, alignment: .trailing)
                            }
                            if action.heroEvBB != nil || action.heroEvChips != nil || action.heroEvLossBB != nil {
                                HStack(spacing: 8) {
                                    if let evBB = action.heroEvBB {
                                        Text("EV \(CoachSolverWords.formatEVBB(evBB))")
                                            .foregroundStyle(Palette.mist.text)
                                    }
                                    if let evChips = action.heroEvChips {
                                        Text("(\(CoachSolverWords.formatChips(evChips)) chips)")
                                            .foregroundStyle(Palette.paperShade.text)
                                    }
                                    Spacer()
                                    if let loss = action.heroEvLossBB {
                                        Text(loss <= 0.005 ? "Top EV" : "Loss \(CoachSolverWords.formatEVLossBB(loss))")
                                            .foregroundStyle(loss <= 0.05 ? Palette.greenLight.color : Palette.redLight.color)
                                    }
                                }
                                .font(.system(size: Metrics.textXS).monospacedDigit())
                            }
                        }
                        .accessibilityIdentifier("coach.solver.action.\(action.index)")
                    }
                }
            }

            if !solver.rangeMatrix.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Button {
                        showMatrix.toggle()
                    } label: {
                        HStack {
                            Label("13×13 range matrix", systemImage: "square.grid.3x3.fill")
                                .kitFont(Metrics.textXS, weight: .bold)
                                .foregroundStyle(Palette.goldLight.color)
                            Spacer()
                            Image(systemName: showMatrix ? "chevron.up" : "chevron.down")
                                .font(.caption)
                                .foregroundStyle(Palette.paperShade.text)
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("coach.solver.matrixToggle")

                    if showMatrix {
                        RangeMatrixView(
                            cells: solver.rangeMatrix,
                            actions: solver.actions,
                            heroHandClass: solver.hero?.handClass
                        )
                    }
                }
            }

            VStack(alignment: .leading, spacing: 4) {
                Button {
                    showCaveats.toggle()
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "info.circle")
                        Text("Solver scope & D-7 caveats (practice & replay only)")
                        Spacer()
                        Image(systemName: showCaveats ? "chevron.up" : "chevron.down")
                    }
                    .kitFont(Metrics.textXS)
                    .foregroundStyle(Palette.haze.text)
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("coach.solver.caveatsToggle")

                if showCaveats {
                    ForEach(Array(solver.caveats.enumerated()), id: \.offset) { _, line in
                        Text("• \(line)")
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.haze.text)
                    }
                    Text(CoachWords.practiceOnly)
                        .kitFont(Metrics.textXS)
                        .foregroundStyle(Palette.haze.text)
                }
            }
        }
        .padding(10)
        .kitFrame(.inset)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("coach.solver")
    }

    static func actionColour(_ action: CoachActionSummary) -> Color {
        let code = action.shortCode.lowercased()
        let label = action.label.lowercased()
        if code == "f" || label.hasPrefix("fold") { return Palette.haze.color }
        if code == "x" || code == "k" || label.hasPrefix("check") { return Palette.greenLight.color }
        if code == "c" || label.hasPrefix("call") { return Palette.blueLight.color }
        if code == "a" || label.contains("all-in") || label.contains("allin") { return Palette.redLight.color }
        return Palette.gold.color
    }
}

/// Interactive 13×13 range-matrix heatmap (P15.3): color-coded by dominant solver action
/// frequency with reach intensity and tappable cell detail.
struct RangeMatrixView: View {
    let cells: [RangeMatrixCell]
    let actions: [CoachActionSummary]
    var heroHandClass: String?

    @State private var selectedLabel: String?

    private var cellByCoord: [Int: RangeMatrixCell] {
        var map: [Int: RangeMatrixCell] = [:]
        for cell in cells {
            map[cell.row * 13 + cell.col] = cell
        }
        return map
    }

    private var activeCell: RangeMatrixCell? {
        if let selectedLabel, let match = cells.first(where: { $0.label == selectedLabel }) {
            return match
        }
        if let heroHandClass, let match = cells.first(where: { $0.label == heroHandClass }) {
            return match
        }
        return cells.first(where: { $0.reach > 0 })
    }

    var body: some View {
        let lookup = cellByCoord
        let inspected = activeCell
        VStack(alignment: .leading, spacing: 6) {
            if !actions.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(actions) { action in
                            HStack(spacing: 4) {
                                RoundedRectangle(cornerRadius: 2)
                                    .fill(CoachSolverSection.actionColour(action))
                                    .frame(width: 9, height: 9)
                                Text(action.label)
                                    .kitFont(Metrics.textXS)
                                    .foregroundStyle(Palette.paperShade.text)
                            }
                        }
                    }
                }
            }

            VStack(spacing: 1.5) {
                ForEach(0..<13, id: \.self) { row in
                    HStack(spacing: 1.5) {
                        ForEach(0..<13, id: \.self) { col in
                            let cell = lookup[row * 13 + col]
                            let label = cell?.label ?? CoachSolverWords.matrixLabel(row: row, col: col)
                            let isHero = heroHandClass == label
                            let isSelected = inspected?.label == label
                            Button {
                                selectedLabel = label
                            } label: {
                                Text(label)
                                    .font(.system(size: 7.5, weight: isHero || isSelected ? .bold : .medium))
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.5)
                                    .frame(maxWidth: .infinity)
                                    .aspectRatio(1, contentMode: .fit)
                                    .background(cellBackground(cell), in: .rect(cornerRadius: 2))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 2).strokeBorder(
                                            isSelected ? Palette.paper.color : isHero ? Palette.goldLight.color : .clear,
                                            lineWidth: isSelected ? 1.5 : 1)
                                    )
                                    .foregroundStyle((cell?.reach ?? 0) > 0.02 ? Palette.ink.color : Palette.haze.text)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("\(label), \(cell.map { "\($0.comboCount) combos" } ?? "not in range")")
                            .accessibilityIdentifier("coach.matrix.\(label)")
                        }
                    }
                }
            }

            if let cell = inspected {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) {
                        Text(cell.label)
                            .bold()
                            .foregroundStyle(Palette.goldLight.color)
                        Text("\(cell.comboCount) combos · Reach \(CoachWords.formatProb(cell.reach))")
                            .foregroundStyle(Palette.paperShade.text)
                        Spacer()
                        if let eq = cell.equity {
                            Text("Eq \(CoachCardView.formatDecimal(eq * 100))%")
                                .foregroundStyle(Palette.greenLight.color)
                        }
                        if let evBB = cell.evBB {
                            Text(CoachSolverWords.formatEVBB(evBB))
                                .foregroundStyle(Palette.paper.color)
                        }
                    }
                    if let freqs = cell.actionFreqs, !freqs.isEmpty {
                        HStack(spacing: 8) {
                            ForEach(Array(freqs.enumerated()), id: \.offset) { idx, freq in
                                if freq >= 0.01, idx < actions.count {
                                    let act = actions[idx]
                                    HStack(spacing: 3) {
                                        Circle()
                                            .fill(CoachSolverSection.actionColour(act))
                                            .frame(width: 6, height: 6)
                                        Text("\(act.label) \(CoachWords.formatProb(freq))")
                                            .foregroundStyle(Palette.mist.text)
                                    }
                                }
                            }
                        }
                    }
                }
                .kitFont(Metrics.textXS)
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.ink.color, in: .rect(cornerRadius: 6))
                .accessibilityIdentifier("coach.matrix.detail")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("coach.matrix")
    }

    private func cellBackground(_ cell: RangeMatrixCell?) -> Color {
        guard let cell, cell.reach > 0.01 else {
            return Palette.deepSlate.color
        }
        let intensity = min(1, max(0.28, cell.reach))
        if let idx = cell.dominantActionIndex, idx < actions.count {
            return CoachSolverSection.actionColour(actions[idx]).opacity(intensity)
        }
        return Palette.slate.color.opacity(intensity)
    }
}

private struct ProbBar: View {
    let probability: Double
    var colour: Color = Palette.gold.color

    var body: some View {
        let lit = max(probability > 0 ? 1 : 0, Int((min(1, max(0, probability)) * 10).rounded()))
        HStack(spacing: 2) {
            ForEach(0..<10, id: \.self) { index in
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(index < lit ? colour : Palette.deepSlate.color)
            }
        }
        .accessibilityHidden(true)
    }
}

/// Compact badge showing SM-2 spaced-repetition mastery status on a drill pack (P15.3).
struct DrillMasteryBadge: View {
    let progress: DrillProgressRecord

    var body: some View {
        if progress.isMastered {
            Tag(text: "Mastered · \(Int(progress.masteryScore.rounded()))%", colour: Palette.greenDark, ink: Palette.greenLight)
        } else if progress.attempts > 0 {
            Tag(
                text: progress.due ? "Due · \(Int(progress.masteryScore.rounded()))%" : "\(Int(progress.masteryScore.rounded()))%",
                colour: progress.due ? Palette.amber : Palette.slate,
                ink: progress.due ? Palette.ink : Palette.goldLight
            )
        } else {
            Tag(text: "New", colour: Palette.ink, ink: Palette.paperShade)
        }
    }
}

/// Practice-only live Strategy Coach sheet (P10.6, P15.3): Hint, auto-feedback toggle,
/// exact `rivermind-solver` postflop solver & 13×13 range matrix, local session accuracy,
/// Repeat/Next Drill, and all 10 strategy drill packs with persistent SM-2 mastery indicators.
struct CoachSheet: View {
    @Bindable var model: TableModel
    let table: TableConnection
    var server: Server = .live
    @State private var drillSeats: Int = 2
    @State private var drillStackBB: Int = 100
    @Environment(\.dismiss) private var dismiss

    private var drills: [DrillPackWithProgress] {
        model.drillProgress?.drills ?? StrategyDrillCatalog.all
    }

    var body: some View {
        NavigationStack {
            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: 14) {
                    if let setup = table.view?.setup {
                        Text("\(setup.label) · \(CoachWords.setupNote)")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.goldLight.color)
                    }

                    Toggle("Auto-feedback after each action", isOn: $model.liveCoach)
                        .tint(Palette.gold.color)
                        .foregroundStyle(Palette.paper.color)
                        .accessibilityIdentifier("coach.autoToggle")

                    HStack(spacing: 8) {
                        Button(model.coachLoading ? "Checking…" : "Hint") {
                            Task { await model.askCoach(actionIndex: nil) }
                        }
                        .buttonStyle(.kit(.blue, small: true, wide: true))
                        .disabled(table.view.map { !TableWords.myTurn($0) } ?? true || model.coachLoading)
                        .accessibilityIdentifier("coach.hint")

                        if let setup = table.view?.setup {
                            Button(setup.kind == .drill ? "Next drill" : "Repeat spot") {
                                Task { await repeatSpot(setup) }
                            }
                            .buttonStyle(.kit(.amber, small: true, wide: true))
                            .accessibilityIdentifier("coach.repeat")
                        }
                    }

                    if let error = model.coachError {
                        Text(error)
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.redLight.color)
                    }

                    if let advice = model.coachAdvice {
                        CoachCardView(advice: advice, server: server)
                    } else {
                        Text("Tap Hint on your turn, or enable auto-feedback to see exact postflop solver EV, 13×13 range matrices, and what RiverMind Hard plays after each decision.")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.mist.text)
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text(model.coachStats.summaryLine)
                                .kitFont(Metrics.textS)
                                .foregroundStyle(Palette.paperShade.text)
                            Spacer()
                            if model.coachStats.total > 0 {
                                Button("Reset") { model.resetCoachStats() }
                                    .buttonStyle(.kit(small: true))
                            }
                        }
                    }
                    .padding(.top, 4)

                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text("Strategy drills (10 packs)")
                                .kitFont(Metrics.textS, weight: .bold)
                                .foregroundStyle(Palette.goldLight.color)
                            Spacer()
                            if let summary = model.drillProgress?.summary {
                                Text("\(summary.masteredCount)/\(drills.count) mastered · \(summary.dueCount) due")
                                    .kitFont(Metrics.textXS)
                                    .foregroundStyle(Palette.paperShade.text)
                                    .accessibilityIdentifier("coach.drills.summary")
                            }
                        }

                        Picker("Seats", selection: $drillSeats) {
                            ForEach(PracticeFormat.seatCounts, id: \.self) { n in
                                Text("\(n)-max").tag(n)
                            }
                        }
                        .pickerStyle(.segmented)
                        .accessibilityIdentifier("coach.drills.seats")

                        Picker("Stack depth", selection: $drillStackBB) {
                            ForEach(PracticeFormat.stackBBs, id: \.self) { bb in
                                Text("\(bb) BB").tag(bb)
                            }
                        }
                        .pickerStyle(.segmented)
                        .accessibilityIdentifier("coach.drills.stack")

                        ForEach(drills) { drill in
                            let chosenSeats = StrategyDrillCatalog.resolvedSeats(for: drill, preferred: drillSeats)
                            let active = table.view?.setup?.drill?.rawValue == drill.id
                            Button {
                                Task {
                                    await model.startSetupExtended(
                                        PracticeSetupExtendedRequest(
                                            kind: .drill,
                                            bot: model.opponent,
                                            drill: drill.id,
                                            seats: chosenSeats,
                                            stackBB: drillStackBB
                                        ))
                                }
                            } label: {
                                VStack(alignment: .leading, spacing: 3) {
                                    HStack(spacing: 6) {
                                        Text(drill.title)
                                            .foregroundStyle(Palette.goldLight.color)
                                            .lineLimit(1)
                                        Spacer()
                                        DrillMasteryBadge(progress: drill.progress)
                                    }
                                    Text(drill.summary)
                                        .kitFont(Metrics.textXS)
                                        .foregroundStyle(Palette.mist.text)
                                    HStack(spacing: 8) {
                                        Text("\(chosenSeats)-max · \(drill.defaultStackBB < 20 ? "\(drill.defaultStackBB) BB" : "\(drillStackBB) BB")")
                                        if drill.progress.attempts > 0 {
                                            Text("· \(drill.progress.attempts) reps · streak \(drill.progress.streak)")
                                        }
                                    }
                                    .kitFont(Metrics.textXS)
                                    .foregroundStyle(Palette.paperShade.text)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .buttonStyle(.kit(chosen: active, small: true, wide: true))
                            .accessibilityIdentifier("coach.drill.\(drill.id)")
                        }
                    }
                    .padding(.top, 4)
                }
                .padding()
            }
            .navigationTitle(CoachWords.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("coach.done")
                }
            }
            .kitPage()
        }
        .task {
            if let currentSeats = table.view?.seats.count, PracticeFormat.seatCounts.contains(currentSeats) {
                drillSeats = currentSeats
            }
            await model.refreshDrillProgress()
        }
        .accessibilityIdentifier("coach.sheet")
    }

    private func repeatSpot(_ setup: PracticeSetup) async {
        if setup.kind == .replay, let handID = setup.sourceHandID, let idx = setup.sourceActionIndex {
            await model.startSetupExtended(
                PracticeSetupExtendedRequest(
                    kind: .replay, bot: model.opponent, handID: handID, actionIndex: idx))
        } else if setup.kind == .drill, let drill = setup.drill {
            let chosenSeats = drills.first(where: { $0.id == drill.rawValue })
                .map { StrategyDrillCatalog.resolvedSeats(for: $0, preferred: drillSeats) } ?? drillSeats
            await model.startSetupExtended(
                PracticeSetupExtendedRequest(
                    kind: .drill, bot: model.opponent, drill: drill.rawValue,
                    seats: chosenSeats, stackBB: drillStackBB))
        }
    }
}
