import RiverMindKit
import SwiftUI

/// The table (P5D.7), the site's `NlTable.svelte` drawn natively for a phone held upright.
///
/// The first screen is the game: the bar, the table and, at the foot, a zone as tall as the
/// action panel, which never change size. The seat tools sit at the top of the zone and the
/// line about the hand under them; on the guest's turn the action panel covers the zone, its
/// Fold, Call and Raise in a row at the foot, where no other control ever is, so nothing
/// moves under a finger when the turn comes round. The hand log, the seat menu, the rebuy
/// and the reactions open over the table as sheets and menus, never pushing it.
struct TableScreen: View {
    let model: LobbyModel
    let table: TableConnection
    @State private var tableModel: TableModel?

    var body: some View {
        Group {
            if let tableModel {
                TableContent(lobby: model, model: tableModel, table: table)
            } else {
                Color.clear
            }
        }
        .task(id: table.tableID) {
            // The practice opponents come from the lobby's config whenever it arrives: a
            // launch straight into a remembered table can get here first (P6A.3).
            let lobby = model
            let made = TableModel(connection: table, client: model.client) { lobby.config }
            tableModel = made
            await made.load()
        }
        // A container, so the controls inside keep identifiers of their own.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("table.screen")
        .kitPage()
    }
}

/// The zone's height: the action panel's, which fits the sizing rows and the main buttons.
enum TableMetrics {
    static let bar = 44.0
    static let zone = 184.0
    static let main = 60.0
    static let gap = 8.0
    /// On a screen wider than tall (an iPad, or an iPhone held sideways: P5D.12) the bar and
    /// the zone are a column at the right, the zone's foot where it is on a phone, so the felt
    /// has the whole height. Narrower on a phone, whose felt needs every point.
    static func side(_ width: Double) -> Double { width >= 1000 ? 340 : 280 }

    /// Whether a screen of this size puts the zone at the side.
    /// The felt keeps 420 points beside the column: a smaller window wider than tall keeps
    /// the zone at the foot, and its short felt takes the wide map by its own shape.
    nonisolated static func wide(_ size: CGSize) -> Bool { size.width > size.height && size.width >= 700 }
}

struct TableContent: View {
    let lobby: LobbyModel
    @Bindable var model: TableModel
    let table: TableConnection

    @State private var showingLog = false
    @State private var showingSettings = false
    @State private var showingCoach = false
    /// Live host controls sheet on private tables (P14.1).
    @State private var showingHostControls = false
    /// Opt-in ActivityKit Live Activity lifecycle manager (P16.3).
    @State private var liveActivity = TableLiveActivityManager()
    /// The tournament lobby, clock, standings & railbird sheet (P11.6, P16.1, P16.2).
    @State private var showingTournament = false
    /// Live `GET /api/tournaments/:id` state backing the HUD strip and PKO seat badges.
    @State private var tournamentDetail: TournamentDetailModel?
    /// Finish event key already auto-opened so dismissing the finish sheet never re-opens it.
    @State private var shownFinishKey: String?
    /// The hand log's settings button closes the log, then opens the settings.
    @State private var settingsAfterLog = false
    @State private var menuSeat: Int?
    @Environment(Preferences.self) private var preferences
    @Environment(MultiTableSession.self) private var multiTable: MultiTableSession?
    @Environment(PlayerNotesStore.self) private var notes: PlayerNotesStore?
    /// The newest event VoiceOver has been told of (P5D.13).
    @State private var spokenSeq: Int?
    /// The newest event whose sound/haptic cue has been played (P13.2).
    @State private var cuedSeq: Int?
    /// Triggered once per viewer turn when ≤10 s remain on the clock (P13.2).
    @State private var lowClockKey: Int?
    /// Incremented when an all-in action arrives at the table (P13.2).
    @State private var allInKey = 0
    @State private var rebuying = false
    /// The invite link a private table offers on arrival (P6.7a).
    @State private var sharing: URL?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase

    // Table voice (P8.2): the site's voice ported to Swift, on the phone's own audio.
    @State private var voice = AppVoice()
    /// Tells voice when the network moves, so it starts ICE again at once.
    @State private var network: NetworkWatcher?
    @State private var showingVoice = false
    /// V held to talk on a hardware keyboard (P6A.10).
    @State private var talkKey = TalkKeyReader()
    /// The screen is wider than tall: the bar and the zone stand at the side (P5D.12).
    @State private var wide = false
    @State private var screenWidth = 0.0

