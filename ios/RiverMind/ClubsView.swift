import RiverMindKit
import SwiftUI

// Play-money Home-Game Clubs hub, member roster, club cash & SNG/MTT tables, and
// recurring season/all-time leaderboards (P14.3). Strictly D-1 play-money only and
// Q-4 zero club text chat.

/// Home-Game Clubs list, create/join forms, and navigation into each club hub (P14.3).
struct ClubsView: View {
    let lobby: LobbyModel
    let table: TableConnection
    let config: ConfigResponse
    var initialClubID: String?

    @State private var model: ClubsModel
    @State private var pushedClubID: String?
    @State private var didOpenInitial = false

    init(lobby: LobbyModel, table: TableConnection, config: ConfigResponse, initialClubID: String? = nil) {
        self.lobby = lobby
        self.table = table
        self.config = config
        self.initialClubID = initialClubID
        _model = State(initialValue: ClubsModel(client: lobby.client))
    }

    var body: some View {
        @Bindable var model = model
        List {
            Section {
                Text(ClubsWords.playMoneyNote)
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.mist.text)
                if let notice = model.notice {
                    Label(notice, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("clubs.notice")
                }
                if let error = model.list.error {
                    Label(error, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("clubs.error")
                }
            }

            if let list = model.list.value {
                if let unable = list.unable {
                    Section {
                        Text(unable)
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.goldLight.color)
                            .accessibilityIdentifier("clubs.unable")
                        NavigationLink("Open your profile") {
                            ProfileView(lobby: lobby, table: table)
                        }
                        .accessibilityIdentifier("clubs.openProfile")
                    }
                }

                Section {
                    if list.clubs.isEmpty {
                        Text("You are not in any clubs yet. Create one for your regular game or join with an invite code.")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.mist.text)
                            .accessibilityIdentifier("clubs.empty")
                    }
                    ForEach(list.clubs) { club in
                        NavigationLink {
                            ClubDetailView(lobby: lobby, table: table, config: config, clubID: club.id)
                        } label: {
                            ClubRow(club: club)
                        }
                        .accessibilityIdentifier("clubs.row.\(club.id)")
                    }
                } header: {
                    Text("Your clubs")
                }

                if list.unable == nil {
                    Section {
                        HStack {
                            TextField("Invite code", text: $model.joinCode)
                                .textInputAutocapitalization(.characters)
                                .autocorrectionDisabled()
                                .accessibilityIdentifier("clubs.join.code")
                            Button(model.busy ? "Joining…" : "Join") {
                                Task {
                                    if let joined = await model.join() {
                                        pushedClubID = joined.id
                                    }
                                }
                            }
                            .buttonStyle(.kit(.blue, small: true))
                            .disabled(model.busy || model.joinCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .accessibilityIdentifier("clubs.join.submit")
                        }
                    } header: {
                        Text("Join by invite code")
                    } footer: {
                        Text("Ask a club owner or member for their 10-character invite code.")
                    }

                    Section {
                        TextField("Club name (3–32 characters)", text: $model.newName)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("clubs.create.name")
                        TextField("Tag (2–5 letters or digits)", text: $model.newTag)
                            .textInputAutocapitalization(.characters)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("clubs.create.tag")
                        Button(model.busy ? "Creating…" : "Create club") {
                            Task {
                                if let created = await model.create() {
                                    pushedClubID = created.id
                                }
                            }
                        }
                        .buttonStyle(.kit(.amber, wide: true))
                        .disabled(
                            model.busy
                                || ClubsWords.nameProblem(model.newName) != nil
                                || ClubsWords.tagProblem(model.newTag) != nil
                        )
                        .accessibilityIdentifier("clubs.create.submit")
                    } header: {
                        Text("Create a club")
                    } footer: {
                        Text("Up to \(ClubsWords.maxMembers) members per club. Strictly play money, with zero club text chat.")
                    }
                }
            } else if model.list.error == nil {
                ProgressView("Loading clubs…")
            }
        }
        .navigationTitle("Home-game clubs")
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden)
        .kitPage()
        .navigationDestination(item: $pushedClubID) { clubID in
            ClubDetailView(lobby: lobby, table: table, config: config, clubID: clubID)
        }
        .task {
            await model.load()
            if !didOpenInitial, let initialClubID, !initialClubID.isEmpty {
                didOpenInitial = true
                pushedClubID = initialClubID
            }
        }
        .refreshable {
            await model.load()
        }
        .accessibilityIdentifier("clubs")
    }
}

