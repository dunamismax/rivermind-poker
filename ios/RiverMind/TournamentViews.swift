import RiverMindKit
import SwiftUI

// Play-money Sit & Go and Multi-Table Tournaments (P11.6, P16.1, P16.2):
// - Scheduled recurring play-money MTTs with live countdowns and 1-click register/unregister
// - Dedicated Tournament Lobby / Detail screen (blind schedule preview, payout tiers, live
//   chip-count leaderboard with PKO bounties, clickable MTT railbird table switcher)
// - Structure presets (Standard, Turbo, Hyper-Turbo, Heads-Up Shootout), BBA, late registration,
//   play-chip re-entry/add-on, PKO bounties, RiverMind Lifelike in MTTs, and instant MTT auto-seat.
// Play money only (D-1): buy-ins, re-entries, add-ons, bounties and prizes are play chips.

/// The lobby's Tournament screen: scheduled recurring MTTs, live/registering tournaments,
/// creation form with presets & modes, and the player's tournament record.
struct TournamentsView: View {
    let lobby: LobbyModel
    let table: TableConnection
    let config: ConfigResponse
    @State private var model: TournamentsModel
    @State private var autoSeated = false
    @Environment(\.dismiss) private var dismiss

    init(lobby: LobbyModel, table: TableConnection, config: ConfigResponse) {
        self.lobby = lobby
        self.table = table
        self.config = config
        _model = State(initialValue: TournamentsModel(client: lobby.client))
    }

    private var bots: [BotOption] { model.offeredBots(from: config) }
    private var canAffordForm: Bool { TournamentsModel.canAfford(buyIn: model.buyIn, balance: lobby.balance) }

