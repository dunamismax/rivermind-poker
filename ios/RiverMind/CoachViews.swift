import RiverMindKit
import SwiftUI

/// Renders strategy coaching for a single decision (P8.6, P10.6): basic-strategy
/// principles, pot odds / equity, optional verdict on the player's action, and
/// "What RiverMind Hard plays here" with an honest D-7 evaluation link.
struct CoachCardView: View {
    let advice: CoachAdvice
    var server: Server = .live
    @State private var reading: URL?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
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

            if let verdict = advice.verdict {
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text(CoachWords.ratingLabel(verdict.rating))
                            .bold()
                            .foregroundStyle(Self.ratingColour(verdict.rating))
                        Spacer()
                        Text("You played: \(verdict.label)")
                            .foregroundStyle(Palette.paperShade.text)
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
                                    ProbBar(probability: item.probability)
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

    private static func ratingColour(_ rating: CoachRating) -> Color {
        switch rating {
        case .solid: Palette.greenLight.color
        case .mixed: Palette.goldLight.color
        case .unusual: Palette.redLight.color
        default: Palette.paper.color
        }
    }

    private static func formatDecimal(_ value: Double) -> String {
        value.truncatingRemainder(dividingBy: 1) == 0 ? String(Int(value)) : String(format: "%.1f", value)
    }
}

private struct ProbBar: View {
    let probability: Double

    var body: some View {
        let lit = max(probability > 0 ? 1 : 0, Int((min(1, max(0, probability)) * 10).rounded()))
        HStack(spacing: 2) {
            ForEach(0..<10, id: \.self) { index in
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(index < lit ? Palette.gold.color : Palette.deepSlate.color)
            }
        }
        .accessibilityHidden(true)
    }
}

/// Practice-only live Strategy Coach sheet (P10.6): Hint, auto-feedback toggle,
/// local session accuracy summary, Repeat/Next Drill and focused drill switcher.
struct CoachSheet: View {
    @Bindable var model: TableModel
    let table: TableConnection
    var server: Server = .live
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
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
                        Text("Tap Hint on your turn, or enable auto-feedback to see basic-strategy principles and what RiverMind Hard plays after each decision.")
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
                        Text("Focused drills")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.goldLight.color)
                        ForEach(CoachWords.drills) { drill in
                            Button {
                                Task {
                                    await model.startSetup(
                                        PracticeSetupRequest(kind: .drill, bot: model.opponent, drill: drill.kind))
                                }
                            } label: {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(drill.title).foregroundStyle(Palette.goldLight.color)
                                    Text(drill.summary)
                                        .kitFont(Metrics.textXS)
                                        .foregroundStyle(Palette.mist.text)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .buttonStyle(.kit(chosen: table.view?.setup?.drill == drill.kind, small: true, wide: true))
                            .accessibilityIdentifier("coach.drill.\(drill.kind.rawValue)")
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
        .accessibilityIdentifier("coach.sheet")
    }

    private func repeatSpot(_ setup: PracticeSetup) async {
        if setup.kind == .replay, let handID = setup.sourceHandID, let idx = setup.sourceActionIndex {
            await model.startSetup(
                PracticeSetupRequest(kind: .replay, bot: model.opponent, handID: handID, actionIndex: idx))
        } else if setup.kind == .drill, let drill = setup.drill {
            await model.startSetup(
                PracticeSetupRequest(kind: .drill, bot: model.opponent, drill: drill))
        }
    }
}
