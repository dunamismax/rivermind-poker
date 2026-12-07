import Charts
import RiverMindKit
import SwiftUI

// Leaderboards and analytics (P11.3), friends, profiles and invites to tables (P11.4), as
// the site's `/leaderboard`, `/stats`, `/friends` and `/player` have them. The graph is
// Swift Charts, Apple's own: no third-party SDK (Q-6).

/// Your analytics (P11.3, P15.2): filtered stats, All-in EV & blue/red line interactive
/// Swift Charts with crosshair scrubbing, 10 expanded leak metrics, HU vs ring positional
/// split, tappable biggest pots, tournament history, and milestones.
struct AnalyticsView: View {
    let lobby: LobbyModel
    let table: TableConnection
    @State private var analytics = Loaded<DeepAnalyticsResponse>()
    @State private var leakFinder = Loaded<LeakFinderResponse>()
    @State private var tournamentHistory = Loaded<TournamentHistoryResponse>()
    @State private var handsModel: HandsModel
    @State private var filter = StatsFilterQuery()
    @State private var inBigBlinds = false
    @State private var visibleSeries: Set<GraphSeries> = [.net, .ev]
    @State private var selectedHand: Int?
    @State private var positionSplit: PositionSplit = .all
    @Environment(\.dismiss) private var dismiss

    init(lobby: LobbyModel, table: TableConnection) {
        self.lobby = lobby
        self.table = table
        _handsModel = State(initialValue: HandsModel(client: lobby.client))
    }