    var body: some View {
        @Bindable var model = model
        List {
            Section {
                Text(TournamentWords.note).font(.footnote)
                if let notice = model.notice {
                    Label(notice, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("tournaments.notice")
                }
                if let error = model.list.error {
                    Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
                }
            }

            if let scheduled = model.scheduled.value, !scheduled.scheduled.isEmpty {
                Section {
                    ForEach(scheduled.scheduled) { item in
                        scheduledRow(item)
                    }
                } header: {
                    Text("Scheduled MTTs")
                } footer: {
                    Text("Recurring play-money multi-table tournaments. Registration opens 30 minutes before start.")
                }
                .accessibilityIdentifier("tournaments.scheduled")
            }

            if let list = model.list.value {
                Section {
                    if list.tournaments.isEmpty {
                        Text("No tournaments right now: make one.").accessibilityIdentifier("tournaments.empty")
                    }
                    ForEach(list.tournaments, id: \.tableID) { t in
                        row(t)
                    }
                } header: {
                    Text("Tournaments")
                }
            } else if model.list.error == nil {
                ProgressView()
            }

            createSection(model: model)

            if let history = model.history.value {
                Section {
                    LabeledContent("Played", value: ConfigResponse.chips(history.trophies.played))
                    LabeledContent("Wins", value: ConfigResponse.chips(history.trophies.wins))
                    LabeledContent("In the money", value: ConfigResponse.chips(history.trophies.cashes))
                    LabeledContent("Prizes less entries") {
                        Text(TournamentWords.signed(history.trophies.net))
                            .foregroundStyle(history.trophies.net >= 0 ? Palette.greenLight.color : Palette.redLight.color)
                    }
                    ForEach(history.results, id: \.tableID) { result in
                        Text(
                            "\(TournamentWords.ordinal(result.place)) of \(result.entrants) · \(TournamentWords.buyIn(result.buyIn))"
                                + (result.prize > 0 ? " · won \(ConfigResponse.chips(result.prize))" : ""))
                    }
                } header: {
                    Text("Your record")
                }
                .accessibilityIdentifier("tournaments.record")
            }
        }
        .navigationTitle("Tournaments")
        .scrollContentBackground(.hidden)
        .kitPage()
        .task {
            await model.load()
            await model.loadScheduled()
            await model.loadHistory()
        }
        // Instant MTT auto-seat: while registered in a registering MTT, poll quietly so starting
        // seats the player immediately without manual pull-to-refresh (P16.1).
        .task(id: model.waitingMttIDs) {
            let waiting = model.waitingMttIDs
            guard !waiting.isEmpty else { return }
            while !Task.isCancelled && !autoSeated {
                try? await Task.sleep(for: .seconds(2.5))
                guard !Task.isCancelled else { return }
                await model.load()
                if let tableID = model.startedTableID(forWaiting: waiting) {
                    autoSeated = true
                    table.follow(tableID)
                    dismiss()
                    return
                }
                if model.waitingMttIDs.isEmpty { return }
            }
        }
        .refreshable {
            await model.load()
            await model.loadScheduled()
            await model.loadHistory()
        }
        .accessibilityIdentifier("tournaments")
    }

    @ViewBuilder
    private func createSection(model: TournamentsModel) -> some View {
        @Bindable var model = model
        Section {
            Picker("Kind", selection: $model.kind) {
                Text("Sit & Go · one table").tag(TournamentKind.sng)
                Text("Multi-table").tag(TournamentKind.mtt)
            }
            .accessibilityIdentifier("tournaments.kind")
            .onChange(of: model.kind) {
                model.syncSelections(from: config)
            }

            Picker("Structure", selection: $model.structure) {
                ForEach(TournamentStructure.allCases, id: \.self) { preset in
                    Text(preset.title).tag(preset)
                }
            }
            .accessibilityIdentifier("tournaments.structure")
            .onChange(of: model.structure) { _, next in
                model.applyStructure(next, from: config)
            }

            Text(model.structure.summary)
                .font(.caption)
                .foregroundStyle(Palette.mist.text)

            if model.kind == .mtt {
                Picker("Players", selection: $model.field) {
                    ForEach(model.offeredFields(from: config), id: \.self) {
                        Text(TournamentWords.field($0, seats: model.seats)).tag($0)
                    }
                }
                .accessibilityIdentifier("tournaments.field")
            }

            if model.structure.fixedSeats == nil {
                Picker(model.kind == .mtt ? "Seats a table" : "Seats", selection: $model.seats) {
                    ForEach(model.offeredSeats(from: config), id: \.self) { Text("\($0)").tag($0) }
                }
                .accessibilityIdentifier("tournaments.seats")
                .onChange(of: model.seats) {
                    model.syncSelections(from: config)
                }
            } else {
                LabeledContent("Seats a table", value: "2 (Heads-Up Shootout)")
            }

            Picker("Buy-in", selection: $model.buyIn) {
                ForEach(config.tournamentBuyIns ?? [0, 1000, 5000, 10000], id: \.self) { chips in
                    let affordable = TournamentsModel.canAfford(buyIn: chips, balance: lobby.balance)
                    Text(affordable ? TournamentWords.buyIn(chips) : "\(TournamentWords.buyIn(chips)) (need more chips)")
                        .tag(chips)
                        .selectionDisabled(!affordable)
                }
            }
            .accessibilityIdentifier("tournaments.buyIn")
            .onChange(of: model.buyIn) {
                model.syncSelections(from: config)
            }

            if model.structure != .hyper {
                Picker("Speed", selection: $model.levelSeconds) {
                    ForEach(model.offeredLevelSeconds(from: config), id: \.self) {
                        Text(TournamentWords.speed($0)).tag($0)
                    }
                }
                .accessibilityIdentifier("tournaments.speed")
            }

            Picker("Antes", selection: $model.anteMode) {
                ForEach(AnteMode.allCases, id: \.self) { mode in
                    Text(mode.title).tag(mode)
                }
            }
            .accessibilityIdentifier("tournaments.anteMode")

            Picker("Empty seats at an early start", selection: $model.bots) {
                ForEach(bots, id: \.kind) { Text($0.label).tag(Optional($0.kind)) }
                Text("Wait for people").tag(String?.none)
            }
            .accessibilityIdentifier("tournaments.bots")

            Picker("Late registration", selection: $model.lateRegLevels) {
                ForEach(TournamentsModel.lateRegOptions, id: \.self) { levels in
                    Text(levels == 0 ? "Off" : "First \(levels) levels").tag(levels)
                }
            }
            .accessibilityIdentifier("tournaments.lateReg")

            Toggle("Allow re-entry (play chips)", isOn: $model.reentryAllowed)
                .accessibilityIdentifier("tournaments.reentry")

            Toggle("Allow add-on (play chips)", isOn: $model.addonAllowed)
                .accessibilityIdentifier("tournaments.addon")

            Toggle("PKO Bounty (play chips)", isOn: $model.pko)
                .disabled(model.buyIn <= 0)
                .accessibilityIdentifier("tournaments.pko")
            if model.buyIn <= 0 {
                Text("PKO bounties require a play-chip buy-in (50% prize pool / 50% bounty).")
                    .font(.caption)
                    .foregroundStyle(Palette.haze.text)
            }

            Toggle(
                "5-min breaks every 4 levels",
                isOn: Binding(
                    get: { model.breakEveryLevels > 0 },
                    set: { model.breakEveryLevels = $0 ? 4 : 0 }
                )
            )
            .accessibilityIdentifier("tournaments.breaks")

            Toggle("Private", isOn: $model.isPrivate)
                .accessibilityIdentifier("tournaments.private")

            if !canAffordForm {
                Text("You need more play chips for this buy-in.")
                    .font(.footnote)
                    .foregroundStyle(Palette.redLight.color)
                    .accessibilityIdentifier("tournaments.short")
            }

            Button(model.busy ? "Making it…" : "Make it and take a seat") {
                Task {
                    let id = await model.create()
                    await lobby.refreshWallet()
                    if let id {
                        table.follow(id)
                        dismiss()
                    }
                }
            }
            .disabled(model.busy || !canAffordForm)
            .accessibilityIdentifier("tournaments.create")
        } header: {
            Text("New tournament")
        } footer: {
            Text(TournamentWords.fillNote)
        }
    }

    private func scheduledRow(_ item: ScheduledTournamentView) -> some View {
        let tags = TournamentProWords.featureTags(
            structure: item.structure,
            anteMode: item.anteMode,
            pko: item.pko,
            lateRegLevels: item.lateRegLevels,
            reentryAllowed: item.reentryAllowed,
            addonAllowed: item.addonAllowed)
        return VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(item.name)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.paper.text)
                Spacer(minLength: 4)
                TournamentBadgePill(text: item.recurrence.title, fill: Palette.blueDeep, ink: Palette.blueLight)
            }
            TimelineView(.periodic(from: .now, by: 1)) { context in
                let countdown = TournamentProWords.startsIn(item.nextStartAt, now: context.date.timeIntervalSince1970)
                HStack(spacing: 6) {
                    Image(systemName: "clock")
                        .font(.caption2)
                        .foregroundStyle(Palette.goldLight.color)
                    Text("Starts in \(countdown)")
                        .font(.footnote.monospacedDigit())
                        .foregroundStyle(Palette.goldLight.color)
                    Text("· \(item.field)p · \(TournamentWords.buyIn(item.buyIn))")
                        .font(.footnote)
                        .foregroundStyle(Palette.mist.text)
                }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
                    ForEach(tags, id: \.self) { tag in
                        TournamentBadgePill(
                            text: tag,
                            fill: tag == "PKO" ? Palette.amberDeep : Palette.slate,
                            ink: tag == "PKO" ? Palette.goldLight : Palette.paperShade)
                    }
                }
            }
            HStack(spacing: 10) {
                if let activeID = item.activeTournamentID {
                    if item.registered {
                        Text("Registered (\(item.registeredCount)/\(item.field))")
                            .font(.footnote)
                            .foregroundStyle(Palette.greenLight.color)
                        Button("Unregister") {
                            Task {
                                await model.unregisterScheduled(item)
                                await lobby.refreshWallet()
                            }
                        }
                        .disabled(model.busy)
                        .accessibilityIdentifier("tournaments.scheduled.unregister.\(item.id)")
                    } else {
                        let affordable = TournamentsModel.canAfford(buyIn: item.buyIn, balance: lobby.balance)
                        Button(item.buyIn > 0 ? "Register · \(TournamentWords.buyIn(item.buyIn))" : "Register · free") {
                            Task {
                                let tableID = await model.registerScheduled(item)
                                await lobby.refreshWallet()
                                if let tableID {
                                    table.follow(tableID)
                                    dismiss()
                                }
                            }
                        }
                        .disabled(model.busy || !affordable)
                        .accessibilityIdentifier("tournaments.scheduled.register.\(item.id)")
                    }
                    Spacer()
                    NavigationLink("Lobby") {
                        TournamentDetailView(
                            lobby: lobby,
                            table: table,
                            tournamentID: activeID,
                            isMttTable: false,
                            onFollowTable: { id in
                                table.follow(id)
                                dismiss()
                            }
                        )
                    }
                    .font(.footnote)
                    .accessibilityIdentifier("tournaments.scheduled.lobby.\(item.id)")
                } else {
                    Text("Registration opens 30m before start")
                        .font(.caption)
                        .foregroundStyle(Palette.haze.text)
                }
            }
            .buttonStyle(.borderless)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("tournaments.scheduled.\(item.id)")
    }

    private func row(_ t: TableSummary) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(t.name)
                    .font(.subheadline.weight(.semibold))
                Spacer()
                NavigationLink("Lobby") {
                    TournamentDetailView(
                        lobby: lobby,
                        table: table,
                        tournamentID: t.tableID,
                        isMttTable: false,
                        fallbackInfo: t.tournament,
                        onFollowTable: { id in
                            table.follow(id)
                            dismiss()
                        }
                    )
                }
                .font(.footnote)
                .buttonStyle(.borderless)
                .accessibilityIdentifier("tournaments.lobby.\(t.tableID)")
            }
            if let info = t.tournament {
                Text(TournamentWords.status(info)).font(.footnote).foregroundStyle(Palette.mist.text)
                Text(TournamentWords.prize(info)).font(.footnote).foregroundStyle(Palette.mist.text)
                HStack {
                    switch TournamentWords.lobbyAction(t) {
                    case .register:
                        let affordable = TournamentsModel.canAfford(buyIn: info.buyIn, balance: lobby.balance)
                        Button(info.buyIn > 0 ? "Register · \(TournamentWords.buyIn(info.buyIn))" : "Register · free") {
                            Task {
                                let id = await model.register(t)
                                await lobby.refreshWallet()
                                if let id {
                                    table.follow(id)
                                    dismiss()
                                }
                            }
                        }
                        .disabled(model.busy || !affordable)
                        .accessibilityIdentifier("tournaments.register")
                    case .registered:
                        Text("Registered: waiting for start…").font(.footnote)
                            .foregroundStyle(Palette.greenLight.color)
                    case .open, .watch:
                        if let id = info.yourTable ?? info.tableIds?.first ?? (info.kind == .mtt ? nil : t.tableID) {
                            Button(TournamentWords.lobbyAction(t) == .open ? "Open the table" : "Watch") {
                                table.follow(id)
                                dismiss()
                            }
                            .accessibilityIdentifier("tournaments.open")
                        }
                    }
                    Spacer()
                    if t.seated && info.status == .registering {
                        if TournamentWords.canStart(info) {
                            Button("Start now") {
                                Task {
                                    if let startedTable = await model.start(t) {
                                        autoSeated = true
                                        table.follow(startedTable)
                                        dismiss()
                                    }
                                }
                            }
                            .disabled(model.busy)
                            .accessibilityIdentifier("tournaments.start")
                        }
                        Button("Unregister") {
                            Task {
                                await model.unregister(t)
                                await lobby.refreshWallet()
                            }
                        }
                        .disabled(model.busy)
                        .accessibilityIdentifier("tournaments.unregister")
                    }
                }
                .buttonStyle(.borderless)
            }
        }
        .accessibilityElement(children: .contain)
    }
}