    var body: some View {
        VStack(spacing: 0) {
            if !wide {
                if let multiTable, multiTable.pills.count > 1 {
                    TableSwitcherBar(multiTable: multiTable)
                }
                bar
                tournamentHud
            }
            felt
                // An invite opened at the table (P6A.3) lies over the felt as the review does,
                // so the zone and the turn's buttons stay where they are and can be played.
                .overlay {
                    if let invite = lobby.invite {
                        InviteCard(lobby: lobby, table: table, invite: invite)
                    }
                }
        }
        // The zone is pinned to the foot of the safe area, and the table takes what is left,
        // so the main buttons stand in the same place whatever the table holds. On a wide
        // screen the zone is a column at the right, its foot at the same foot.
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if !wide { zone }
        }
        // The spacing only beside a column: an inset with nothing in it still took its eight
        // points from an upright table, which stood four points left of the screen's middle.
        .safeAreaInset(edge: .trailing, spacing: wide ? 8 : 0) {
            if wide {
                VStack(spacing: 0) {
                    if let multiTable, multiTable.pills.count > 1 {
                        TableSwitcherBar(multiTable: multiTable)
                    }
                    bar
                    tournamentHud
                    Spacer(minLength: 0)
                    zone
                }
                .frame(width: TableMetrics.side(screenWidth))
            }
        }
        .padding(.horizontal, 4)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
            wide = TableMetrics.wide(size)
            screenWidth = size.width
        }
        // A hardware keyboard's voice keys, as the page's (P5D.12): M mutes and D deafens,
        // only while in voice, as shortcuts that need no focus. V held to talk needs the key's
        // release, which a shortcut does not give: `TalkKeyReader` reads it (P6A.10).
        .background {
            if voice.state?.inVoice == true && preferences.shortcuts {
                Group {
                    Button("Mute") { voice.send(.toggleSelfMute) }.keyboardShortcut("m", modifiers: [])
                    Button("Deafen") { voice.send(.toggleDeafen) }.keyboardShortcut("d", modifiers: [])
                }
                .opacity(0)
                .accessibilityHidden(true)
            }
        }
        // The table's layout is fixed: its buttons keep their size whatever Dynamic Type says.
        .environment(\.kitFixedType, true)
        // The keyboard covers the zone rather than moving the table; the amount it edits is
        // shown above it (`ActionPanelView`).
        .ignoresSafeArea(.keyboard)
        .animation(
            preferences.motion(reduced: reduceMotion).map { .easeOut(duration: Motion.drop.duration * $0) },
            value: table.view.map(model.runout.shown)?.hand?.board)
        .modifier(
            TableFeel(
                dealKey: dealKey, turnKey: turnKey, lowClockKey: lowClockKey, allInKey: allInKey, winKey: winKey,
                newest: table.log.last?.event.seq, react: react
            ))
        .task(id: turnKey) {
            guard let seq = turnKey, let turn = table.view?.turn else { return }
            let now = Date().timeIntervalSince1970 - table.clockOffset
            let target = turn.final - 10
            if target > now {
                try? await Task.sleep(for: .seconds(target - now))
            }
            guard !Task.isCancelled, turnKey == seq else { return }
            lowClockKey = seq
            TableSounds.shared.play(.lowClock, if: preferences.sounds, volume: preferences.soundVolume)
        }
        .sheet(isPresented: $showingSettings) {
            SettingsView(preferences: preferences, voice: voice.native == nil ? nil : voice, client: lobby.client)
        }
        .sheet(isPresented: $showingCoach) {
            CoachSheet(model: model, table: table, server: lobby.server)
                .presentationDetents([.medium, .large])
        }
        .sheet(isPresented: $showingLog, onDismiss: {
            if settingsAfterLog {
                settingsAfterLog = false
                showingSettings = true
            }
        }) {
            HandLogSheet(model: model, table: table) {
                settingsAfterLog = true
                showingLog = false
            }
                .presentationDetents([.medium, .large])
        }
        .sheet(item: $menuSeat) { seat in
            SeatMenu(lobby: lobby, model: model, table: table, seat: seat)
                .presentationDetents([.medium, .large])
        }
        .sheet(isPresented: $rebuying) {
            RebuySheet(table: table)
                .presentationDetents([.medium, .large])
        }
        .sheet(isPresented: $showingHostControls) {
            HostControlsSheet(lobby: lobby, table: table)
                .presentationDetents([.medium, .large])
        }
        // A private table the guest just made opens with its link to share (P6.7a), as the
        // page's does; the bar's “Invite” shares it again later.
        .sheet(item: $sharing) { link in
            InviteSheet(link: link)
                .presentationDetents([.height(300)])
        }
        // An invite opened at the table (P6A.3) closes what is open over the table, so its
        // card is seen: a sheet would stand in front of it.
        .onChange(of: lobby.invite?.code) { _, code in
            guard code != nil else { return }
            showingLog = false
            showingSettings = false
            showingCoach = false
            showingHostControls = false
            showingTournament = false
            settingsAfterLog = false
            menuSeat = nil
            rebuying = false
            sharing = nil
            showingVoice = false
        }
        .onChange(of: table.view?.invite, initial: true) { _, invite in
            guard let invite, let id = table.tableID, lobby.madePrivate == id else { return }
            lobby.madePrivate = nil
            sharing = URL(string: LobbyWords.inviteLink(origin: lobby.server.origin.absoluteString, code: invite))
        }
        .sheet(isPresented: $showingVoice) {
            if let view = table.view {
                VoiceSheet(voice: voice, view: view)
                    .presentationDetents([.medium, .large])
            }
        }
        .sheet(isPresented: $showingTournament) {
            if let view = table.view, let info = view.tournament {
                TournamentSheet(
                    lobby: lobby,
                    table: table,
                    tableID: view.tableID,
                    tournamentID: tournamentDetail?.resolvedTournamentID ?? view.tableID,
                    isMttTable: info.kind == .mtt && !(tournamentDetail?.resolvedTournamentID.hasPrefix("mtt_") ?? false),
                    info: info,
                    offset: view.serverTime - Date().timeIntervalSince1970,
                    seated: TableWords.me(view) != nil
                )
                .presentationDetents([.medium, .large])
            }
        }
        // Keep `GET /api/tournaments/:id` fresh while at a tournament table for live rank,
        // average stack, BBA/break/bubble badges, and PKO seat bounties (P16.1, P16.2).
        .task(id: tournamentRefreshKey) {
            guard let view = table.view, let info = view.tournament else {
                tournamentDetail = nil
                return
            }
            let current: TournamentDetailModel
            if let existing = tournamentDetail {
                current = existing
            } else {
                let made = TournamentDetailModel(
                    client: lobby.client,
                    tournamentOrTableID: view.tableID,
                    isMttTable: info.kind == .mtt)
                tournamentDetail = made
                current = made
            }
            await current.load()
            guard info.status == .running else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(10))
                guard !Task.isCancelled else { return }
                await current.load()
            }
        }
        .environment(\.seatVoices, Dictionary(voice.state?.seats.map { ($0.seat, $0) } ?? [], uniquingKeysWith: { $1 }))
        .onAppear {
            #if DEBUG
                FrameMeter.shared.tableAppeared()
            #endif
            TableSounds.shared.prepare()
            watchNetwork()
            talkKey.start {
                TalkKey.Context(
                    inVoice: voice.state?.inVoice == true, pushToTalk: voice.state?.pushToTalk == true,
                    shortcuts: preferences.shortcuts, editing: false, modified: false)
            } send: { voice.send($0) }
        }
        .onDisappear {
            talkKey.stop()
            network?.stop()
            network = nil
            // Leaving the table leaves voice, and the microphone closes at once.
            if voice.state?.inVoice == true || voice.state?.phase == "joining" {
                voice.send(.leave)
            }
            liveActivity.endAll()
        }
        // Voice only where it can be offered, never at a practice table (Q-10). The settings
        // make a voice of their own when the table has none.
        .task(id: table.view.map { $0.practice == true }) {
            // Nil until the table's first view, which says whether it is a practice table.
            guard voice.native == nil, let view = table.view, view.practice != true else { return }
            let native = NativeVoice.make(client: lobby.client)
            voice.use(native)
            #if DEBUG
                // `RIVERMIND_VOICE_DIAGNOSTICS=1`: what voice hears of each stream, in the panel,
                // for the UI tests that check what deafen and a person's mute and volume do.
                voice.diagnosing = ProcessInfo.processInfo.environment["RIVERMIND_VOICE_DIAGNOSTICS"] == "1"
                // And the room's own report every five seconds, in the log.
                if voice.diagnosing {
                    Task { [weak native] in
                        while !Task.isCancelled {
                            try? await Task.sleep(for: .seconds(5))
                            guard let native else { return }
                            if let report = await native.describe() { NativeVoice.log("report \(report)") }
                        }
                    }
                }
            #endif
            voice.update(view: view, relations: model.relations)
            watchNetwork()
        }
        .onChange(of: table.view, initial: true) { old, view in
            if let view { notes?.remember(seats: view.seats) }
            model.runout.follow(view)
            voice.update(view: view, relations: model.relations)
            model.ahead.follow(view)
            model.smartAhead.follow(view)
            model.followCoach(view)
            syncLiveActivity()
            if let view, let info = view.tournament, lobby.invite == nil {
                let tid = tournamentDetail?.resolvedTournamentID ?? view.tableID
                if let finishKey = TournamentProWords.shouldAutoOpenFinish(
                    tournamentID: tid, info: info, lastShownKey: shownFinishKey)
                {
                    shownFinishKey = finishKey
                    // Auto-open on live elimination or tournament finish; arriving at an already-finished
                    // table (for example, railbirding after busting) records the key without popping a sheet.
                    if old?.tournament != nil {
                        showingTournament = true
                        if let detailModel = tournamentDetail {
                            Task { await detailModel.load() }
                        }
                    }
                }
            }
        }
        .onChange(of: model.relations) { _, relations in voice.update(view: table.view, relations: relations) }
        .onChange(of: voice.state?.inVoice) { _, inVoice in if inVoice == false && voice.state?.phase == "out" { showingVoice = false } }
        // In voice, the table stays connected in the background too, so the seat voice
        // checks stays the guest's while they talk with the screen locked (P8.2).
        .onChange(of: voice.state?.inVoice == true, initial: true) { _, inVoice in
            table.keepsConnectedInBackground = inVoice
        }
        .onChange(of: scenePhase) { _, phase in
            // P8.2: voice goes on in the background and with the screen locked; a held
            // push-to-talk ends, and sound a call took is tried again on return.
            if phase == .active { voice.native?.foreground() } else { voice.native?.background() }
            // A hold ends when the app loses the keyboard: its release may never come.
            if phase != .active { talkKey.cancel() }
        }
        .onChange(of: table.view?.seats.compactMap { $0?.ref }) { _, refs in
            // The menu closes when its player leaves the seat.
            if let seat = menuSeat, table.view?.seats[safe: seat]??.kind != .human { menuSeat = nil }
            _ = refs
        }
        .onChange(of: preferences.liveActivities) { _, _ in syncLiveActivity() }
        .onChange(of: preferences.displayInBB) { _, _ in syncLiveActivity() }
        .onChange(of: tournamentDetail?.detail) { _, _ in syncLiveActivity() }
    }

    private func syncLiveActivity() {
        liveActivity.sync(
            view: table.view,
            clockOffset: table.clockOffset,
            tournamentDetail: tournamentDetail?.detail,
            displayInBB: preferences.displayInBB,
            enabled: preferences.liveActivities)
    }

    /// Tells voice when the network moves, so it starts ICE again at once (P8.2).
    private func watchNetwork() {
        guard network == nil, let native = voice.native else { return }
        let watcher = NetworkWatcher()
        watcher.start { [weak native] in native?.networkChanged() }
        network = watcher
    }

    /// The felt: the table, or a wait while it is joined.
    @ViewBuilder private var felt: some View {
        if let view = table.view {
            let bounties = tournamentDetail?.seatBounties(forTable: view.tableID) ?? [:]
            TableArena(
                view: model.runout.shown(view),
                model: model,
                table: table,
                sideways: wide && screenWidth < 1000,
                seatBounties: bounties
            ) { seat in
                model.forgetReport()
                menuSeat = seat
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            // The review lies over the felt, never in the zone, so the next hand can be
            // played with it open and nothing at the foot moves (P5D.8).
            .overlay {
                if let detail = model.review.detail {
                    ReviewPanel(lobby: lobby, model: model, table: table, detail: detail)
                }
            }
            .overlay(alignment: .top) {
                VStack(spacing: 4) {
                    NoticeBanner(notice: table.notice)
                    if view.paused == true {
                        PausedByHostBanner(
                            isHost: HomeGameWords.isPrivateHost(view),
                            connected: table.connected
                        ) {
                            table.hostPause(false)
                        }
                    }
                    if let vote = view.hand?.runItTwiceVote {
                        RunItTwicePromptCard(
                            vote: vote,
                            clockOffset: table.clockOffset,
                            connected: table.connected
                        ) { accept in
                            table.runItTwiceVote(accept: accept)
                        }
                    }
                }
            }
        } else {
            ProgressView("Joining the table")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityIdentifier("table.joining")
        }
    }

    private var bar: some View {
        TableBar(
            lobby: lobby, model: model, table: table, showingLog: $showingLog, showingCoach: $showingCoach
        )
            .frame(height: TableMetrics.bar)
    }

    @ViewBuilder private var tournamentHud: some View {
        if let view = table.view, let info = view.tournament {
            TournamentHudStrip(
                info: info,
                detail: tournamentDetail?.detail,
                clockOffset: table.clockOffset,
                displayInBB: preferences.displayInBB
            ) {
                showingTournament = true
            }
        }
    }

    private var tournamentRefreshKey: String {
        guard let view = table.view, let info = view.tournament else { return "" }
        return "\(view.tableID):\(info.status.rawValue):\(info.level):\(info.left):\(view.hand?.handNo ?? 0)"
    }

    @ViewBuilder private var zone: some View {
        if let view = table.view {
            TableZone(
                lobby: lobby, model: model, table: table, view: model.runout.shown(view), rebuying: $rebuying, voice: voice,
                showingVoice: $showingVoice,
                showingTournament: $showingTournament,
                showingHostControls: $showingHostControls,
                tournamentDetail: tournamentDetail?.detail,
                resolvedTournamentID: tournamentDetail?.resolvedTournamentID
            )
            .frame(height: TableMetrics.zone)
        }
    }

    /// The hand number dealt, for the subtle deal haptic and card snap cue (P13.2).
    private var dealKey: Int? {
        table.view?.hand?.handNo
    }

    /// The turn the guest is to act on, for the haptic that marks its start.
    private var turnKey: Int? {
        guard let view = table.view, TableWords.myTurn(view) else { return nil }
        return view.turn?.seq
    }

    /// The hand the guest won chips in, once it is settled, for the win's sound.
    private var winKey: Int? {
        guard let view = table.view.map(model.runout.shown), let hand = view.hand, let result = hand.result,
              let mine = view.you.seat,
              mine < result.winnings.count, result.winnings[mine] > 0
        else { return nil }
        return hand.handNo
    }

    private func react(_ change: TableFeel.Change) {
        let vol = preferences.soundVolume
        switch change {
        case .deal:
            TableSounds.shared.play(.deal, if: preferences.sounds, volume: vol)
        case .turn:
            // A box ticked ahead of the turn (P6.5, P13.1) takes it, without the chime.
            if let view = table.view, let move = model.smartAhead.due(view) {
                if table.connected && !table.pending { _ = table.act(move) }
                return
            }
            TableSounds.shared.play(.turn, if: preferences.sounds, volume: vol)
            if let view = table.view, let text = TableWords.turnText(view) { Self.announce(text, high: true) }
        case .win:
            TableSounds.shared.play(.win, if: preferences.sounds, volume: vol)
        case let .events(newest):
            cueEvents(upTo: newest)
            speak(upTo: newest)
        }
    }

    /// Plays synthesized audio cues (and triggers all-in haptics) for newly arrived events (P13.2).
    private func cueEvents(upTo newest: Int?) {
        guard let newest else { return }
        defer { cuedSeq = newest }
        guard let last = cuedSeq, newest > last else { return }
        let vol = preferences.soundVolume
        let fresh = table.log.filter { $0.event.seq > last }
        var playedAllIn = false
        var playedBet = false
        var playedCheck = false
        var playedFold = false
        var playedLevel = false
        for entry in fresh {
            switch entry.event.kind {
            case .action:
                if entry.event.allIn == true {
                    playedAllIn = true
                } else if let action = entry.event.action {
                    switch action {
                    case .check: playedCheck = true
                    case .fold: playedFold = true
                    case .call, .bet, .raise: playedBet = true
                    default: break
                    }
                }
            case .level:
                playedLevel = true
            default:
                break
            }
        }
        if playedAllIn {
            allInKey += 1
            TableSounds.shared.play(.allIn, if: preferences.sounds, volume: vol)
        } else if playedBet {
            TableSounds.shared.play(.bet, if: preferences.sounds, volume: vol)
        } else if playedCheck {
            TableSounds.shared.play(.check, if: preferences.sounds, volume: vol)
        } else if playedFold {
            TableSounds.shared.play(.fold, if: preferences.sounds, volume: vol)
        }
        if playedLevel {
            TableSounds.shared.play(.levelUp, if: preferences.sounds, volume: vol)
        }
    }

    /// Tells VoiceOver what happened since it was last told, as one announcement: the hand
    /// log's lines, the board's cards and the pots (`TableWords.spokenEvent`). What was
    /// there when the table opened is not read out.
    private func speak(upTo newest: Int?) {
        guard let newest, let view = table.view else { return }
        defer { spokenSeq = newest }
        guard let last = spokenSeq, newest > last else { return }
        let lines = table.log.filter { $0.event.seq > last }.compactMap { TableWords.spokenEvent($0, view) }
        if !lines.isEmpty { Self.announce(lines.joined(separator: ". "), high: false) }
    }

    /// Posts an announcement for VoiceOver; the turn's goes ahead of anything it is reading.
    static func announce(_ text: String, high: Bool) {
        var message = AttributedString(text)
        message.accessibilitySpeechAnnouncementPriority = high ? .high : .default
        AccessibilityNotification.Announcement(message).post()
    }
}

