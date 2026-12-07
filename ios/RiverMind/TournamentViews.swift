import RiverMindKit
import SwiftUI

// Sit & Go tournaments (P11.6), as the site's lobby and table have them: the list and a
// form in the lobby, and at the table a sheet with the level, its clock, the prizes and
// the places. Play money only (D-1): a buy-in and a prize are play chips.

/// The lobby's Sit & Go screen: the tournaments to join or follow, the player's record and
/// the form for one of their own.
struct TournamentsView: View {
    let lobby: LobbyModel
    let table: TableConnection
    let config: ConfigResponse
    @State private var model: TournamentsModel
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
            Section {
                Picker("Kind", selection: $model.kind) {
                    Text("Sit & Go · one table").tag(TournamentKind.sng)
                    Text("Multi-table").tag(TournamentKind.mtt)
                }
                .accessibilityIdentifier("tournaments.kind")
                .onChange(of: model.kind) {
                    model.syncSelections(from: config)
                }
                if model.kind == .mtt {
                    Picker("Players", selection: $model.field) {
                        ForEach(config.tournamentFields ?? [12, 18, 27, 36], id: \.self) {
                            Text(TournamentWords.field($0, seats: model.seats)).tag($0)
                        }
                    }
                    .accessibilityIdentifier("tournaments.field")
                }
                Picker(model.kind == .mtt ? "Seats a table" : "Seats", selection: $model.seats) {
                    ForEach(model.kind == .mtt ? TournamentsModel.mttSeats : config.seatCounts, id: \.self) { Text("\($0)").tag($0) }
                }
                .accessibilityIdentifier("tournaments.seats")
                .onChange(of: model.seats) {
                    model.syncSelections(from: config)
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
                Picker("Speed", selection: $model.levelSeconds) {
                    ForEach(config.tournamentLevelSeconds ?? [180, 300], id: \.self) {
                        Text(TournamentWords.speed($0)).tag($0)
                    }
                }
                Picker("Empty seats at an early start", selection: $model.bots) {
                    ForEach(bots, id: \.kind) { Text($0.label).tag(Optional($0.kind)) }
                    Text("Wait for people").tag(String?.none)
                }
                Toggle("Private", isOn: $model.isPrivate)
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
        .navigationTitle("Sit & Go")
        .scrollContentBackground(.hidden)
        .kitPage()
        .task {
            await model.load()
            await model.loadHistory()
        }
        .refreshable {
            await model.load()
            await model.loadHistory()
        }
        .accessibilityIdentifier("tournaments")
    }

    private func row(_ t: TableSummary) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(t.name)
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
                        Text("Registered: your table opens at the start").font(.footnote)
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
                            Button("Start now") { Task { await model.start(t) } }
                                .accessibilityIdentifier("tournaments.start")
                        }
                        Button("Unregister") {
                            Task {
                                await model.unregister(t)
                                await lobby.refreshWallet()
                            }
                        }
                        .accessibilityIdentifier("tournaments.unregister")
                    }
                }
                .buttonStyle(.borderless)
            }
        }
        .accessibilityElement(children: .contain)
    }
}

/// A tournament's level, clock, prizes and places, over its table (P11.6).
struct TournamentSheet: View {
    let lobby: LobbyModel
    let tableID: String
    let info: TournamentInfo
    /// The view's `server_time`, against this device's clock.
    let offset: Double
    let seated: Bool
    @State private var error: String?
    @State private var busy = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text(TournamentWords.status(info)).accessibilityIdentifier("tournament.status")
                    TimelineView(.periodic(from: .now, by: 1)) { context in
                        if let next = TournamentWords.nextLevel(info, now: context.date.timeIntervalSince1970 + offset) {
                            Text(next).foregroundStyle(Palette.goldLight.color)
                        } else {
                            Text(TournamentWords.prize(info))
                        }
                    }
                    if info.status == .running {
                        Text(TournamentWords.prize(info))
                    }
                    if let result = TournamentWords.yourResult(info) {
                        Text(result).foregroundStyle(Palette.gold.color).accessibilityIdentifier("tournament.result")
                    }
                }
                if !info.places.isEmpty {
                    Section {
                        ForEach(info.places, id: \.place) { place in
                            Text(TournamentWords.place(place))
                                .foregroundStyle(place.you ? Palette.goldLight.color : Palette.paper.text)
                        }
                    } header: {
                        Text("Places")
                    }
                }
                if seated && info.status == .registering {
                    Section {
                        if TournamentWords.canStart(info) {
                            Button("Start now") { act { try await lobby.client.startTournament(table: tableID) } }
                                .accessibilityIdentifier("tournament.start")
                        }
                        Button("Unregister") {
                            act {
                                try await lobby.client.unregisterTournament(table: tableID)
                                await lobby.refreshWallet()
                            }
                        }
                        .accessibilityIdentifier("tournament.unregister")
                    }
                } else if seated && info.status == .running {
                    Section { Text(TournamentWords.leaveNote).font(.footnote) }
                }
                if let error {
                    Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
                }
            }
            .navigationTitle("Sit & Go")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.accessibilityIdentifier("tournament.done")
                }
            }
            .scrollContentBackground(.hidden)
            .kitPage()
        }
        .accessibilityIdentifier("tournament")
    }

    private func act(_ task: @escaping () async throws -> Void) {
        Task {
            busy = true
            error = nil
            defer { busy = false }
            do {
                try await task()
                dismiss()
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}

/// What someone without a seat sees at a tournament's table, in place of the join panel:
/// where it stands, and the way to register while it does.
struct TournamentJoinPanel: View {
    let lobby: LobbyModel
    let table: TableConnection
    let view: TableView
    let info: TournamentInfo
    @Binding var showing: Bool
    @State private var error: String?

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
                            do {
                                _ = try await lobby.client.registerTournament(table: view.tableID)
                                await lobby.refreshWallet()
                            } catch {
                                self.error = error.localizedDescription
                            }
                        }
                    }
                    .buttonStyle(.kit(.amber, small: true))
                    .disabled(!affordable)
                    .accessibilityIdentifier("tournament.register")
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