// MARK: - Dedicated Tournament Lobby / Detail Screen (P16.1, P16.2)

/// Dedicated Tournament Lobby & Detail screen backed by `GET /api/tournaments/:id`:
/// displays live clock, blinds/ante (`BBA`), average stack, viewer rank & badges, full blind
/// schedule preview, payout tiers, live chip-count leaderboard (with PKO bounties), clickable
/// MTT railbird table switcher (`table_ids`), and re-entry / add-on / start actions.
struct TournamentDetailView: View {
    let lobby: LobbyModel
    let table: TableConnection
    let tournamentID: String
    let isMttTable: Bool
    var currentTableID: String? = nil
    var fallbackInfo: TournamentInfo? = nil
    var clockOffset: Double = 0
    var seatedFallback: Bool = false
    var onFollowTable: ((String) -> Void)? = nil

    @State private var detailModel: TournamentDetailModel
    @State private var showFullSchedule = false
    @State private var autoSeated = false
    @Environment(Preferences.self) private var preferences

    init(
        lobby: LobbyModel,
        table: TableConnection,
        tournamentID: String,
        isMttTable: Bool = false,
        currentTableID: String? = nil,
        fallbackInfo: TournamentInfo? = nil,
        clockOffset: Double = 0,
        seatedFallback: Bool = false,
        onFollowTable: ((String) -> Void)? = nil
    ) {
        self.lobby = lobby
        self.table = table
        self.tournamentID = tournamentID
        self.isMttTable = isMttTable
        self.currentTableID = currentTableID
        self.fallbackInfo = fallbackInfo
        self.clockOffset = clockOffset
        self.seatedFallback = seatedFallback
        self.onFollowTable = onFollowTable
        _detailModel = State(
            initialValue: TournamentDetailModel(
                client: lobby.client, tournamentOrTableID: tournamentID, isMttTable: isMttTable))
    }