/// The table's feel (P5D.13, P13.2): layered SwiftUI sensoryFeedback haptics (deal, turn,
/// ≤10 s low-clock warning, all-in, pot win) and sound/VoiceOver reactions.
struct TableFeel: ViewModifier {
    enum Change { case deal, turn, win, events(Int?) }

    let dealKey: Int?
    let turnKey: Int?
    let lowClockKey: Int?
    let allInKey: Int
    let winKey: Int?
    let newest: Int?
    let react: (Change) -> Void
    @Environment(Preferences.self) private var preferences

    func body(content: Content) -> some View {
        let hapticsOn = preferences.haptics
        let step1 = content
            .sensoryFeedback(.impact(weight: .light, intensity: 0.6), trigger: dealKey) { (old: Int?, new: Int?) in
                hapticsOn && old != nil && new != nil && new != old
            }
            .sensoryFeedback(.impact(weight: .medium), trigger: turnKey) { (old: Int?, new: Int?) in
                hapticsOn && new != nil && new != old
            }
        let step2 = step1
            .sensoryFeedback(.warning, trigger: lowClockKey) { (old: Int?, new: Int?) in
                hapticsOn && new != nil && new != old
            }
            .sensoryFeedback(.impact(weight: .heavy, intensity: 0.9), trigger: allInKey) { (old: Int, new: Int) in
                hapticsOn && new > old
            }
            .sensoryFeedback(.success, trigger: winKey) { (old: Int?, new: Int?) in
                hapticsOn && new != nil && new != old
            }
        return step2
            .onChange(of: dealKey) { old, new in if old != nil, new != nil, new != old { react(.deal) } }
            .onChange(of: turnKey) { old, new in if new != nil, new != old { react(.turn) } }
            .onChange(of: winKey) { old, new in if new != nil, new != old { react(.win) } }
            .onChange(of: newest, initial: true) { _, newest in react(.events(newest)) }
    }
}