private struct ClubRow: View {
    let club: ClubSummary

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Tag(text: club.tag, colour: Palette.gold, ink: Palette.ink)
                Text(club.name)
                    .foregroundStyle(Palette.paper.color)
                    .lineLimit(1)
                Spacer()
                Tag(text: club.role.label, colour: Palette.deepSlate, ink: Palette.goldLight)
            }
            HStack(spacing: 10) {
                Text("\(club.memberCount) \(club.memberCount == 1 ? "member" : "members")")
                Text("·")
                Text(club.activeGames == 0 ? "No active games" : "\(club.activeGames) active \(club.activeGames == 1 ? "game" : "games")")
                    .foregroundStyle(club.activeGames > 0 ? Palette.greenLight.color : Palette.paperShade.text)
            }
            .kitFont(Metrics.textXS)
            .foregroundStyle(Palette.paperShade.text)
        }
        .padding(.vertical, 2)
    }
}

/// One club's hub (P14.3): invite code, active club cash tables & SNG/MTT tournaments,
/// season & all-time club leaderboards, and member roster/role management.
struct ClubDetailView: View {
    let lobby: LobbyModel
    let table: TableConnection
    let config: ConfigResponse
    let clubID: String

    @State private var model: ClubDetailModel
    @State private var showingNewTable = false
    @State private var showingNewTournament = false
    @State private var confirmLeave = false
    @State private var copiedCode = false
    @Environment(\.dismiss) private var dismiss

    init(lobby: LobbyModel, table: TableConnection, config: ConfigResponse, clubID: String) {
        self.lobby = lobby
        self.table = table
        self.config = config
        self.clubID = clubID
        _model = State(initialValue: ClubDetailModel(clubID: clubID, client: lobby.client))
    }

