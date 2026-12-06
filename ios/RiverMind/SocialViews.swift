import Charts
import RiverMindKit
import SwiftUI

// Leaderboards and analytics (P11.3), friends, profiles and invites to tables (P11.4), as
// the site's `/leaderboard`, `/stats`, `/friends` and `/player` have them. The graph is
// Swift Charts, Apple's own: no third-party SDK (Q-6).

/// Your analytics (P11.3): the stats and more, a graph of what play won, the figures by
/// position and street, the biggest pots won, runs of hands and milestones.
struct AnalyticsView: View {
    let lobby: LobbyModel
    @State private var analytics = Loaded<AnalyticsResponse>()
    @State private var inBigBlinds = false

    var body: some View {
        List {
            if let error = analytics.error {
                Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Palette.redLight.color)
            }
            if let a = analytics.value {
                Section {
                    Text(AnalyticsWords.note).font(.footnote).foregroundStyle(Palette.haze.text)
                }
                StatsSection(stats: a.stats)
                if a.stats.hands > 0 {
                    figures(a)
                    graph(a)
                    positions(a)
                    streets(a)
                    pots(a)
                }
                badges(a)
            } else if analytics.error == nil {
                ProgressView()
            }
        }
        .navigationTitle(AnalyticsWords.title)
        .scrollContentBackground(.hidden)
        .kitPage()
        .task { await analytics.run { try await lobby.client.analytics() } }
        .refreshable { await analytics.run { try await lobby.client.analytics() } }
        .accessibilityIdentifier("analytics")
    }

    private func figures(_ a: AnalyticsResponse) -> some View {
        Section {
            ForEach(AnalyticsWords.lines(a), id: \.key) { line in
                LabeledContent(line.label, value: line.value)
                    .accessibilityHint(line.about)
                    .accessibilityIdentifier("analytics.\(line.key)")
            }
        }
    }

    private func graph(_ a: AnalyticsResponse) -> some View {
        Section {
            Picker("Show", selection: $inBigBlinds) {
                Text(AnalyticsWords.graphChips).tag(false)
                Text(AnalyticsWords.graphBB).tag(true)
            }
            .pickerStyle(.segmented)
            let up = (a.graph.last.map { inBigBlinds ? $0.bb : Double($0.net) } ?? 0) >= 0
            Chart(a.graph, id: \.hand) { point in
                LineMark(
                    x: .value("Hands", point.hand),
                    y: .value(inBigBlinds ? "Big blinds" : "Chips", inBigBlinds ? point.bb : Double(point.net))
                )
                .foregroundStyle(up ? Palette.greenLight.color : Palette.redLight.color)
                RuleMark(y: .value("Even", 0)).foregroundStyle(Palette.dusk.color)
            }
            .frame(height: 200)
            .accessibilityIdentifier("analytics.graph")
        } header: {
            Text(AnalyticsWords.graphTitle)
        }
    }

    private func positions(_ a: AnalyticsResponse) -> some View {
        Section {
            ForEach(AnalyticsWords.positionRows(a), id: \.position) { row in
                LabeledContent(row.name) {
                    Text("\(row.hands) hands · VPIP \(row.vpip) · PFR \(row.pfr) · \(row.bb) BB/100")
                        .font(.footnote)
                }
            }
        } header: {
            Text(AnalyticsWords.positionsTitle)
        }
    }

    private func streets(_ a: AnalyticsResponse) -> some View {
        Section {
            ForEach(AnalyticsWords.streetRows(a), id: \.street) { row in
                LabeledContent(row.name, value: "seen \(row.seen) · AF \(row.af)")
            }
            ForEach(AnalyticsWords.streakLines(a.streaks), id: \.self) { Text($0).font(.footnote) }
        } header: {
            Text(AnalyticsWords.streetsTitle)
        }
    }

    private func pots(_ a: AnalyticsResponse) -> some View {
        Section {
            if a.biggestPots.isEmpty { Text(AnalyticsWords.noPots) }
            ForEach(a.biggestPots, id: \.handID) { pot in
                Text(AnalyticsWords.potLine(pot: pot.pot, net: pot.net, bigBlind: pot.bigBlind))
                    .foregroundStyle(Palette.greenLight.color)
            }
        } header: {
            Text(AnalyticsWords.potsTitle)
        }
    }

    private func badges(_ a: AnalyticsResponse) -> some View {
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

/// Friends and invites to their tables (P11.4).
struct FriendsView: View {
    let lobby: LobbyModel
    let table: TableConnection
    @State private var model: FriendsModel
    @Environment(\.dismiss) private var dismiss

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
                    ForEach(list.friends, id: \.ref) { friend in
                        NavigationLink {
                            PlayerProfileView(lobby: lobby, name: friend.name)
                        } label: {
                            VStack(alignment: .leading) {
                                Text(friend.name)
                                Text(FriendWords.friendLine(friend))
                                    .font(.footnote)
                                    .foregroundStyle(
                                        friend.presence == .online || friend.presence == .playing
                                            ? Palette.greenLight.color : Palette.haze.text)
                            }
                        }
                        .swipeActions {
                            Button(friend.status == .friends ? "Remove" : friend.status == .incoming ? "Decline" : "Cancel", role: .destructive) {
                                Task { await model.remove(friend) }
                            }
                            if friend.status == .incoming {
                                Button("Accept") { Task { await model.accept(friend) } }
                            }
                        }
                    }
                } footer: {
                    Text("Swipe a friend or a request to accept, decline or remove it.")
                }
            }
        }
        .navigationTitle(FriendWords.title)
        .scrollContentBackground(.hidden)
        .kitPage()
        .disabled(model.list.busy)
        .task { await model.load() }
        .refreshable { await model.load() }
        .accessibilityIdentifier("friends")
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
                            Text(FriendWords.friendLine(friend)).font(.footnote).foregroundStyle(Palette.haze.text)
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