extension Int: @retroactive Identifiable {
    public var id: Int { self }
}

extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}

// MARK: - The invite

/// A private table's link (P6.7a): copy it, or share it with the system's sheet.
struct InviteSheet: View {
    let link: URL
    @State private var copied = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Invite your friends")
                .kitFont(Metrics.textL)
                .foregroundStyle(Palette.gold.color)
            Text(link.absoluteString)
                .font(.footnote.monospaced())
                .foregroundStyle(Palette.paperShade.text)
                .lineLimit(2)
                .textSelection(.enabled)
                .accessibilityIdentifier("invite.link")
            HStack(spacing: 8) {
                Button(copied ? "Copied" : "Copy") {
                    UIPasteboard.general.string = link.absoluteString
                    copied = true
                }
                .buttonStyle(.kit(.amber, wide: true))
                .accessibilityIdentifier("invite.copy")
                ShareLink(
                    item: link, subject: Text("RiverMind Poker"),
                    message: Text("Join my private table at RiverMind Poker (play money only).")
                ) {
                    Text("Share")
                }
                .buttonStyle(.kit(wide: true))
                .accessibilityIdentifier("invite.share")
            }
            Text("This private table is not listed: anyone with the link can join.")
                .kitFont(Metrics.textS)
                .foregroundStyle(Palette.mist.text)
            Button("Close") { dismiss() }
                .accessibilityIdentifier("invite.close")
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .kitPage()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("invite.sheet")
    }
}

// MARK: - The bar

/// Leave, another table, invite, the practice tag and the coach, the hand's number and street
/// over the blinds, chips or big blinds, the hand log and the connection's lamp.
struct TableBar: View {
    let lobby: LobbyModel
    let model: TableModel
    let table: TableConnection
    @Binding var showingLog: Bool
    @Binding var showingCoach: Bool
    @Environment(Preferences.self) private var preferences
    @Environment(MultiTableSession.self) private var multiTable: MultiTableSession?