    var body: some View {
        @Bindable var model = model
        List {
            if let notice = model.notice {
                Section {
                    Label(notice, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("club.notice")
                }
            }
            if let error = model.detail.error {
                Section {
                    Label(error, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("club.error")
                }
            }

            if let club = model.detail.value {
                headerSection(club)
                gamesSection(club)
                leaderboardSection
                rosterSection(club)
                leaveSection(club)
            } else if model.detail.error == nil {
                ProgressView("Loading club…")
            }
        }
        .navigationTitle(model.detail.value.map { "[\($0.tag)] \($0.name)" } ?? "Club")
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden)
        .kitPage()
        .sheet(isPresented: $showingNewTable) {
            ClubNewTableSheet(lobby: lobby, config: config, model: model) { tableID in
                table.follow(tableID)
                dismiss()
            }
        }
        .sheet(isPresented: $showingNewTournament) {
            ClubNewTournamentSheet(lobby: lobby, config: config, model: model) { tableID in
                if let tableID {
                    table.follow(tableID)
                    dismiss()
                }
            }
        }
        .task {
            await model.load()
            await model.loadLeaderboard()
        }
        .task(id: model.period) {
            await model.loadLeaderboard()
        }
        .refreshable {
            await model.load()
            await model.loadLeaderboard()
        }
        .accessibilityIdentifier("club.detail")
    }

    private func headerSection(_ club: ClubDetail) -> some View {
        Section {
            HStack(spacing: 8) {
                Tag(text: club.tag, colour: Palette.gold, ink: Palette.ink)
                Text(club.name)
                    .kitFont(Metrics.textM, weight: .bold)
                    .foregroundStyle(Palette.paper.color)
                Spacer()
                Tag(text: club.role.label, colour: Palette.deepSlate, ink: Palette.goldLight)
            }
            LabeledContent("Members", value: "\(club.memberCount) / \(ClubsWords.maxMembers)")
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Invite code")
                        .kitFont(Metrics.textXS)
                        .foregroundStyle(Palette.paperShade.text)
                    Text(club.inviteCode)
                        .font(.system(size: Metrics.textM, weight: .bold, design: .monospaced))
                        .foregroundStyle(Palette.goldLight.color)
                        .textSelection(.enabled)
                        .accessibilityIdentifier("club.inviteCode")
                }
                Spacer()
                Button(copiedCode ? "Copied" : "Copy") {
                    UIPasteboard.general.string = club.inviteCode
                    copiedCode = true
                    Task {
                        try? await Task.sleep(for: .seconds(2))
                        copiedCode = false
                    }
                }
                .buttonStyle(.kit(.slate, small: true))
                .accessibilityIdentifier("club.copyCode")

                ShareLink(
                    item: "Join my RiverMind Poker club \(club.name) [\(club.tag)] with code: \(club.inviteCode)"
                ) {
                    Image(systemName: "square.and.arrow.up")
                }
                .buttonStyle(.kit(.slate, small: true))
                .accessibilityLabel("Share club invite code")
                .accessibilityIdentifier("club.shareCode")
            }
        } footer: {
            Text(ClubsWords.playMoneyNote)
        }
    }

    private func gamesSection(_ club: ClubDetail) -> some View {
        Section {
            HStack(spacing: 8) {
                Button {
                    showingNewTable = true
                } label: {
                    Label("New cash table", systemImage: "plus.circle")
                }
                .buttonStyle(.kit(.amber, small: true, wide: true))
                .disabled(model.busy)
                .accessibilityIdentifier("club.newTable")

                Button {
                    showingNewTournament = true
                } label: {
                    Label("New tournament", systemImage: "flag.checkered")
                }
                .buttonStyle(.kit(.blue, small: true, wide: true))
                .disabled(model.busy)
                .accessibilityIdentifier("club.newTournament")
            }

            if club.tables.isEmpty && club.tournaments.isEmpty {
                Text("No active club tables or tournaments right now. Launch one above — every club member sees it here without an invite link.")
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.mist.text)
                    .accessibilityIdentifier("club.games.empty")
            }

            ForEach(club.tables, id: \.tableID) { listed in
                TableRow(model: lobby, table: table, listed: listed)
            }

            ForEach(club.tournaments, id: \.tableID) { t in
                clubTournamentRow(t)
            }
        } header: {
            Text("Club games (\(club.activeGamesCount))")
        }
    }

    private func clubTournamentRow(_ t: TableSummary) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(t.name).foregroundStyle(Palette.paper.color)
                Tag(
                    text: t.tournament?.kind == .mtt ? "MTT" : "SNG",
                    colour: Palette.blueDeep,
                    ink: Palette.blueLight)
            }
            if let info = t.tournament {
                Text(TournamentWords.status(info))
                    .kitFont(Metrics.textXS)
                    .foregroundStyle(Palette.mist.text)
                Text(TournamentWords.prize(info))
                    .kitFont(Metrics.textXS)
                    .foregroundStyle(Palette.mist.text)
                HStack(spacing: 8) {
                    switch TournamentWords.lobbyAction(t) {
                    case .register:
                        let affordable = TournamentsModel.canAfford(buyIn: info.buyIn, balance: lobby.balance)
                        Button(info.buyIn > 0 ? "Register · \(TournamentWords.buyIn(info.buyIn))" : "Register · free") {
                            Task {
                                let id = await model.registerTournament(t)
                                await lobby.refreshWallet()
                                if let id {
                                    table.follow(id)
                                    dismiss()
                                }
                            }
                        }
                        .buttonStyle(.kit(.amber, small: true))
                        .disabled(model.busy || !affordable)
                        .accessibilityIdentifier("club.tournament.register.\(t.tableID)")
                    case .registered:
                        Text("Registered — starts when ready")
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.greenLight.color)
                    case .open, .watch:
                        if let id = info.yourTable ?? info.tableIds?.first ?? (info.kind == .mtt ? nil : t.tableID) {
                            Button(TournamentWords.lobbyAction(t) == .open ? "Open table" : "Watch") {
                                table.follow(id)
                                dismiss()
                            }
                            .buttonStyle(.kit(.green, small: true))
                            .accessibilityIdentifier("club.tournament.open.\(t.tableID)")
                        }
                    }
                    Spacer()
                    if t.seated && info.status == .registering {
                        if TournamentWords.canStart(info) {
                            Button("Start now") {
                                Task { await model.startTournament(t) }
                            }
                            .buttonStyle(.kit(.blue, small: true))
                            .disabled(model.busy)
                            .accessibilityIdentifier("club.tournament.start.\(t.tableID)")
                        }
                        Button("Unregister") {
                            Task {
                                await model.unregisterTournament(t)
                                await lobby.refreshWallet()
                            }
                        }
                        .buttonStyle(.kit(.slate, small: true))
                        .disabled(model.busy)
                        .accessibilityIdentifier("club.tournament.unregister.\(t.tableID)")
                    }
                }
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("club.tournament.\(t.tableID)")
    }

    private var leaderboardSection: some View {
        @Bindable var model = model
        return Section {
            Picker("Period", selection: $model.period) {
                ForEach(ClubLeaderboardPeriod.allCases) { period in
                    Text(period.label).tag(period)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("club.leaderboard.period")

            if let board = model.board.value {
                if board.entries.isEmpty {
                    Text("No standings yet.")
                        .kitFont(Metrics.textS)
                        .foregroundStyle(Palette.mist.text)
                } else {
                    ForEach(board.entries) { entry in
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text("#\(entry.rank)")
                                    .font(.system(size: Metrics.textS, weight: .bold).monospacedDigit())
                                    .foregroundStyle(entry.rank == 1 ? Palette.gold.color : Palette.paperShade.text)
                                    .frame(width: 28, alignment: .leading)
                                Text(entry.name)
                                    .foregroundStyle(entry.you ? Palette.goldLight.color : Palette.paper.color)
                                    .bold(entry.you)
                                    .lineLimit(1)
                                if entry.role != .member {
                                    Tag(text: entry.role.label, colour: Palette.deepSlate, ink: Palette.paperShade)
                                }
                                Spacer()
                                Text(TournamentWords.signed(entry.totalNet))
                                    .font(.system(size: Metrics.textS, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(entry.totalNet >= 0 ? Palette.greenLight.color : Palette.redLight.color)
                            }
                            HStack(spacing: 10) {
                                Text("\(entry.hands) hands")
                                Text("BB/100 \(ClubsWords.formatBB100(entry.bbPer100))")
                                if entry.tournamentsPlayed > 0 || entry.tournamentPoints > 0 {
                                    Text("· \(entry.tournamentWins)W · \(entry.tournamentPoints) pts")
                                        .foregroundStyle(Palette.goldLight.color)
                                }
                            }
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.paperShade.text)
                        }
                        .padding(.vertical, 2)
                        .accessibilityIdentifier("club.leaderboard.row.\(entry.ref)")
                    }
                }
            } else if let error = model.board.error {
                Text(error).foregroundStyle(Palette.redLight.color)
            } else {
                ProgressView()
            }
        } header: {
            Text("Club leaderboard")
        } footer: {
            Text(ClubsWords.leaderboardNote)
        }
        .accessibilityIdentifier("club.leaderboard")
    }

    private func rosterSection(_ club: ClubDetail) -> some View {
        Section {
            ForEach(club.members) { member in
                HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(member.name)
                                .foregroundStyle(member.you ? Palette.goldLight.color : Palette.paper.color)
                                .bold(member.you)
                            if member.you {
                                Tag(text: "You", colour: Palette.gold, ink: Palette.ink)
                            }
                        }
                        Text(member.role.label)
                            .kitFont(Metrics.textXS)
                            .foregroundStyle(Palette.paperShade.text)
                    }
                    Spacer()
                    if !member.you && (ClubsWords.canManageRoles(myRole: club.role) || ClubsWords.canRemove(myRole: club.role, target: member)) {
                        Menu {
                            if ClubsWords.canManageRoles(myRole: club.role) {
                                if member.role == .member {
                                    Button("Promote to admin") {
                                        Task { await model.setRole(ref: member.ref, role: .admin) }
                                    }
                                } else if member.role == .admin {
                                    Button("Demote to member") {
                                        Task { await model.setRole(ref: member.ref, role: .member) }
                                    }
                                }
                                Button("Transfer ownership") {
                                    Task { await model.setRole(ref: member.ref, role: .owner) }
                                }
                            }
                            if ClubsWords.canRemove(myRole: club.role, target: member) {
                                Button("Remove from club", role: .destructive) {
                                    Task { await model.removeMember(ref: member.ref) }
                                }
                            }
                        } label: {
                            Image(systemName: "ellipsis.circle")
                                .foregroundStyle(Palette.goldLight.color)
                        }
                        .accessibilityLabel("Manage \(member.name)")
                        .accessibilityIdentifier("club.member.menu.\(member.ref)")
                    }
                }
                .accessibilityIdentifier("club.member.\(member.ref)")
            }
        } header: {
            Text("Roster (\(club.members.count))")
        }
    }

    private func leaveSection(_ club: ClubDetail) -> some View {
        Section {
            Button("Leave club", role: .destructive) {
                confirmLeave = true
            }
            .disabled(model.busy)
            .accessibilityIdentifier("club.leave")
        } footer: {
            Text(
                club.role == .owner && club.members.count > 1
                    ? "Leaving transfers club ownership to the longest-standing admin or member."
                    : club.members.count == 1
                        ? "You are the last member; leaving deletes this club."
                        : "You can rejoin later with the invite code."
            )
        }
        .confirmationDialog("Leave \(club.name)?", isPresented: $confirmLeave, titleVisibility: .visible) {
            Button("Leave club", role: .destructive) {
                Task {
                    if await model.leave() {
                        dismiss()
                    }
                }
            }
            .accessibilityIdentifier("club.leave.confirm")
            Button("Cancel", role: .cancel) {}
        }
    }
}