    private var activeInfo: TournamentInfo? {
        detailModel.detail?.tournament ?? fallbackInfo
    }

    var body: some View {
        List {
            if let notice = detailModel.notice {
                Section {
                    Label(notice, systemImage: "info.circle")
                        .foregroundStyle(Palette.goldLight.color)
                        .accessibilityIdentifier("tournament.notice")
                }
            }
            if let error = detailModel.error, detailModel.detail == nil {
                Section {
                    Label(error, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                }
            }

            overviewSection

            if let detail = detailModel.detail {
                if detail.kind == .mtt && !detail.tables.isEmpty {
                    railbirdTablesSection(detail)
                }
                if !detail.leaderboard.isEmpty {
                    leaderboardSection(detail)
                }
                if !detail.payoutTiers.isEmpty {
                    payoutsSection(detail)
                }
                if !detail.blindSchedule.isEmpty {
                    blindScheduleSection(detail)
                }
                if !detail.places.isEmpty {
                    placesSection(detail.places, pko: detail.pko)
                }
            } else if let info = fallbackInfo, !info.places.isEmpty {
                Section {
                    ForEach(info.places, id: \.place) { place in
                        Text(TournamentWords.place(place))
                            .foregroundStyle(place.you ? Palette.goldLight.color : Palette.paper.text)
                    }
                } header: {
                    Text("Places")
                }
            }

            if (detailModel.detail?.viewer.seated ?? seatedFallback),
               activeInfo?.status == .running
            {
                Section {
                    Text(TournamentWords.leaveNote).font(.footnote)
                }
            }
        }
        .navigationTitle(detailModel.detail?.name ?? (activeInfo?.kind == .mtt ? "Multi-table" : "Sit & Go"))
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden)
        .kitPage()
        .task(id: tournamentID) {
            await detailModel.load()
        }
        // Instant MTT auto-seat while watching a registering MTT lobby (P16.1).
        .task(id: detailModel.detail?.status) {
            guard let detail = detailModel.detail,
                  detail.kind == .mtt,
                  detail.status == .registering,
                  detail.viewer.registered
            else { return }
            while !Task.isCancelled && !autoSeated {
                try? await Task.sleep(for: .seconds(2.5))
                guard !Task.isCancelled else { return }
                await detailModel.load()
                if let updated = detailModel.detail,
                   updated.status == .running,
                   let seatedTable = updated.viewer.tableID ?? updated.tournament.yourTable
                {
                    autoSeated = true
                    follow(seatedTable)
                    return
                }
                if detailModel.detail?.status != .registering { return }
            }
        }
        .refreshable {
            await detailModel.load()
        }
        .accessibilityIdentifier("tournament.detail")
    }