    var body: some View {
        let view = table.view
        HStack(spacing: 6) {
            Button {
                table.leave()
            } label: {
                // The way back, as a navigation bar's: the word is for VoiceOver.
                Image(systemName: "chevron.backward")
            }
            .buttonStyle(.kit(small: true))
            .accessibilityLabel(view?.you.seat != nil ? "Leave table" : "Lobby")
            .accessibilityIdentifier("table.leave")
            if let multiTable, multiTable.canAddTable {
                Button {
                    multiTable.showLobby()
                } label: {
                    Image(systemName: "plus")
                }
                .buttonStyle(.kit(small: true))
                .accessibilityLabel("Open another table")
                .accessibilityIdentifier("table.addTable")
            }
            if let invite = view?.invite, let link = URL(string: inviteLink(invite)) {
                ShareLink(
                    item: link, subject: Text("RiverMind Poker"),
                    message: Text("Join my private table at RiverMind Poker (play money only).")
                ) {
                    Text("Invite")
                }
                .buttonStyle(.kit(small: true))
                .accessibilityIdentifier("table.invite")
            }
            if view?.practice == true {
                Text("Practice")
                    .font(.system(size: Metrics.textS, weight: .semibold))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 2)
                    .background(Palette.gold.color, in: .capsule)
                    .foregroundStyle(Palette.ink.color)
                    .fixedSize()
                    .accessibilityLabel("Practice: your wallet is not touched")
                // An icon, as the way back and the hand log are: at a practice table the bar
                // holds nine things, and with the word here a phone 402 points wide squeezed
                // this button and the chips' one to a sliver of their first letter.
                Button {
                    showingCoach = true
                } label: {
                    Image(systemName: "graduationcap")
                }
                .buttonStyle(.kit(model.liveCoach ? .blue : .slate, small: true))
                .accessibilityLabel("Strategy coach")
                .accessibilityIdentifier("table.coachButton")
            }
            // The hand over the blinds, in one column: side by side they left the hand's
            // line “#1 ·…” at a practice table.
            VStack(spacing: 1) {
                // The site's bar capitalizes each word of the street (“Pre-Flop”).
                Text(view.map { TableWords.handLine($0).capitalized } ?? "")
                    .font(.system(size: Metrics.textS))
                    .foregroundStyle(Palette.mist.text)
                    .lineLimit(1)
                    // A practice table on a phone 402 points wide leaves the column 56.
                    .minimumScaleFactor(0.6)
                    .accessibilityLabel(view?.hand.map { "Hand #\($0.handNo), \($0.street.rawValue)" } ?? "Waiting for players")
                    .accessibilityIdentifier("table.hand")
                if let view {
                    HStack(spacing: 4) {
                        ArtView(named: "chip-red").frame(width: 12, height: 12)
                        Text(
                            ChipFormat.blinds(
                                small: view.settings.smallBlind, big: view.settings.bigBlind,
                                ante: view.settings.ante, inBB: preferences.displayInBB)
                        )
                            .font(.system(size: Metrics.textS))
                            .foregroundStyle(Palette.paperShade.text)
                            .lineLimit(1)
                            .minimumScaleFactor(0.7)
                    }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(
                        "Blinds \(view.settings.smallBlind)/\(view.settings.bigBlind), \(view.settings.seatCount) seats"
                            + (view.practice == true ? ", practice chips" : ""))
                    .accessibilityIdentifier("table.stakes")
                }
            }
            .frame(maxWidth: .infinity)
            if view != nil {
                // “BB” whichever is shown, as on the site: the button's look says which, and
                // the bar does not move when it is pressed.
                Button("BB") {
                    preferences.displayInBB.toggle()
                }
                .buttonStyle(.kit(chosen: preferences.displayInBB, small: true))
                .accessibilityLabel(preferences.displayInBB ? "Display in big blinds, on" : "Display in chips")
                .accessibilityIdentifier("table.bbToggle")
            }
            Button {
                showingLog = true
            } label: {
                Image(systemName: "list.bullet.rectangle")
            }
            .buttonStyle(.kit(small: true))
            .accessibilityLabel("Hand log")
            .accessibilityIdentifier("table.logButton")
            Lamp(status: table.status, suspended: table.suspended, joins: table.joins)
        }
        .padding(.horizontal, 4)
    }

    private func inviteLink(_ code: String) -> String {
        LobbyWords.inviteLink(origin: lobby.server.origin.absoluteString, code: code)
    }
}

/// Compact quick-switch table pill bar for up to 4 simultaneous tables (P13.4).
/// Shows turn-urgency badges, hole cards, pot, and an optional automatic jump-to-turn toggle.
struct TableSwitcherBar: View {
    let multiTable: MultiTableSession
    @Environment(Preferences.self) private var preferences

    var body: some View {
        HStack(spacing: 6) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(multiTable.pills) { pill in
                        TablePillButton(pill: pill, displayInBB: preferences.displayInBB) {
                            multiTable.focus(pill.id)
                        }
                    }
                    if multiTable.canAddTable {
                        Button {
                            multiTable.showLobby()
                        } label: {
                            Image(systemName: "plus")
                                .font(.system(size: Metrics.textXS, weight: .bold))
                                .padding(.horizontal, 8)
                                .padding(.vertical, 5)
                                .background(Palette.slate.color, in: .capsule)
                                .foregroundStyle(Palette.paper.color)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Add table")
                        .accessibilityIdentifier("table.switcher.add")
                    }
                }
                .padding(.vertical, 2)
            }
            Button {
                preferences.autoJumpTurn.toggle()
            } label: {
                Image(systemName: preferences.autoJumpTurn ? "bolt.fill" : "bolt")
                    .font(.system(size: Metrics.textXS, weight: .semibold))
                    .padding(.horizontal, 7)
                    .padding(.vertical, 5)
                    .background(
                        preferences.autoJumpTurn ? Palette.gold.color : Palette.slate.color,
                        in: .capsule)
                    .foregroundStyle(preferences.autoJumpTurn ? Palette.ink.color : Palette.mist.text)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(
                preferences.autoJumpTurn ? "Auto-jump to turn, on" : "Auto-jump to turn, off")
            .accessibilityIdentifier("table.switcher.autoJump")
        }
        .padding(.horizontal, 4)
        .frame(height: 36)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("table.switcher")
    }
}

/// One pill inside `TableSwitcherBar` or `LobbyView`'s open-tables strip (P13.4).
struct TablePillButton: View {
    let pill: TablePillSummary
    let displayInBB: Bool
    let tap: () -> Void

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let secondsLeft: Int? = pill.turnFinal.map { finalTime in
                max(0, Int((finalTime - (context.date.timeIntervalSince1970 - pill.clockOffset)).rounded(.up)))
            }
            let urgent = pill.isMyTurn && !pill.isActive
            Button(action: tap) {
                HStack(spacing: 5) {
                    if pill.isMyTurn {
                        Circle()
                            .fill((secondsLeft ?? 30) <= 10 ? Palette.redLight.color : Palette.goldLight.color)
                            .frame(width: 7, height: 7)
                    }
                    Text(pill.title)
                        .font(.system(size: Metrics.textXS, weight: .semibold))
                        .foregroundStyle(pill.isActive ? Palette.ink.color : Palette.paper.color)
                    if !pill.holeCards.isEmpty {
                        Text(pill.holeCards.map(Wording.shortCard).joined())
                            .font(.system(size: Metrics.textXS, weight: .bold).monospaced())
                            .foregroundStyle(pill.isActive ? Palette.ink.color : Palette.goldLight.color)
                    }
                    if pill.pot > 0 {
                        Text(ChipFormat.amount(pill.pot, bigBlind: pill.bigBlind, inBB: displayInBB))
                            .font(.system(size: Metrics.textXS).monospacedDigit())
                            .foregroundStyle(pill.isActive ? Palette.ink.color.opacity(0.85) : Palette.paperShade.text)
                    }
                    if let secondsLeft {
                        Text("\(secondsLeft)s")
                            .font(.system(size: 10, weight: .bold).monospacedDigit())
                            .foregroundStyle(
                                pill.isActive
                                    ? Palette.ink.color
                                    : (secondsLeft <= 10 ? Palette.redLight.color : Palette.goldLight.color))
                    }
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 5)
                .background(
                    pill.isActive
                        ? Palette.gold.color
                        : (urgent ? Palette.amberDeep.color : Palette.deepSlate.color),
                    in: .capsule)
                .overlay(
                    Capsule().strokeBorder(
                        pill.isActive
                            ? Palette.goldLight.color
                            : (urgent ? Palette.gold.color : Palette.slate.color),
                        lineWidth: urgent || pill.isActive ? 1.5 : 1))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(
                "\(pill.title)"
                    + (pill.isMyTurn ? ", your turn" : "")
                    + (secondsLeft.map { ", \($0) seconds left" } ?? "")
                    + (pill.isActive ? ", active" : ""))
            .accessibilityIdentifier("table.pill.\(pill.id)")
        }
    }
}