/// Launch a private club-scoped cash table (P14.3).
struct ClubNewTableSheet: View {
    let lobby: LobbyModel
    let config: ConfigResponse
    let model: ClubDetailModel
    let onCreated: (String) -> Void

    @State private var seats = 6
    @State private var bigBlind = 100
    @State private var buyInBlinds = 100
    @State private var bots: String = NewTableForm.noBots
    @Environment(\.dismiss) private var dismiss

    private var offeredBots: [BotOption] {
        LobbyWords.bots(config.bots, for: seats)
    }

    private var affordableBuyIns: [Int] {
        LobbyWords.affordableBuyIns(bigBlind: bigBlind, balance: lobby.balance)
    }

    private var canAfford: Bool {
        affordableBuyIns.contains(buyInBlinds)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Seats", selection: $seats) {
                        ForEach(config.seatCounts, id: \.self) { n in
                            Text("\(n) seats").tag(n)
                        }
                    }
                    .accessibilityIdentifier("club.newTable.seats")

                    Picker("Blinds", selection: $bigBlind) {
                        ForEach(config.stakes, id: \.bigBlind) { s in
                            Text(ConfigResponse.blinds(s)).tag(s.bigBlind)
                        }
                    }
                    .accessibilityIdentifier("club.newTable.blinds")