    @ViewBuilder
    private var overviewSection: some View {
        let info = activeInfo
        let detail = detailModel.detail
        Section {
            if let info {
                Text(TournamentWords.status(info))
                    .accessibilityIdentifier("tournament.status")
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    let now = context.date.timeIntervalSince1970 + clockOffset
                    if let detail, detail.onBreak, let ends = detail.breakEndsAt {
                        Text("Synchronized break · resumes in \(TournamentWords.clock(ends, now: now))")
                            .foregroundStyle(Palette.blueLight.color)
                            .monospacedDigit()
                            .accessibilityIdentifier("tournament.breakClock")
                    } else if let next = TournamentWords.nextLevel(info, now: now) {
                        Text(next)
                            .foregroundStyle(Palette.goldLight.color)
                            .monospacedDigit()
                    } else {
                        Text(TournamentWords.prize(info))
                    }
                }
                if info.status == .running {
                    Text(TournamentWords.prize(info))
                }
                if let result = TournamentWords.yourResult(info) {
                    Text(result)
                        .font(.headline)
                        .foregroundStyle(Palette.gold.color)
                        .accessibilityIdentifier("tournament.result")
                }
            } else if detailModel.loading {
                ProgressView("Loading tournament…")
            }

            if let detail {
                badgeRow(detail)
                LabeledContent("Starting stack", value: "\(ConfigResponse.chips(detail.startingStack)) chips")
                if detail.averageStack > 0 {
                    LabeledContent(
                        "Average stack",
                        value: "\(ConfigResponse.chips(detail.averageStack)) (\(String(format: "%.1f", detail.averageStackBB)) BB)")
                }
                if let rank = TournamentProWords.rankText(rank: detail.viewer.rank, remaining: detail.remainingCount) {
                    LabeledContent("Your rank", value: rank)
                        .accessibilityIdentifier("tournament.rank")
                }
                if detail.pko {
                    LabeledContent("Starting bounty", value: "\(ConfigResponse.chips(detail.startingBounty)) play chips")
                    if let myBounty = detail.viewer.bounty, myBounty > 0 {
                        LabeledContent("Your live bounty", value: "\(ConfigResponse.chips(myBounty)) play chips")
                    }
                    if detail.viewer.bountiesWon > 0 {
                        LabeledContent("Bounties won", value: "\(ConfigResponse.chips(detail.viewer.bountiesWon)) play chips")
                    }
                }
            }

            actionsBlock
        } header: {
            Text("Overview")
        }
    }

    @ViewBuilder
    private func badgeRow(_ detail: TournamentDetailResponse) -> some View {
        let tags = TournamentProWords.featureTags(
            structure: detail.structure,
            anteMode: detail.anteMode,
            pko: detail.pko,
            lateRegLevels: detail.lateRegLevels,
            reentryAllowed: detail.reentryAllowed,
            addonAllowed: detail.addonAllowed)
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                if let badge = TournamentProWords.statusBadge(for: detail) {
                    TournamentBadgePill(
                        text: badge.rawValue,
                        fill: statusBadgeFill(badge),
                        ink: statusBadgeInk(badge))
                }
                ForEach(tags, id: \.self) { tag in
                    TournamentBadgePill(
                        text: tag,
                        fill: tag == "PKO" ? Palette.amberDeep : Palette.slate,
                        ink: tag == "PKO" ? Palette.goldLight : Palette.paperShade)
                }
            }
            .padding(.vertical, 2)
        }
    }

    @ViewBuilder
    private var actionsBlock: some View {
        let info = activeInfo
        let detail = detailModel.detail
        let isSeatedOrReg = detail?.viewer.registered ?? seatedFallback

        if let info, isSeatedOrReg, info.status == .registering {
            if TournamentWords.canStart(info) {
                Button("Start now") {
                    Task {
                        let startedTable = await detailModel.start()
                        if let startedTable {
                            autoSeated = true
                            follow(startedTable)
                        } else if currentTableID != nil {
                            onFollowTable?(currentTableID!)
                        }
                    }
                }
                .disabled(detailModel.busy)
                .accessibilityIdentifier("tournament.start")
            }
            Button("Unregister") {
                Task {
                    await detailModel.unregister()
                    await lobby.refreshWallet()
                    if currentTableID != nil { onFollowTable?(currentTableID!) }
                }
            }
            .disabled(detailModel.busy)
            .accessibilityIdentifier("tournament.unregister")
        } else if let detail, !detail.viewer.registered,
                  (detail.status == .registering || (detail.status == .running && detail.lateRegOpen))
        {
            let affordable = TournamentsModel.canAfford(buyIn: detail.buyIn, balance: lobby.balance)
            let label = detail.status == .running
                ? "Late register · \(TournamentWords.buyIn(detail.buyIn))"
                : "Register · \(TournamentWords.buyIn(detail.buyIn))"
            Button(label) {
                Task {
                    let seatedTable = await detailModel.register()
                    await lobby.refreshWallet()
                    if let seatedTable { follow(seatedTable) }
                }
            }
            .disabled(detailModel.busy || !affordable)
            .accessibilityIdentifier("tournament.register")
        }

        if let detail, detail.viewer.canReentry {
            let affordable = TournamentsModel.canAfford(buyIn: detail.buyIn, balance: lobby.balance)
            Button("Re-enter · \(TournamentWords.buyIn(detail.buyIn)) (play chips)") {
                Task {
                    if let seatedTable = await detailModel.reenter() {
                        await lobby.refreshWallet()
                        follow(seatedTable)
                    }
                }
            }
            .foregroundStyle(Palette.goldLight.color)
            .disabled(detailModel.busy || !affordable)
            .accessibilityIdentifier("tournament.reentry")
        }

        if let detail, detail.viewer.canAddon {
            let affordable = TournamentsModel.canAfford(buyIn: detail.addonCost, balance: lobby.balance)
            Button(
                "Add-on +\(ConfigResponse.chips(detail.addonChips)) chips (\(TournamentWords.buyIn(detail.addonCost)))"
            ) {
                Task {
                    _ = await detailModel.addon()
                    await lobby.refreshWallet()
                }
            }
            .foregroundStyle(Palette.greenLight.color)
            .disabled(detailModel.busy || !affordable)
            .accessibilityIdentifier("tournament.addon")
        }

        if let detail, let myTable = detail.viewer.tableID, myTable != currentTableID {
            Button("Open my table") {
                follow(myTable)
            }
            .foregroundStyle(Palette.goldLight.color)
            .accessibilityIdentifier("tournament.openMyTable")
        }
    }

    private func railbirdTablesSection(_ detail: TournamentDetailResponse) -> some View {
        Section {
            ForEach(detail.tables) { row in
                let isMine = detail.viewer.tableID == row.tableID
                let isCurrent = currentTableID == row.tableID
                Button {
                    follow(row.tableID)
                } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            HStack(spacing: 6) {
                                Text(row.name)
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(Palette.paper.text)
                                if isMine {
                                    TournamentBadgePill(text: "Your table", fill: Palette.gold, ink: Palette.ink)
                                } else if isCurrent {
                                    TournamentBadgePill(text: "Watching", fill: Palette.blueDeep, ink: Palette.blueLight)
                                }
                            }
                            Text(
                                "\(row.players) players · Avg \(ConfigResponse.chips(row.avgStack)) · \(ConfigResponse.chips(row.minStack))–\(ConfigResponse.chips(row.maxStack))"
                            )
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(Palette.mist.text)
                        }
                        Spacer()
                        Text(isCurrent ? "Here" : (isMine ? "Seat" : "Watch"))
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(isCurrent ? Palette.haze.text : Palette.goldLight.color)
                    }
                }
                .accessibilityIdentifier("tournament.table.\(row.tableID)")
            }
        } header: {
            Text("Tables (\(detail.tables.count))")
        } footer: {
            Text("Tap any table to switch and watch the action across the tournament.")
        }
        .accessibilityIdentifier("tournament.tables")
    }

    private func leaderboardSection(_ detail: TournamentDetailResponse) -> some View {
        Section {
            ForEach(detail.leaderboard) { entry in
                HStack(spacing: 8) {
                    Text("#\(entry.rank)")
                        .font(.caption.weight(.bold).monospacedDigit())
                        .foregroundStyle(entry.rank <= detail.paidPlaces ? Palette.goldLight.color : Palette.mist.text)
                        .frame(width: 30, alignment: .leading)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 5) {
                            Text(entry.you ? "\(entry.name) (you)" : entry.name)
                                .font(.subheadline.weight(entry.you ? .semibold : .regular))
                                .foregroundStyle(entry.you ? Palette.goldLight.color : Palette.paper.text)
                            if entry.bot {
                                TournamentBadgePill(text: "Bot", fill: Palette.violetDeep, ink: Palette.violetLight)
                            }
                        }
                        if detail.pko, let bounty = entry.bounty, bounty > 0 {
                            Text(
                                "Bounty \(ConfigResponse.chips(bounty))"
                                    + (entry.bountiesWon > 0 ? " · Won \(ConfigResponse.chips(entry.bountiesWon))" : "")
                            )
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(Palette.gold.color)
                        }
                    }
                    Spacer()
                    VStack(alignment: .trailing, spacing: 2) {
                        Text(
                            preferences.displayInBB
                                ? "\(String(format: "%.1f", entry.chipsBB)) BB"
                                : ConfigResponse.chips(entry.chips)
                        )
                        .font(.subheadline.weight(.semibold).monospacedDigit())
                        .foregroundStyle(Palette.paper.text)
                        Text(
                            preferences.displayInBB
                                ? "\(ConfigResponse.chips(entry.chips)) chips"
                                : "\(String(format: "%.1f", entry.chipsBB)) BB"
                        )
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(Palette.mist.text)
                    }
                }
                .accessibilityIdentifier("tournament.leader.\(entry.rank)")
            }
        } header: {
            Text("Chip standings (\(detail.leaderboard.count) remaining)")
        }
        .accessibilityIdentifier("tournament.leaderboard")
    }

    private func payoutsSection(_ detail: TournamentDetailResponse) -> some View {
        Section {
            ForEach(detail.payoutTiers) { tier in
                HStack {
                    Text(TournamentWords.ordinal(tier.place))
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(tier.place == 1 ? Palette.goldLight.color : Palette.paper.text)
                    Text("· \(tier.percent)%")
                        .font(.footnote)
                        .foregroundStyle(Palette.mist.text)
                    Spacer()
                    Text(detail.buyIn > 0 ? "\(ConfigResponse.chips(tier.prize)) chips" : "Glory")
                        .font(.subheadline.monospacedDigit())
                        .foregroundStyle(detail.buyIn > 0 ? Palette.goldLight.color : Palette.mist.text)
                }
            }
        } header: {
            Text("Payouts (\(detail.payoutTiers.count) paid)")
        }
        .accessibilityIdentifier("tournament.payouts")
    }

    private func blindScheduleSection(_ detail: TournamentDetailResponse) -> some View {
        let currentLevel = detail.tournament.level
        let visibleLevels: [BlindScheduleLevel] = showFullSchedule
            ? detail.blindSchedule
            : Array(
                detail.blindSchedule.filter { $0.level >= max(1, currentLevel) }.prefix(5)
            )
        return Section {
            ForEach(visibleLevels) { lvl in
                let isCurrent = detail.status == .running && lvl.level == currentLevel
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("L\(lvl.level)")
                            .font(.caption.weight(.bold).monospacedDigit())
                            .foregroundStyle(isCurrent ? Palette.goldLight.color : Palette.mist.text)
                            .frame(width: 28, alignment: .leading)
                        Text(
                            TournamentProWords.hudBlinds(
                                small: lvl.smallBlind, big: lvl.bigBlind, ante: lvl.ante, anteMode: lvl.anteMode)
                        )
                        .font(.subheadline.weight(isCurrent ? .semibold : .regular).monospacedDigit())
                        .foregroundStyle(isCurrent ? Palette.goldLight.color : Palette.paper.text)
                        Spacer()
                        Text(TournamentProWords.durationLabel(lvl.durationSeconds))
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(Palette.haze.text)
                    }
                    if lvl.isBreakAfter {
                        Label(
                            "Synchronized \(TournamentProWords.durationLabel(detail.breakSeconds)) break after L\(lvl.level)",
                            systemImage: "cup.and.saucer"
                        )
                        .font(.caption2)
                        .foregroundStyle(Palette.blueLight.color)
                    }
                }
            }
            if detail.blindSchedule.count > visibleLevels.count || showFullSchedule {
                Button(showFullSchedule ? "Show fewer levels" : "Show all \(detail.blindSchedule.count) levels") {
                    showFullSchedule.toggle()
                }
                .font(.footnote)
                .accessibilityIdentifier("tournament.schedule.toggle")
            }
        } header: {
            Text("Blind schedule · \(detail.anteMode == .bba ? "BBA" : "Classic ante")")
        }
        .accessibilityIdentifier("tournament.schedule")
    }

    private func placesSection(_ places: [TournamentPlacePro], pko: Bool) -> some View {
        Section {
            ForEach(places) { place in
                let who = place.you ? "\(place.name) (you)" : place.name
                let prizeText = place.prize > 0 ? " · \(ConfigResponse.chips(place.prize)) chips" : ""
                let bountyText = pko && place.bountiesWon > 0
                    ? " · +\(ConfigResponse.chips(place.bountiesWon)) KO"
                    : ""
                Text("\(TournamentWords.ordinal(place.place)) \(who)\(prizeText)\(bountyText)")
                    .foregroundStyle(place.you ? Palette.goldLight.color : Palette.paper.text)
            }
        } header: {
            Text("Places")
        }
    }

    private func follow(_ tableID: String) {
        if let onFollowTable {
            onFollowTable(tableID)
        } else {
            table.follow(tableID)
        }
    }

    private func statusBadgeFill(_ badge: TournamentProWords.StatusBadge) -> RGB {
        switch badge {
        case .onBreak: Palette.blueDeep
        case .handForHand: Palette.redDeep
        case .bubble: Palette.amberDeep
        case .itm: Palette.greenDeep
        case .lateReg: Palette.slate
        }
    }

    private func statusBadgeInk(_ badge: TournamentProWords.StatusBadge) -> RGB {
        switch badge {
        case .onBreak: Palette.blueLight
        case .handForHand: Palette.redLight
        case .bubble: Palette.goldLight
        case .itm: Palette.greenLight
        case .lateReg: Palette.paperShade
        }
    }
}