/// The connection's lamp: green when the table is live, amber while it rejoins.
struct Lamp: View {
    let status: ConnectionStatus
    let suspended: Bool
    let joins: Int

    var body: some View {
        Circle()
            .fill(status == .open ? Palette.green.color : status == .connecting ? Palette.amber.color : Palette.red.color)
            .frame(width: 10, height: 10)
            .padding(4)
            .accessibilityElement()
            .accessibilityLabel("Connection, \(word)")
            #if DEBUG
                // The UI tests count the sockets the connection opened (P5D.3).
                .accessibilityValue("Joins \(joins)")
            #endif
            .accessibilityIdentifier("table.status")
    }

    private var word: String {
        switch status {
        case .idle: suspended ? "suspended" : "idle"
        case .connecting: "connecting"
        case .open: "open"
        case .closed: "closed"
        }
    }
}

/// A short message over the top of the table, such as a refused request, gone after a while.
struct NoticeBanner: View {
    let notice: Notice?
    @State private var shown: Notice?

    var body: some View {
        Group {
            if let shown {
                Text(shown.text)
                    .font(.system(size: Metrics.textS))
                    .foregroundStyle(Palette.paper.color)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .kitFrame(.danger)
                    .padding(.top, 6)
                    .padding(.horizontal, 16)
                    .accessibilityIdentifier("table.notice")
                    .transition(.opacity)
            }
        }
        .allowsHitTesting(false)
        .task(id: notice) {
            shown = notice
            guard notice != nil else { return }
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { shown = nil }
        }
    }
}

// MARK: - The zone

/// The foot of the screen: the seat tools and the line about the hand, the join panel for
/// someone watching, the refill at a practice table, or on the guest's turn the action panel
/// over all of it.
struct TableZone: View {
    let lobby: LobbyModel
    let model: TableModel
    let table: TableConnection
    let view: TableView
    @Binding var rebuying: Bool
    let voice: AppVoice
    @Binding var showingVoice: Bool
    /// The sheet with a tournament's lobby, clock, standings & railbird switcher (P11.6, P16.1, P16.2).
    @Binding var showingTournament: Bool
    /// The private home-game host controls sheet (P14.1).
    @Binding var showingHostControls: Bool
    var tournamentDetail: TournamentDetailResponse? = nil
    var resolvedTournamentID: String? = nil
    @Environment(Preferences.self) private var preferences
    /// The sheet of friends to invite to this table (P11.4).
    @State private var invitingFriends = false

    var body: some View {
        ZStack(alignment: .bottom) {
            if TableWords.me(view) == nil, let info = view.tournament {
                TournamentJoinPanel(
                    lobby: lobby,
                    table: table,
                    view: view,
                    info: info,
                    detail: tournamentDetail,
                    resolvedTournamentID: resolvedTournamentID,
                    showing: $showingTournament
                )
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            } else if TableWords.me(view) == nil {
                JoinPanel(lobby: lobby, model: model, table: table, view: view)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            } else {
                VStack(spacing: TableMetrics.gap) {
                    SeatTools(
                        model: model, table: table, view: view, rebuying: $rebuying, voice: voice,
                        showingVoice: $showingVoice, invitingFriends: $invitingFriends,
                        showingTournament: $showingTournament, showingHostControls: $showingHostControls
                    )
                    .frame(height: ButtonPalette.smallHeight)
                    .sheet(isPresented: $invitingFriends) {
                        FriendInviteSheet(lobby: lobby, tableID: view.tableID)
                    }
                    DockLine(model: model, table: table, view: view)
                    Spacer(minLength: 0)
                }
                .padding(.top, 6)
                // Under the turn's panel they are not drawn: a row that scrolls showed a
                // sliver of its last button past the panel's round corner.
                .opacity(view.you.legal != nil && view.hand != nil && view.turn != nil ? 0 : 1)
                if let legal = view.you.legal, let hand = view.hand, let turn = view.turn {
                    ActionPanelView(
                        legal: legal, hand: hand, turnSeq: turn.seq,
                        disabled: !table.connected || table.pending,
                        bigBlind: view.settings.bigBlind,
                        myStack: TableWords.me(view)?.stack ?? 0,
                        keys: preferences.shortcuts
                    ) { action, amount in
                        model.notePracticeAction()
                        table.act(action, amount: amount)
                    }
                    .transition(.opacity)  // it never slides: nothing moves under a finger
                }
            }
        }
        // A multi-table tournament moved the guest to another of its tables: follow them there.
        .onChange(of: TournamentWords.tableToFollow(view.tournament, shown: view.tableID)) { _, next in
            if let next { table.follow(next) }
        }
    }
}

/// The line about the hand while it is not the guest's turn, and the refill at a practice
/// table once out of chips. It stands above the main buttons' row, never in it.
struct DockLine: View {
    let model: TableModel
    let table: TableConnection
    let view: TableView
    @Environment(Preferences.self) private var preferences

    /// The settled hand on the felt, when the guest was dealt into it: it can be reviewed.
    private var settled: Int? {
        guard let hand = view.hand, hand.result != nil, TableWords.dealtIn(view) else { return nil }
        return hand.handNo
    }