                    Picker("Buy-in", selection: $buyInBlinds) {
                        ForEach(LobbyWords.buyIns, id: \.self) { bb in
                            let chips = bb * bigBlind
                            Text("\(bb) BB (\(ConfigResponse.chips(chips)))").tag(bb)
                        }
                    }
                    .accessibilityIdentifier("club.newTable.buyIn")

                    Picker("Empty seats", selection: $bots) {
                        Text("Wait for club members").tag(NewTableForm.noBots)
                        ForEach(offeredBots, id: \.kind) { option in
                            Text(option.label).tag(option.kind)
                        }
                    }
                    .accessibilityIdentifier("club.newTable.bots")
                } footer: {
                    Text("Visible to all club members in the club hub — no invite link needed. Members with Club game notifications enabled are alerted.")
                }

                if !canAfford {
                    Section {
                        Text("You need more play chips for this buy-in.")
                            .foregroundStyle(Palette.redLight.color)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .navigationTitle("New club cash table")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(model.busy ? "Launching…" : "Launch") {
                        Task {
                            let botKind = bots == NewTableForm.noBots ? nil : bots
                            if let id = await model.createCashTable(
                                seats: seats, bots: botKind, bigBlind: bigBlind, buyIn: buyInBlinds * bigBlind)
                            {
                                await lobby.refreshWallet()
                                dismiss()
                                onCreated(id)
                            }
                        }
                    }
                    .disabled(model.busy || !canAfford)
                    .accessibilityIdentifier("club.newTable.submit")
                }
            }
            .kitPage()
        }
    }
}