    var body: some View {
        List {
            filtersSection
            if let error = analytics.error {
                Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
            }
            if let a = analytics.value {
                Section {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(AnalyticsWords.note).font(.footnote).foregroundStyle(Palette.haze.text)
                        if let practice = StatsWords.practiceLine(a.stats) {
                            Text(practice)
                                .font(.footnote)
                                .foregroundStyle(Palette.mist.text)
                                .accessibilityIdentifier("analytics.practiceLine")
                        }
                    }
                }
                StatsSection(stats: a.stats)
                leakFinderSection
                if a.stats.hands > 0 {
                    evSection(a)
                    graph(a)
                    figures(a)
                    leaks(a)
                    positions(a)
                    streets(a)
                    pots(a)
                } else if !filter.isEmpty {
                    Section {
                        Text("No wallet hands match the selected filters.")
                            .foregroundStyle(Palette.mist.text)
                            .accessibilityIdentifier("analytics.emptyFiltered")
                    }
                }
                if let history = tournamentHistory.value {
                    if let summary = TournamentWords.trophies(history.trophies) {
                        TournamentTrophiesSection(
                            trophies: history.trophies, summary: summary, identifierPrefix: "analytics.trophies")
                    }
                    if !history.results.isEmpty {
                        TournamentHistorySection(
                            results: history.results, identifierPrefix: "analytics.tournaments")
                    }
                }
                badges(a)
            } else if analytics.error == nil {
                ProgressView()
            }
        }
        .navigationTitle(AnalyticsWords.title)
        .scrollContentBackground(.hidden)
        .kitPage()
        .task(id: filter) {
            selectedHand = nil
            await loadAnalytics()
            await loadLeaks()
        }
        .task {
            await loadTournamentHistory()
        }
        .refreshable {
            await loadAnalytics()
            await loadLeaks()
            await loadTournamentHistory()
        }
        .accessibilityIdentifier("analytics")
    }

    private func loadAnalytics() async {
        let query = filter
        await analytics.run { try await lobby.client.deepAnalytics(filter: query) }
    }

    private func loadLeaks() async {
        let query = filter
        await leakFinder.run { try await lobby.client.analyticsLeaks(filter: query) }
    }

    @ViewBuilder private var leakFinderSection: some View {
        if let result = leakFinder.value {
            Section {
                if !result.sufficientSample {
                    let remaining = max(0, result.minSampleHands - result.handsAnalyzed)
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Need \(result.minSampleHands) wallet hands for automated leak detection (\(result.handsAnalyzed) analyzed so far).")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.mist.text)
                        ProgressView(value: Double(min(result.handsAnalyzed, result.minSampleHands)), total: Double(max(1, result.minSampleHands)))
                            .tint(Palette.gold.color)
                        if remaining > 0 {
                            Text("Play \(remaining) more competitive hands to see your top 3 leaks vs winning baselines.")
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.paperShade.text)
                        }
                    }
                    .padding(.vertical, 2)
                    .accessibilityIdentifier("analytics.leakFinder.insufficient")
                } else if result.leaks.isEmpty {
                    Label(
                        "No major leaks detected across \(result.handsAnalyzed) hands vs winning baselines.",
                        systemImage: "checkmark.seal.fill"
                    )
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.greenLight.color)
                    .accessibilityIdentifier("analytics.leakFinder.clean")
                } else {
                    ForEach(result.leaks) { leak in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 6) {
                                Tag(
                                    text: leak.severity.label,
                                    colour: leakSeverityBackground(leak.severity),
                                    ink: leakSeverityInk(leak.severity))
                                Text(leak.title)
                                    .kitFont(Metrics.textS, weight: .bold)
                                    .foregroundStyle(Palette.paper.color)
                                Spacer()
                            }
                            HStack(spacing: 8) {
                                Text("Yours: \(leak.observedFormatted)")
                                    .foregroundStyle(Palette.goldLight.color)
                                Text("Baseline: \(leak.baselineFormatted)")
                                    .foregroundStyle(Palette.paperShade.text)
                            }
                            .font(.system(size: Metrics.textXS, weight: .semibold).monospacedDigit())
                            Text(leak.explanation)
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.mist.text)
                            if !leak.recommendedDrills.isEmpty {
                                ScrollView(.horizontal, showsIndicators: false) {
                                    HStack(spacing: 6) {
                                        ForEach(leak.recommendedDrills, id: \.self) { drillID in
                                            Button {
                                                Task {
                                                    await lobby.startPracticeSetupExtended(
                                                        PracticeSetupExtendedRequest(kind: .drill, drill: drillID),
                                                        on: table)
                                                    dismiss()
                                                }
                                            } label: {
                                                Label("Drill: \(StrategyDrillCatalog.title(for: drillID))", systemImage: "play.fill")
                                            }
                                            .buttonStyle(.kit(.blue, small: true))
                                            .disabled(lobby.busy != nil)
                                            .accessibilityIdentifier("analytics.leak.drill.\(leak.id).\(drillID)")
                                        }
                                    }
                                    .padding(.vertical, 2)
                                }
                            }
                        }
                        .padding(.vertical, 4)
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier("analytics.leak.\(leak.id)")
                    }
                }
            } header: {
                Text("Leak finder")
            } footer: {
                Text("Compares your competitive metrics against winning baselines and suggests targeted strategy drills.")
            }
            .accessibilityIdentifier("analytics.leakFinder")
        }
    }

    private func leakSeverityBackground(_ severity: LeakSeverity) -> RGB {
        switch severity {
        case .high: Palette.redDark
        case .medium: Palette.amber
        default: Palette.slate
        }
    }

    private func leakSeverityInk(_ severity: LeakSeverity) -> RGB {
        switch severity {
        case .medium: Palette.ink
        default: Palette.paper
        }
    }

    private func loadTournamentHistory() async {
        await tournamentHistory.run { try await lobby.client.tournamentHistory() }
    }

    private var filtersSection: some View {
        Section {
            Picker("Window", selection: $filter.window) {
                ForEach(StatsWindow.allCases) { w in
                    Text(w.label).tag(w)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("analytics.filter.window")

            Picker("Table size", selection: $filter.size) {
                ForEach(StatsSizeFilter.allCases) { s in
                    Text(s.label).tag(s)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("analytics.filter.size")

            Picker("Opponents", selection: $filter.opponents) {
                ForEach(StatsOpponentsFilter.allCases) { opp in
                    Text(opp.label).tag(opp)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("analytics.filter.opponents")

            Picker("Stakes", selection: $filter.stakes) {
                Text("All stakes").tag("")
                ForEach(DeepAnalyticsWords.stakesOptions(from: lobby.config), id: \.self) { option in
                    Text(option).tag(option)
                }
            }
            .accessibilityIdentifier("analytics.filter.stakes")

            if !filter.isEmpty {
                Button("Reset filters") {
                    filter = StatsFilterQuery()
                }
                .foregroundStyle(Palette.goldLight.color)
                .accessibilityIdentifier("analytics.filter.reset")
            }
        } header: {
            Text("Filters")
        }
    }

    private func evSection(_ a: DeepAnalyticsResponse) -> some View {
        Section {
            ForEach(DeepAnalyticsWords.evLines(a, inBigBlinds: inBigBlinds), id: \.key) { line in
                LabeledContent(line.label) {
                    Text(line.value)
                        .foregroundStyle(evColor(for: line.key, value: line.value))
                        .monospacedDigit()
                }
                .accessibilityHint(line.about)
                .accessibilityIdentifier("analytics.\(line.key)")
            }
        } header: {
            Text("EV & showdown split")
        }
    }

    private func evColor(for key: String, value: String) -> Color {
        switch key {
        case "all_in_ev", "all_in_ev_bb_per_100": return Palette.goldLight.color
        case "showdown_net": return Palette.blueLight.color
        case "non_showdown_net": return Palette.redLight.color
        default: return value.hasPrefix("-") ? Palette.redLight.color : Palette.greenLight.color
        }
    }

    private func figures(_ a: DeepAnalyticsResponse) -> some View {
        Section {
            ForEach(AnalyticsWords.lines(a.base), id: \.key) { line in
                LabeledContent(line.label, value: line.value)
                    .accessibilityHint(line.about)
                    .accessibilityIdentifier("analytics.\(line.key)")
            }
        } header: {
            Text("Core figures")
        }
    }

    private func leaks(_ a: DeepAnalyticsResponse) -> some View {
        Section {
            ForEach(DeepAnalyticsWords.leakLines(a), id: \.key) { line in
                LabeledContent(line.label, value: line.value)
                    .accessibilityHint(line.about)
                    .accessibilityIdentifier("analytics.\(line.key)")
            }
        } header: {
            Text("Leak metrics")
        }
    }

    private func seriesColor(_ series: GraphSeries, netUp: Bool) -> Color {
        switch series {
        case .net: netUp ? Palette.greenLight.color : Palette.redLight.color
        case .ev: Palette.gold.color
        case .showdown: Palette.blueLight.color
        case .nonShowdown: Palette.redLight.color
        }
    }

    private func toggleSeries(_ series: GraphSeries) {
        if visibleSeries.contains(series) {
            if visibleSeries.count > 1 { visibleSeries.remove(series) }
        } else {
            visibleSeries.insert(series)
        }
    }

    private func graph(_ a: DeepAnalyticsResponse) -> some View {
        let netUp = (a.graph.last.map { inBigBlinds ? $0.bb : Double($0.net) } ?? 0) >= 0
        let netColor = seriesColor(.net, netUp: netUp)
        let scrubbed = selectedHand.flatMap { DeepAnalyticsWords.nearestPoint(in: a.graph, to: $0) }
        let inspected = scrubbed ?? a.graph.last

        return Section {
            Picker("Show", selection: $inBigBlinds) {
                Text(AnalyticsWords.graphChips).tag(false)
                Text(AnalyticsWords.graphBB).tag(true)
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("analytics.graph.unit")

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(GraphSeries.allCases) { series in
                        let on = visibleSeries.contains(series)
                        let color = seriesColor(series, netUp: netUp)
                        Button {
                            toggleSeries(series)
                        } label: {
                            HStack(spacing: 5) {
                                Circle()
                                    .fill(color)
                                    .frame(width: 7, height: 7)
                                Text(series.label)
                                    .font(.system(size: Metrics.textXS, weight: .semibold))
                            }
                            .padding(.horizontal, 9)
                            .padding(.vertical, 5)
                            .background(
                                on ? Palette.slate.color : Palette.ink.color.opacity(0.6),
                                in: .capsule)
                            .overlay(
                                Capsule().strokeBorder(
                                    on ? color : Palette.dusk.color.opacity(0.5),
                                    lineWidth: on ? 1.5 : 1))
                            .foregroundStyle(on ? Palette.paper.color : Palette.haze.text)
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .accessibilityIdentifier("analytics.series.\(series.rawValue)")
                    }
                }
                .padding(.vertical, 2)
            }

            if let point = inspected {
                VStack(alignment: .leading, spacing: 3) {
                    Text(scrubbed != nil ? "Hand #\(point.hand)" : "Through \(point.hand) hands · drag to inspect")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(Palette.haze.text)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 10) {
                            ForEach(GraphSeries.allCases.filter { visibleSeries.contains($0) }) { series in
                                let val = series.value(of: point, inBigBlinds: inBigBlinds)
                                Text("\(series.label) \(DeepAnalyticsWords.seriesValue(val, inBigBlinds: inBigBlinds))")
                                    .font(.caption.weight(.semibold).monospacedDigit())
                                    .foregroundStyle(seriesColor(series, netUp: netUp))
                            }
                        }
                    }
                }
                .accessibilityIdentifier("analytics.graph.readout")
            }

            Chart {
                RuleMark(y: .value("Even", 0))
                    .foregroundStyle(Palette.dusk.color)

                if visibleSeries.contains(.net) {
                    ForEach(a.graph) { point in
                        AreaMark(
                            x: .value("Hands", point.hand),
                            yStart: .value("Even", 0),
                            yEnd: .value("Net", GraphSeries.net.value(of: point, inBigBlinds: inBigBlinds))
                        )
                        .foregroundStyle(
                            LinearGradient(
                                colors: [netColor.opacity(0.24), netColor.opacity(0.02)],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                    }
                    ForEach(a.graph) { point in
                        LineMark(
                            x: .value("Hands", point.hand),
                            y: .value("Net", GraphSeries.net.value(of: point, inBigBlinds: inBigBlinds)),
                            series: .value("Series", "Net")
                        )
                        .foregroundStyle(netColor)
                        .lineStyle(StrokeStyle(lineWidth: 2))
                    }
                }

                if visibleSeries.contains(.ev) {
                    ForEach(a.graph) { point in
                        LineMark(
                            x: .value("Hands", point.hand),
                            y: .value("All-in EV", GraphSeries.ev.value(of: point, inBigBlinds: inBigBlinds)),
                            series: .value("Series", "All-in EV")
                        )
                        .foregroundStyle(Palette.gold.color)
                        .lineStyle(StrokeStyle(lineWidth: 2, dash: [5, 3]))
                    }
                }

                if visibleSeries.contains(.showdown) {
                    ForEach(a.graph) { point in
                        LineMark(
                            x: .value("Hands", point.hand),
                            y: .value("Showdown", GraphSeries.showdown.value(of: point, inBigBlinds: inBigBlinds)),
                            series: .value("Series", "Showdown")
                        )
                        .foregroundStyle(Palette.blueLight.color)
                        .lineStyle(StrokeStyle(lineWidth: 1.75))
                    }
                }

                if visibleSeries.contains(.nonShowdown) {
                    ForEach(a.graph) { point in
                        LineMark(
                            x: .value("Hands", point.hand),
                            y: .value("Non-showdown", GraphSeries.nonShowdown.value(of: point, inBigBlinds: inBigBlinds)),
                            series: .value("Series", "Non-showdown")
                        )
                        .foregroundStyle(Palette.redLight.color)
                        .lineStyle(StrokeStyle(lineWidth: 1.75))
                    }
                }

                if let point = scrubbed {
                    RuleMark(x: .value("Selected", point.hand))
                        .foregroundStyle(Palette.paper.color.opacity(0.55))
                        .lineStyle(StrokeStyle(lineWidth: 1, dash: [3, 3]))

                    ForEach(GraphSeries.allCases.filter { visibleSeries.contains($0) }) { series in
                        PointMark(
                            x: .value("Selected", point.hand),
                            y: .value(series.label, series.value(of: point, inBigBlinds: inBigBlinds))
                        )
                        .foregroundStyle(seriesColor(series, netUp: netUp))
                        .symbolSize(42)
                    }
                }
            }
            .chartXSelection(value: $selectedHand)
            .frame(height: 220)
            .accessibilityIdentifier("analytics.graph")
        } header: {
            Text(AnalyticsWords.graphTitle)
        }
    }

    private func positions(_ a: DeepAnalyticsResponse) -> some View {
        let selectedPositions = DeepAnalyticsWords.positions(of: a, split: positionSplit)
        return Section {
            Picker("Format", selection: $positionSplit) {
                ForEach(PositionSplit.allCases) { split in
                    Text(split.label).tag(split)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("analytics.positions.split")

            let rows = DeepAnalyticsWords.positionRows(selectedPositions)
            if rows.allSatisfy({ $0.hands == "0" }) {
                Text("No hands in this format yet.")
                    .font(.footnote)
                    .foregroundStyle(Palette.haze.text)
            } else {
                ForEach(rows, id: \.position) { row in
                    LabeledContent(row.name) {
                        Text("\(row.hands) hands · VPIP \(row.vpip) · PFR \(row.pfr) · \(row.bb) BB/100")
                            .font(.footnote)
                            .monospacedDigit()
                    }
                }
            }
        } header: {
            Text(AnalyticsWords.positionsTitle)
        } footer: {
            Text("Heads-up separates 2-player BTN from 3–9 seat ring BTN.")
        }
    }

    private func streets(_ a: DeepAnalyticsResponse) -> some View {
        Section {
            ForEach(DeepAnalyticsWords.streetRows(a), id: \.street) { row in
                LabeledContent(row.name) {
                    Text("seen \(row.seen) · AF \(row.af) · AFq \(row.afq)")
                        .font(.footnote)
                        .monospacedDigit()
                }
            }
            ForEach(AnalyticsWords.streakLines(a.streaks), id: \.self) { Text($0).font(.footnote) }
        } header: {
            Text(AnalyticsWords.streetsTitle)
        }
    }

    private func pots(_ a: DeepAnalyticsResponse) -> some View {
        Section {
            if a.biggestPots.isEmpty { Text(AnalyticsWords.noPots) }
            ForEach(a.biggestPots, id: \.handID) { pot in
                NavigationLink {
                    HandDetailView(lobby: lobby, table: table, model: handsModel, handID: pot.handID)
                } label: {
                    Text(AnalyticsWords.potLine(pot: pot.pot, net: pot.net, bigBlind: pot.bigBlind))
                        .foregroundStyle(Palette.greenLight.color)
                }
                .accessibilityIdentifier("analytics.pot.\(pot.handID)")
            }
        } header: {
            Text(AnalyticsWords.potsTitle)
        }
    }

    private func badges(_ a: DeepAnalyticsResponse) -> some View {
        Section {
            ForEach(a.badges, id: \.key) { badge in
                Label {
                    VStack(alignment: .leading) {
                        Text(badge.title).foregroundStyle(badge.earned ? Palette.goldLight.color : Palette.haze.text)
                        Text(badge.about).font(.footnote)
                    }
                } icon: {
                    Image(systemName: badge.earned ? "star.fill" : "star")
                }
                .accessibilityValue(badge.earned ? "Earned" : "Not yet")
            }
        } header: {
            Text(AnalyticsWords.badgesTitle)
        } footer: {
            Text(AnalyticsWords.badgesNote)
        }
    }
}

/// The leaderboards (P11.3).
struct LeaderboardView: View {
    let lobby: LobbyModel
    @State private var model: LeaderboardModel

    init(lobby: LobbyModel) {
        self.lobby = lobby
        _model = State(initialValue: LeaderboardModel(client: lobby.client))
    }

    var body: some View {
        @Bindable var model = model
        List {
            Section {
                Picker("Period", selection: $model.period) {
                    ForEach(LeaderboardPeriod.known, id: \.self) { Text(AnalyticsWords.periodLabel($0)).tag($0) }
                }
                .pickerStyle(.segmented)
                Picker("Rank by", selection: $model.rank) {
                    ForEach(LeaderboardRank.known, id: \.self) { Text(AnalyticsWords.rankLabel($0)).tag($0) }
                }
                .pickerStyle(.segmented)
            } footer: {
                Text(AnalyticsWords.leaderboardNote)
            }
            if let error = model.board.error {
                Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
            }
            if let board = model.board.value {
                Section {
                    Text(AnalyticsWords.youLine(board.you, rank: board.rank))
                        .accessibilityIdentifier("leaderboard.you")
                }
                Section {
                    if board.entries.isEmpty { Text(AnalyticsWords.noEntries) }
                    ForEach(board.entries, id: \.place) { entry in
                        NavigationLink {
                            PlayerProfileView(lobby: lobby, name: entry.name)
                        } label: {
                            LabeledContent {
                                Text(AnalyticsWords.entryValue(net: entry.net, bbPer100: entry.bbPer100, rank: board.rank))
                            } label: {
                                Text("\(entry.place). \(entry.name)\(entry.you ? " (you)" : "")")
                                    .foregroundStyle(entry.you ? Palette.goldLight.color : Palette.paper.text)
                            }
                        }
                    }
                } footer: {
                    Text("A player needs \(board.minHands) hands in this period to be listed.")
                }
                if board.pages > 1 {
                    Section {
                        HStack {
                            Button("Previous") { Task { await model.loadBoard(page: board.page - 1) } }
                                .disabled(board.page <= 1)
                            Spacer()
                            Text("Page \(board.page) of \(board.pages)").font(.footnote)
                            Spacer()
                            Button("Next") { Task { await model.loadBoard(page: board.page + 1) } }
                                .disabled(board.page >= board.pages)
                        }
                        .buttonStyle(.borderless)
                    }
                }
            }
            tournamentBoardSection
        }
        .navigationTitle(AnalyticsWords.leaderboardTitle)
        .scrollContentBackground(.hidden)
        .kitPage()
        .disabled(model.board.busy)
        .task(id: "\(model.period.rawValue) \(model.rank.rawValue)") { await model.loadBoard() }
        .task(id: model.period) { await model.loadTournaments() }
        .refreshable { await model.load(page: model.board.value?.page ?? 1) }
        .accessibilityIdentifier("leaderboard")
    }

    /// The tournament leaderboard (P11.6), mirroring `TournamentBoard.svelte` for the selected period.
    private var tournamentBoardSection: some View {
        Section {
            if let error = model.tournaments.error {
                Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
            } else if let tournaments = model.tournaments.value {
                if tournaments.entries.isEmpty {
                    Text(TournamentWords.boardEmpty)
                        .foregroundStyle(Palette.paperShade.text)
                        .accessibilityIdentifier("leaderboard.tournaments.empty")
                }
                ForEach(tournaments.entries, id: \.rank) { entry in
                    NavigationLink {
                        PlayerProfileView(lobby: lobby, name: entry.name)
                    } label: {
                        LabeledContent {
                            Text(TournamentWords.signed(entry.net))
                                .foregroundStyle(entry.net >= 0 ? Palette.greenLight.color : Palette.redLight.color)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("\(entry.rank). \(entry.name)\(entry.you ? " (you)" : "")")
                                    .foregroundStyle(entry.you ? Palette.goldLight.color : Palette.paper.text)
                                Text(TournamentWords.boardRecord(wins: entry.wins, played: entry.played))
                                    .font(.footnote)
                                    .foregroundStyle(Palette.haze.text)
                            }
                        }
                    }
                    .accessibilityIdentifier("leaderboard.tournaments.entry.\(entry.rank)")
                }
            } else {
                ProgressView()
            }
        } header: {
            Text(TournamentWords.boardTitle)
                .accessibilityIdentifier("leaderboard.tournaments.title")
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                Text(TournamentWords.boardNote)
                if let tournaments = model.tournaments.value, !tournaments.listed {
                    Text(TournamentWords.boardUnlisted)
                }
            }
        }
    }
}

/// Friends and invites to their tables (P11.4, P14.2): inline Accept/Decline buttons on
/// incoming requests, 1-click Watch/Join when seated at a public table, and direct profile CTA.
struct FriendsView: View {
    let lobby: LobbyModel
    let table: TableConnection
    @State private var model: FriendsModel
    @State private var selectedProfile: String?
    @Environment(\.dismiss) private var dismiss
    @Environment(MultiTableSession.self) private var multiTable: MultiTableSession?
    @Environment(PlayerNotesStore.self) private var notes: PlayerNotesStore?

    init(lobby: LobbyModel, table: TableConnection) {
        self.lobby = lobby
        self.table = table
        _model = State(initialValue: FriendsModel(client: lobby.client))
    }

    var body: some View {
        @Bindable var model = model
        List {
            Section {
                Text(FriendWords.note).font(.footnote)
                if let unable = model.list.value?.unable {
                    Text(unable).foregroundStyle(Palette.paper.text)
                } else if model.list.value != nil {
                    TextField("Username", text: $model.name)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.send)
                        .onSubmit { Task { await model.add() } }
                        .accessibilityIdentifier("friends.name")
                    Button("Add friend") { Task { await model.add() } }
                        .disabled(model.name.trimmingCharacters(in: .whitespaces).isEmpty)
                        .accessibilityIdentifier("friends.add")
                }
                if let notice = model.notice { Text(notice).foregroundStyle(Palette.paper.text) }
                if let error = model.list.error {
                    Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
                }
            }
            if let invites = model.list.value?.invites, !invites.isEmpty {
                Section {
                    ForEach(invites, id: \.code) { invite in
                        VStack(alignment: .leading, spacing: 6) {
                            Text(FriendWords.inviteText(invite))
                            HStack {
                                Button("Join") {
                                    Task {
                                        await lobby.openInvite(invite.code)
                                        dismiss()
                                    }
                                }
                                Spacer()
                                Button("Dismiss") { Task { await model.dismiss(invite) } }
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                } header: {
                    Text(FriendWords.invitesTitle)
                }
            }
            if let list = model.list.value, list.unable == nil {
                Section {
                    if list.friends.isEmpty { Text(FriendWords.none) }
                    ForEach(list.friends) { friend in
                        friendRow(friend)
                            .swipeActions {
                                Button(
                                    friend.status == .friends
                                        ? "Remove" : friend.status == .incoming ? "Decline" : "Cancel",
                                    role: .destructive
                                ) {
                                    Task { await model.remove(friend) }
                                }
                                if friend.status == .incoming {
                                    Button("Accept") { Task { await model.accept(friend) } }
                                        .tint(Palette.green.color)
                                }
                            }
                    }
                } footer: {
                    Text("Tap Profile to view stats, Watch / Join to open a friend’s public table, or swipe to remove.")
                }
            }
        }
        .navigationTitle(FriendWords.title)
        .navigationDestination(item: $selectedProfile) { name in
            PlayerProfileView(lobby: lobby, name: name)
        }
        .scrollContentBackground(.hidden)
        .kitPage()
        .disabled(model.list.busy)
        .task { await loadAndRemember() }
        .refreshable { await loadAndRemember() }
        .accessibilityIdentifier("friends")
    }

    private func loadAndRemember() async {
        await model.load()
        if let friends = model.list.value?.friends {
            notes?.remember(friends: friends)
        }
    }

    private func openFriendTable(_ tableID: String) {
        if let multiTable {
            multiTable.openOrFocus(tableID)
        } else {
            table.follow(tableID)
        }
        dismiss()
    }

    @ViewBuilder
    private func friendRow(_ friend: FriendEntry) -> some View {
        let noteTag = notes?.note(forRef: friend.ref)?.tag
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 8) {
                Button {
                    selectedProfile = friend.name
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            if let noteTag {
                                Circle()
                                    .fill(noteTag.color.color)
                                    .frame(width: 8, height: 8)
                                    .accessibilityLabel("Tagged \(noteTag.label)")
                            }
                            Text(friend.name)
                                .foregroundStyle(Palette.paper.color)
                        }
                        Text(FriendWords.friendLine(friend.base))
                            .font(.footnote)
                            .foregroundStyle(
                                friend.presence == .online || friend.presence == .playing
                                    ? Palette.greenLight.color : Palette.haze.text)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                Button {
                    selectedProfile = friend.name
                } label: {
                    Label("Profile", systemImage: "person.crop.circle")
                        .font(.footnote.weight(.semibold))
                }
                .buttonStyle(.borderless)
                .foregroundStyle(Palette.goldLight.color)
                .accessibilityIdentifier("friends.profile.\(friend.ref)")
            }

            if friend.status == .incoming {
                HStack(spacing: 10) {
                    Button("Accept") {
                        Task { await model.accept(friend) }
                    }
                    .buttonStyle(.kit(.green, small: true))
                    .accessibilityIdentifier("friends.accept.\(friend.ref)")

                    Button("Decline") {
                        Task { await model.remove(friend) }
                    }
                    .buttonStyle(.kit(.red, small: true))
                    .accessibilityIdentifier("friends.decline.\(friend.ref)")
                }
            } else if friend.status == .friends, let tableID = friend.tableID {
                HStack(spacing: 10) {
                    Button {
                        openFriendTable(tableID)
                    } label: {
                        Label("Watch / Join", systemImage: "eye")
                    }
                    .buttonStyle(.kit(.amber, small: true))
                    .accessibilityIdentifier("friends.watch.\(friend.ref)")
                }
            } else if friend.status == .outgoing {
                HStack(spacing: 10) {
                    Button("Cancel request") {
                        Task { await model.remove(friend) }
                    }
                    .buttonStyle(.kit(.slate, small: true))
                    .accessibilityIdentifier("friends.cancel.\(friend.ref)")
                }
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("friends.row.\(friend.ref)")
    }
}

/// A player's public profile (P11.4).
struct PlayerProfileView: View {
    let lobby: LobbyModel
    @State private var model: PlayerProfileModel

    init(lobby: LobbyModel, name: String) {
        self.lobby = lobby
        _model = State(initialValue: PlayerProfileModel(client: lobby.client, name: name))
    }

    var body: some View {
        List {
            if let error = model.profile.error {
                Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
            }
            if let profile = model.profile.value {
                Section {
                    if let since = profile.since {
                        LabeledContent("Playing since") {
                            Text(Date(timeIntervalSince1970: since), format: .dateTime.year().month())
                        }
                    }
                    if let stats = profile.stats {
                        let shown = StatsResponse(
                            hands: stats.hands, net: 0, vpip: stats.vpip, pfr: stats.pfr, bbPer100: stats.bbPer100,
                            practiceHands: 0)
                        ForEach(StatsWords.lines(shown).filter { $0.key != .net }, id: \.key) { line in
                            LabeledContent(line.label, value: line.value)
                        }
                    } else {
                        Text(FriendWords.hidden)
                    }
                    if let mutual = FriendWords.mutualLine(profile) { Text(mutual) }
                }
                if let trophies = profile.trophies, let summary = TournamentWords.trophies(trophies) {
                    TournamentTrophiesSection(trophies: trophies, summary: summary, identifierPrefix: "player.trophies")
                }
                if !profile.badges.isEmpty {
                    Section {
                        ForEach(profile.badges, id: \.key) { badge in
                            Label(badge.title, systemImage: "star.fill").foregroundStyle(Palette.goldLight.color)
                        }
                    } header: {
                        Text(AnalyticsWords.badgesTitle)
                    }
                }
                if let action = FriendWords.relationAction(profile) {
                    Section {
                        Button(action.label, role: action.kind == .remove ? .destructive : nil) {
                            Task { await model.act() }
                        }
                        .accessibilityIdentifier("player.friend")
                    }
                }
            } else if model.profile.error == nil {
                ProgressView()
            }
        }
        .navigationTitle(model.profile.value.map { $0.you ? "\($0.name) (you)" : $0.name } ?? model.name)
        .scrollContentBackground(.hidden)
        .kitPage()
        .disabled(model.profile.busy)
        .task { await model.load() }
        .accessibilityIdentifier("player")
    }
}

/// Invite friends to the table the guest is at (P11.4), in a sheet from the seat tools.
struct FriendInviteSheet: View {
    let lobby: LobbyModel
    let tableID: String
    @State private var model: FriendsModel
    @Environment(\.dismiss) private var dismiss

    init(lobby: LobbyModel, tableID: String) {
        self.lobby = lobby
        self.tableID = tableID
        _model = State(initialValue: FriendsModel(client: lobby.client))
    }

    var body: some View {
        NavigationStack {
            List {
                if let unable = model.list.value?.unable {
                    Text(unable)
                } else if model.list.value != nil, model.invitable.isEmpty {
                    Text(FriendWords.none)
                }
                ForEach(model.invitable, id: \.ref) { friend in
                    LabeledContent {
                        Button(model.invited.contains(friend.ref) ? "Invited" : "Invite") {
                            Task { await model.invite(friend, to: tableID) }
                        }
                        .disabled(model.invited.contains(friend.ref))
                        .buttonStyle(.borderless)
                    } label: {
                        VStack(alignment: .leading) {
                            Text(friend.name)
                            Text(FriendWords.friendLine(friend.base)).font(.footnote).foregroundStyle(Palette.haze.text)
                        }
                    }
                }
                if let notice = model.notice { Text(notice).foregroundStyle(Palette.redLight.color) }
            }
            .navigationTitle("Invite friends")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .scrollContentBackground(.hidden)
            .kitPage()
            .task { await model.load() }
        }
        .accessibilityIdentifier("friendInvites")
    }
}