    var body: some View {
        if TableWords.busted(view) && view.practice == true {
            // The line and the buttons fit the 56 points between the seat tools and the main
            // row (110 − 54): 13 + 2 + 40. At the small size and 6 apart they took 62, and the
            // refill stood 6 points into Call's place (P6A.13, read from CI's layout check).
            VStack(spacing: 2) {
                Text("You are out of practice chips.")
                    .font(.system(size: Metrics.textXS))
                    .lineLimit(1)
                    .frame(height: 13)
                    .foregroundStyle(Palette.mist.text)
                HStack(spacing: 8) {
                    Button(TableWords.refillText(view)) { table.refill() }
                        .buttonStyle(.kit(.amber, small: true))
                        .disabled(!table.connected)
                        .accessibilityIdentifier("table.refill")
                    reviewButton
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Out of practice chips")
            .accessibilityIdentifier("table.outOfChips")
        } else if PreAction.offered(view) {
            // Ahead of the turn (P6.5, expanded in P13.1): in the line's place, above the main
            // buttons' row and never in it. Single horizontal row so zero layout shift.
            let options = SmartAheadOfTurn.options(for: view)
            let bb = view.settings.bigBlind
            let inBB = preferences.displayInBB
            ViewThatFits(in: .horizontal) {
                preActionRow(options: options, bigBlind: bb, inBB: inBB)
                KitScrollRow {
                    preActionRow(options: options, bigBlind: bb, inBB: inBB)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 20)
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Before your turn")
        } else if TableWords.canShowCards(view) {
            VStack(spacing: 2) {
                Text(TableWords.dockLine(view))
                    .font(.system(size: Metrics.textXS))
                    .lineLimit(1)
                    .frame(height: 13)
                    .foregroundStyle(Palette.mist.text)
                    .accessibilityIdentifier("table.dock")
                HStack(spacing: 8) {
                    Button("Show cards") { table.showCards() }
                        .buttonStyle(.kit(.amber, small: true))
                        .disabled(!table.connected)
                        .accessibilityIdentifier("table.showCards")
                    if TableWords.canMuckCards(view, autoMuckLosing: preferences.autoMuckLosing) {
                        Button("Muck") { table.muckCards() }
                            .buttonStyle(.kit(small: true))
                            .disabled(!table.connected)
                            .accessibilityIdentifier("table.muckCards")
                    }
                    rabbitHuntButton
                    reviewButton
                }
            }
            .frame(maxWidth: .infinity)
        } else {
            HStack(spacing: 8) {
                let baseLine = TableWords.dockLine(view)
                let shownLine = baseLine.isEmpty && view.you.sitOutNextBB == true ? "Sitting out next BB" : baseLine
                Text(shownLine)
                    .font(.system(size: Metrics.textS))
                    .foregroundStyle(Palette.mist.text)
                    .multilineTextAlignment(.center)
                    .accessibilityIdentifier("table.dock")
                rabbitHuntButton
                reviewButton
            }
            .frame(maxWidth: .infinity, minHeight: 20)
        }
    }

    /// Opt-in post-fold Rabbit Hunt button on private tables (P14.1, D-41).
    @ViewBuilder private var rabbitHuntButton: some View {
        if view.you.canRabbitHunt == true, view.hand?.rabbitHunt == nil {
            Button("Rabbit hunt") { table.rabbitHunt() }
                .buttonStyle(.kit(.gold, small: true))
                .disabled(!table.connected)
                .accessibilityIdentifier("table.rabbitHunt")
        }
    }

    /// “Review hand” beside the line, once a hand the guest played has settled. It stands
    /// above the main buttons' row, as the refill does.
    @ViewBuilder private var reviewButton: some View {
        if let settled {
            Button("Review hand") { Task { await model.openReview(handNo: settled) } }
                .buttonStyle(.kit(small: true))
                .disabled(model.review.loading)
                .accessibilityIdentifier("table.reviewHand")
        }
    }

    private func preActionRow(options: [TablePreAction], bigBlind: Int, inBB: Bool) -> some View {
        HStack(spacing: 6) {
            ForEach(options, id: \.id) { option in
                let on = model.smartAhead.choice?.id == option.id
                let label = option.label(bigBlind: bigBlind, inBB: inBB)
                Button {
                    model.smartAhead.choose(option, !on, in: view)
                } label: {
                    Label(label, systemImage: on ? "checkmark.square.fill" : "square")
                }
                .buttonStyle(.kit(chosen: on, small: true))
                .accessibilityLabel(label)
                .accessibilityHint(option.hint)
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityIdentifier("table.pre.\(option.id)")
            }
        }
    }
}

/// Sit out or back in, the practice opponent, the reactions and the rebuy, in one row.
struct SeatTools: View {
    let model: TableModel
    let table: TableConnection
    let view: TableView
    @Binding var rebuying: Bool
    let voice: AppVoice
    @Binding var showingVoice: Bool
    @Binding var invitingFriends: Bool
    @Binding var showingTournament: Bool
    @Binding var showingHostControls: Bool
    @Environment(Preferences.self) private var preferences

    var body: some View {
        ViewThatFits(in: .horizontal) {
            row
            KitScrollRow {
                row
            }
        }
        .frame(maxWidth: .infinity)
    }

    private var row: some View {
        HStack(spacing: 6) {
            VoiceButtons(voice: voice, showing: $showingVoice)
            if view.you.sittingOut || view.you.sittingOutNext {
                Button("I’m back") { table.sitIn() }
                    .buttonStyle(.kit(.green, small: true))
                    .accessibilityIdentifier("table.sitIn")
            } else {
                Button("Sit out") { table.sitOut() }
                    .buttonStyle(.kit(small: true))
                    .accessibilityLabel("Sit out next hand")
                    .accessibilityIdentifier("table.sitOut")
            }
            if HomeGameWords.canSitOutNextBB(view) {
                let queued = view.you.sitOutNextBB == true
                Button(queued ? "Next BB ✓" : "Sit out next BB") {
                    table.sitOutNextBB(!queued)
                }
                .buttonStyle(.kit(chosen: queued, small: true))
                .disabled(!table.connected)
                .accessibilityLabel(queued ? "Sit out next big blind, active" : "Sit out next big blind")
                .accessibilityAddTraits(queued ? .isSelected : [])
                .accessibilityIdentifier("table.sitOutNextBB")
            }
            if HomeGameWords.isPrivateHost(view) {
                Button("Host") { showingHostControls = true }
                    .buttonStyle(.kit(view.paused == true ? .amber : .slate, small: true))
                    .accessibilityLabel("Host controls")
                    .accessibilityIdentifier("table.hostControls")
            }
            if view.practice == true && model.opponents.count > 1 {
                Menu {
                    ForEach(model.opponents) { option in
                        let current = option.kind == (model.asked ?? model.opponent)
                        Button {
                            Task { await model.playAgainst(option.kind) }
                        } label: {
                            if current { Label(option.label, systemImage: "checkmark") } else { Text(option.label) }
                        }
                        .disabled(!table.connected || current)
                    }
                } label: {
                    Text("Opponent")
                }
                .buttonStyle(.kit(small: true))
                .accessibilityIdentifier("table.opponent")
            }
            if let info = view.tournament {
                // The tournament's level, clock and places (P11.6), in a sheet over the table;
                // a tournament seats only those who register, so it takes the Invite's place.
                Button(TournamentWords.tag(info)) { showingTournament = true }
                    .buttonStyle(.kit(.blue, small: true))
                    .accessibilityIdentifier("table.tournament")
            } else if view.practice != true {
                // Friends to invite here (P11.4): a sheet over the table, as the seat tools' rule asks.
                Button("Invite") { invitingFriends = true }
                    .buttonStyle(.kit(small: true))
                    .accessibilityIdentifier("table.inviteFriends")
            }
            Menu {
                ForEach(Safety.reactions, id: \.kind) { option in
                    Button(option.text) { table.react(option.kind) }
                }
            } label: {
                Text("React")
            }
            .buttonStyle(.kit(small: true))
            .disabled(!table.connected)
            .accessibilityIdentifier("table.react")
            if TableWords.me(view)?.leaving == false, HomeGameWords.isCashTable(view) {
                let room = TableWords.rebuyRoom(view)
                let autoActive = view.you.autoRebuy != nil && view.you.autoRebuy?.mode != .off
                Button(room > 0 ? "Rebuy" : (autoActive ? "Auto-top-up ✓" : "Auto-top-up")) {
                    rebuying = true
                }
                .buttonStyle(.kit(chosen: autoActive, small: true))
                .accessibilityLabel(room > 0 ? "Rebuy and auto-top-up" : "Auto-top-up")
                .accessibilityIdentifier("table.rebuy")
            }
            if let pending = TableWords.pendingRebuyText(view) {
                Text(pending)
                    .font(.system(size: Metrics.textXS))
                    .foregroundStyle(Palette.greenLight.color)
                    .accessibilityIdentifier("table.pendingRebuy")
            } else if let autoLabel = HomeGameWords.autoRebuySummary(
                view.you.autoRebuy, maxBuyIn: view.settings.maxBuyIn, bigBlind: view.settings.bigBlind,
                inBB: preferences.displayInBB)
            {
                Text(autoLabel)
                    .font(.system(size: Metrics.textXS))
                    .foregroundStyle(Palette.goldLight.color)
                    .accessibilityIdentifier("table.autoRebuySummary")
            } else if let arriving = model.arriving {
                Text("\(arriving.label) sits down after this hand")
                    .font(.system(size: Metrics.textXS))
                    .foregroundStyle(Palette.greenLight.color)
                    .lineLimit(2)
            }
        }
    }
}

/// For someone without a seat: a held seat to buy into, a place in line, or watching.
struct JoinPanel: View {
    let lobby: LobbyModel
    let model: TableModel
    let table: TableConnection
    let view: TableView
    @State private var buyIn = 0

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let now = context.date.timeIntervalSince1970 - table.clockOffset
            let holdLeft = view.you.hold?.until.map { max(0, Int(($0 - now).rounded(.up))) }
            let balance = table.balance ?? lobby.balance
            let effectiveMin = HomeGameWords.effectiveMinBuyIn(view)
            let short = balance.map { $0 < effectiveMin } ?? false
            VStack(spacing: 6) {
                Text(TableWords.joinLine(view, holdLeft: holdLeft, short: short))
                    .font(.system(size: Metrics.textS))
                    .foregroundStyle(Palette.mist.text)
                    .multilineTextAlignment(.center)
                    .accessibilityIdentifier("table.you")
                if let ratHole = HomeGameWords.ratHoleNotice(view) {
                    Text(ratHole)
                        .font(.system(size: Metrics.textXS, weight: .medium))
                        .foregroundStyle(Palette.goldLight.color)
                        .multilineTextAlignment(.center)
                        .accessibilityIdentifier("table.ratHoleNotice")
                }
                buttons(short: short, balance: balance, effectiveMin: effectiveMin)
            }
            .padding(10)
            .frame(maxWidth: .infinity)
            .kitFrame(.inset)
            .padding(.top, 6)
        }
    }

    @ViewBuilder private func buttons(short: Bool, balance: Int?, effectiveMin: Int) -> some View {
        if let hold = view.you.hold, hold.ready {
            HStack(spacing: 8) {
                TextField("Buy-in", value: $buyIn, format: .number)
                    .keyboardType(.numberPad)
                    .multilineTextAlignment(.trailing)
                    .textFieldStyle(KitFieldStyle())
                    .frame(width: 110)
                    .accessibilityLabel("Buy-in")
                    .accessibilityIdentifier("table.buyIn")
                Button("Sit down") { table.sit(seat: hold.seat, buyIn: buyIn) }
                    .buttonStyle(.kit(.amber, small: true))
                    .disabled(short || !table.connected)
                    .accessibilityIdentifier("table.sitDown")
                Button("Give up") { Task { await model.giveUpHold() } }
                    .buttonStyle(.kit(small: true))
                    .disabled(model.busy)
            }
            Text(HomeGameWords.effectiveBuyInHint(view))
                .font(.system(size: Metrics.textXS))
                .foregroundStyle(Palette.haze.text)
                .onAppear {
                    let most = min(view.settings.maxBuyIn, balance ?? .max)
                    buyIn = max(effectiveMin, most)
                }
        } else if view.you.hold != nil {
            Button("Give up the seat") { Task { await model.giveUpHold() } }
                .buttonStyle(.kit(small: true))
                .disabled(model.busy)
                .accessibilityIdentifier("table.giveUp")
        } else if view.you.waitlistPosition != nil {
            Button("Leave the line") { Task { await lobby.leaveWaitlist(at: view.tableID) } }
                .buttonStyle(.kit(small: true))
                .accessibilityIdentifier("table.leaveLine")
        } else {
            let room = TableWords.hasSeatRoom(view)
            Button(room ? "Sit down" : "Join the waitlist") {
                Task {
                    if room {
                        await lobby.takeSeat(at: view.tableID, on: table)
                    } else {
                        _ = await lobby.joinWaitlist(at: view.tableID)
                    }
                }
            }
            .buttonStyle(.kit(.amber, small: true))
            .disabled(short || lobby.busy != nil)
            .accessibilityIdentifier("table.sit")
        }
    }
}

// MARK: - The review

/// A finished hand of this table, over the felt (P5D.8): its number, a line that says when
/// it is the guest's turn at the table, and the replayer. Its frame is the felt's, so the
/// zone and its buttons stay where they are while it is open.
struct ReviewPanel: View {
    let lobby: LobbyModel
    let model: TableModel
    let table: TableConnection
    let detail: HandDetail

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Hand #\(detail.hand.handNo)")
                    .font(.system(size: Metrics.textM))
                    .foregroundStyle(Palette.gold.color)
                Spacer()
                Button("Close") { model.review.close() }
                    .buttonStyle(.kit(small: true))
                    .accessibilityIdentifier("review.close")
            }
            // Always one line, so the steps below never move when the turn comes round.
            Group {
                if let view = table.view, TableWords.myTurn(view) {
                    Text("Your turn at the table").foregroundStyle(Palette.goldLight.color)
                } else {
                    Text((detail.hand.practice == true ? "Practice · " : "") + "Blinds \(detail.hand.smallBlind)/\(detail.hand.bigBlind)")
                        .foregroundStyle(Palette.paperShade.text)
                }
            }
            .font(.system(size: Metrics.textS))
            .lineLimit(1)
            .accessibilityIdentifier("review.line")
            ScrollView(.vertical, showsIndicators: true) {
                let seatRefs = Dictionary(
                    uniqueKeysWithValues: (table.view?.seats ?? []).compactMap { seat -> (Int, String)? in
                        guard let seat, seat.kind == .human, let ref = seat.ref else { return nil }
                        return (seat.seat, ref)
                    })
                HandReplayView(
                    detail: detail,
                    client: lobby.client,
                    lifelikeAvailable: lobby.config?.bots.contains(where: {
                        $0.kind == "lifelike" && $0.plays(seats: detail.seats.count)
                    }) == true,
                    seatRefs: seatRefs
                ) { actionIndex, bot in
                    model.review.close()
                    await model.startSetupExtended(
                        PracticeSetupExtendedRequest(
                            kind: .replay, bot: bot, handID: detail.hand.handID, actionIndex: actionIndex))
                }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .kitFrame(.raised)
        .padding(4)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Hand review")
        .accessibilityIdentifier("review")
    }
}