/// Compact pill badge used in the tournament HUD, scheduled list, and detail header.
struct TournamentBadgePill: View {
    let text: String
    let fill: RGB
    let ink: RGB

    var body: some View {
        Text(text)
            .font(.system(size: 10, weight: .bold))
            .lineLimit(1)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(fill.color, in: .capsule)
            .foregroundStyle(ink.color)
            .fixedSize()
    }
}

/// A tournament's full lobby, clock, standings, payouts and railbird switcher over its table (P11.6, P16.1, P16.2).
struct TournamentSheet: View {
    let lobby: LobbyModel
    let table: TableConnection
    let tableID: String
    let tournamentID: String
    let isMttTable: Bool
    let info: TournamentInfo
    /// The view's `server_time`, against this device's clock.
    let offset: Double
    let seated: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            TournamentDetailView(
                lobby: lobby,
                table: table,
                tournamentID: tournamentID,
                isMttTable: isMttTable,
                currentTableID: tableID,
                fallbackInfo: info,
                clockOffset: offset,
                seatedFallback: seated,
                onFollowTable: { nextTableID in
                    if nextTableID != tableID {
                        table.follow(nextTableID)
                    }
                    dismiss()
                }
            )
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.accessibilityIdentifier("tournament.done")
                }
            }
        }
        .accessibilityIdentifier("tournament")
    }
}