/// Launch a private club-scoped SNG or MTT tournament (P14.3).
struct ClubNewTournamentSheet: View {
    let lobby: LobbyModel
    let config: ConfigResponse
    let model: ClubDetailModel
    let onCreated: (String?) -> Void

    @State private var kind: TournamentKind = .sng
    @State private var seats = 6
    @State private var field = 12
    @State private var buyIn = 0
    @State private var levelSeconds = 180
    @State private var bots: String? = "heuristic"
    @Environment(\.dismiss) private var dismiss

    private var offeredBots: [BotOption] {
        config.bots.filter {
            ($0.seats?.contains(seats) ?? true) && (kind == .sng || TournamentsModel.mttBots.contains($0.kind))
        }
    }

    private var canAfford: Bool {
        TournamentsModel.canAfford(buyIn: buyIn, balance: lobby.balance)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Kind", selection: $kind) {
                        Text("Sit & Go · one table").tag(TournamentKind.sng)
                        Text("Multi-table").tag(TournamentKind.mtt)
                    }
                    .accessibilityIdentifier("club.newTournament.kind")
                    .onChange(of: kind) {
                        if kind == .mtt && !TournamentsModel.mttSeats.contains(seats) { seats = 9 }
                        if let selected = bots, !offeredBots.contains(where: { $0.kind == selected }) {
                            bots = offeredBots.first(where: { $0.kind == "heuristic" })?.kind ?? offeredBots.first?.kind
                        }
                    }

                    if kind == .mtt {
                        Picker("Players", selection: $field) {
                            ForEach(config.tournamentFields ?? [12, 18, 27, 36], id: \.self) { count in
                                Text(TournamentWords.field(count, seats: seats)).tag(count)
                            }
                        }
                        .accessibilityIdentifier("club.newTournament.field")
                    }

                    Picker(kind == .mtt ? "Seats per table" : "Seats", selection: $seats) {
                        ForEach(kind == .mtt ? TournamentsModel.mttSeats : config.seatCounts, id: \.self) { n in
                            Text("\(n)").tag(n)
                        }
                    }
                    .accessibilityIdentifier("club.newTournament.seats")

                    Picker("Buy-in", selection: $buyIn) {
                        ForEach(config.tournamentBuyIns ?? [0, 1000, 5000, 10000], id: \.self) { chips in
                            let affordable = TournamentsModel.canAfford(buyIn: chips, balance: lobby.balance)
                            Text(affordable ? TournamentWords.buyIn(chips) : "\(TournamentWords.buyIn(chips)) (need more chips)")
                                .tag(chips)
                                .selectionDisabled(!affordable)
                        }
                    }
                    .accessibilityIdentifier("club.newTournament.buyIn")

                    Picker("Speed", selection: $levelSeconds) {
                        ForEach(config.tournamentLevelSeconds ?? [180, 300], id: \.self) { seconds in
                            Text(TournamentWords.speed(seconds)).tag(seconds)
                        }
                    }

                    Picker("Empty seats at early start", selection: $bots) {
                        ForEach(offeredBots, id: \.kind) { option in
                            Text(option.label).tag(Optional(option.kind))
                        }
                        Text("Wait for club members").tag(String?.none)
                    }
                } footer: {
                    Text("Club tournament finishes award play-chip prizes and club leaderboard points.")
                }

                if !canAfford {
                    Section {
                        Text("You need more play chips for this buy-in.")
                            .foregroundStyle(Palette.redLight.color)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .navigationTitle("New club tournament")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(model.busy ? "Launching…" : "Launch") {
                        Task {
                            let id = await model.createTournament(
                                kind: kind, seats: seats, buyIn: buyIn, levelSeconds: levelSeconds,
                                bots: bots, field: kind == .mtt ? field : nil)
                            await lobby.refreshWallet()
                            dismiss()
                            onCreated(id)
                        }
                    }
                    .disabled(model.busy || !canAfford)
                    .accessibilityIdentifier("club.newTournament.submit")
                }
            }
            .kitPage()
        }
    }
}