/// Always-visible compact tournament HUD strip in the table top bar (P16.1, P16.2):
/// shows live next-level/break countdown, blinds/ante (`BBA` when active), average stack,
/// viewer's live rank (`12 / 27`), and status badges (`On break`, `Hand-for-hand`, `Bubble`, `ITM`).
/// Tapping opens the full `TournamentSheet`.
struct TournamentHudStrip: View {
    let info: TournamentInfo
    let detail: TournamentDetailResponse?
    let clockOffset: Double
    let displayInBB: Bool
    let onTap: () -> Void

    static let height = 30.0

    var body: some View {
        Button(action: onTap) {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                let now = context.date.timeIntervalSince1970 - clockOffset
                let anteMode = detail?.anteMode ?? .classic
                let blinds = TournamentProWords.hudBlinds(
                    small: info.smallBlind, big: info.bigBlind, ante: info.ante, anteMode: anteMode)
                let clockText: String? = {
                    if let detail, detail.onBreak, let ends = detail.breakEndsAt {
                        return "Break \(TournamentWords.clock(ends, now: now))"
                    }
                    if info.status == .running, let at = info.nextLevelAt {
                        return TournamentWords.clock(at, now: now)
                    }
                    return nil
                }()
                let avgText: String? = detail.flatMap { d in
                    d.averageStack > 0
                        ? TournamentProWords.averageStackText(
                            averageStack: d.averageStack, bigBlind: max(1, info.bigBlind), inBB: displayInBB)
                        : nil
                }
                let rankText: String? = detail.flatMap { d in
                    TournamentProWords.rankText(rank: d.viewer.rank, remaining: d.remainingCount)
                }
                let badge = detail.flatMap(TournamentProWords.statusBadge(for:))

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        Text("L\(info.level)")
                            .font(.system(size: Metrics.textXS, weight: .bold).monospacedDigit())
                            .foregroundStyle(Palette.goldLight.color)
                        Text(blinds)
                            .font(.system(size: Metrics.textXS, weight: .semibold).monospacedDigit())
                            .foregroundStyle(Palette.paper.color)
                        if let clockText {
                            HStack(spacing: 2) {
                                Image(systemName: "timer")
                                    .font(.system(size: 9, weight: .semibold))
                                Text(clockText)
                                    .font(.system(size: Metrics.textXS, weight: .semibold).monospacedDigit())
                            }
                            .foregroundStyle(
                                detail?.onBreak == true ? Palette.blueLight.color : Palette.gold.color)
                        }
                        if let avgText {
                            Text("· \(avgText)")
                                .font(.system(size: Metrics.textXS).monospacedDigit())
                                .foregroundStyle(Palette.mist.text)
                        }
                        if let rankText {
                            Text("· Rank \(rankText)")
                                .font(.system(size: Metrics.textXS, weight: .semibold).monospacedDigit())
                                .foregroundStyle(Palette.goldLight.color)
                        } else if info.status == .running {
                            Text("· \(info.left)/\(info.entrants)")
                                .font(.system(size: Metrics.textXS).monospacedDigit())
                                .foregroundStyle(Palette.mist.text)
                        }
                        if let badge {
                            TournamentBadgePill(
                                text: badge.rawValue,
                                fill: hudBadgeFill(badge),
                                ink: hudBadgeInk(badge))
                        }
                        if detail?.pko == true {
                            TournamentBadgePill(text: "PKO", fill: Palette.amberDeep, ink: Palette.goldLight)
                        }
                        if detail?.viewer.canAddon == true {
                            TournamentBadgePill(text: "+Add-on", fill: Palette.greenDeep, ink: Palette.greenLight)
                        } else if detail?.viewer.canReentry == true {
                            TournamentBadgePill(text: "Re-enter", fill: Palette.amberDeep, ink: Palette.goldLight)
                        }
                    }
                    .padding(.horizontal, 8)
                }
                .frame(maxWidth: .infinity, maxHeight: Self.height)
                .background(Palette.deepSlate.color.opacity(0.92), in: .rect(cornerRadius: Metrics.radiusS))
                .overlay(
                    RoundedRectangle(cornerRadius: Metrics.radiusS)
                        .strokeBorder(
                            detail?.onBreak == true
                                ? Palette.blue.color.opacity(0.6)
                                : (detail?.handForHand == true || detail?.bubble == true
                                    ? Palette.gold.color.opacity(0.75)
                                    : Palette.slate.color.opacity(0.7)),
                            lineWidth: 1))
            }
        }
        .buttonStyle(.plain)
        .frame(height: Self.height)
        .padding(.horizontal, 4)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(hudAccessibilityLabel)
        .accessibilityHint("Opens tournament lobby, blind schedule and standings")
        .accessibilityIdentifier("table.tournamentHud")
    }

    private var hudAccessibilityLabel: String {
        var parts = ["Tournament level \(info.level), blinds \(info.smallBlind)/\(info.bigBlind)"]
        if info.ante > 0 {
            parts.append(detail?.anteMode == .bba ? "big-blind ante \(info.ante)" : "ante \(info.ante)")
        }
        if let detail {
            if let rank = TournamentProWords.rankText(rank: detail.viewer.rank, remaining: detail.remainingCount) {
                parts.append("rank \(rank)")
            }
            if detail.averageStack > 0 {
                parts.append("average stack \(detail.averageStack)")
            }
            if let badge = TournamentProWords.statusBadge(for: detail) {
                parts.append(badge.rawValue)
            }
        }
        return parts.joined(separator: ", ")
    }

    private func hudBadgeFill(_ badge: TournamentProWords.StatusBadge) -> RGB {
        switch badge {
        case .onBreak: Palette.blueDeep
        case .handForHand: Palette.redDeep
        case .bubble: Palette.amberDeep
        case .itm: Palette.greenDeep
        case .lateReg: Palette.slate
        }
    }

    private func hudBadgeInk(_ badge: TournamentProWords.StatusBadge) -> RGB {
        switch badge {
        case .onBreak: Palette.blueLight
        case .handForHand: Palette.redLight
        case .bubble: Palette.goldLight
        case .itm: Palette.greenLight
        case .lateReg: Palette.paperShade
        }
    }
}

/// What someone without a seat sees at a tournament's table, in place of the join panel:
/// where it stands, and the way to register or re-enter while open.
struct TournamentJoinPanel: View {
    let lobby: LobbyModel
    let table: TableConnection
    let view: TableView
    let info: TournamentInfo
    var detail: TournamentDetailResponse? = nil
    var resolvedTournamentID: String? = nil
    @Binding var showing: Bool
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(TournamentWords.status(info)).font(.system(size: Metrics.textS))
            if let result = TournamentWords.yourResult(info) {
                Text(result).font(.system(size: Metrics.textS)).foregroundStyle(Palette.gold.color)
            }
            HStack(spacing: 6) {
                if info.status == .registering, view.seats.contains(where: { $0 == nil }) {
                    let affordable = TournamentsModel.canAfford(buyIn: info.buyIn, balance: table.balance ?? lobby.balance)
                    Button("Register") {
                        Task {
                            busy = true
                            defer { busy = false }
                            do {
                                _ = try await lobby.client.registerTournament(table: view.tableID)
                                await lobby.refreshWallet()
                            } catch {
                                self.error = error.localizedDescription
                            }
                        }
                    }
                    .buttonStyle(.kit(.amber, small: true))
                    .disabled(busy || !affordable)
                    .accessibilityIdentifier("tournament.register")
                } else if let detail, detail.viewer.canReentry {
                    let affordable = TournamentsModel.canAfford(buyIn: detail.buyIn, balance: table.balance ?? lobby.balance)
                    Button("Re-enter") {
                        Task {
                            busy = true
                            defer { busy = false }
                            do {
                                let res = try await lobby.client.reentryTournament(id: resolvedTournamentID ?? detail.id)
                                await lobby.refreshWallet()
                                if res.tableID != view.tableID {
                                    table.follow(res.tableID)
                                }
                            } catch {
                                self.error = error.localizedDescription
                            }
                        }
                    }
                    .buttonStyle(.kit(.amber, small: true))
                    .disabled(busy || !affordable)
                    .accessibilityIdentifier("tournament.reentry")
                }
                Button(TournamentWords.tag(info)) { showing = true }
                    .buttonStyle(.kit(small: true))
                    .accessibilityIdentifier("table.tournament")
            }
            if let error {
                Text(error).font(.system(size: Metrics.textXS)).foregroundStyle(Palette.redLight.color)
            }
        }
        .foregroundStyle(Palette.paper.text)
        .padding(.horizontal, 12)
        .padding(.top, 6)
    }
}

/// A player's tournament trophies and totals (P11.6), shared by `ProfileView` and
/// `PlayerProfileView` once the player has finished at least one tournament.
struct TournamentTrophiesSection: View {
    let trophies: TournamentTrophies
    let summary: String
    let identifierPrefix: String

    var body: some View {
        Section {
            Label {
                Text(summary)
                    .foregroundStyle(Palette.goldLight.color)
            } icon: {
                Image(systemName: trophies.wins > 0 ? "trophy.fill" : "trophy")
                    .foregroundStyle(trophies.wins > 0 ? Palette.gold.color : Palette.goldLight.color)
            }
            .accessibilityIdentifier("\(identifierPrefix).summary")
            LabeledContent("Played", value: ConfigResponse.chips(trophies.played))
            LabeledContent("Wins", value: ConfigResponse.chips(trophies.wins))
            LabeledContent("In the money", value: ConfigResponse.chips(trophies.cashes))
            LabeledContent("Prizes less entries") {
                Text(TournamentWords.signed(trophies.net))
                    .foregroundStyle(trophies.net >= 0 ? Palette.greenLight.color : Palette.redLight.color)
            }
        } header: {
            Text("Tournament trophies")
        }
    }
}

/// Individual finished tournament rows (P15.2), shared by `AnalyticsView` and `ProfileView`.
struct TournamentHistorySection: View {
    let results: [TournamentResultItem]
    let identifierPrefix: String
    var title: String = "Tournament history"

    var body: some View {
        Section {
            ForEach(results, id: \.tableID) { item in
                VStack(alignment: .leading, spacing: 2) {
                    Text(DeepAnalyticsWords.tournamentFinishTitle(item))
                        .foregroundStyle(item.place == 1 ? Palette.goldLight.color : Palette.paper.text)
                    Text(DeepAnalyticsWords.tournamentFinishSubtitle(item))
                        .font(.footnote)
                        .foregroundStyle(item.prize > 0 ? Palette.greenLight.color : Palette.haze.text)
                }
                .accessibilityIdentifier("\(identifierPrefix).row.\(item.tableID)")
            }
        } header: {
            Text(title)
        }
        .accessibilityIdentifier("\(identifierPrefix).history")
    }
}
