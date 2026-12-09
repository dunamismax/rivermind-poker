import Foundation
import Observation

/// The lobby (P5D.6), as the site's `NlLobby.svelte` and `LobbyTables.svelte` have it:
/// the guest and their wallet, one-click practice against each labelled bot, the open
/// tables with the seat and blind filters, quick seat, sitting down, holds and the
/// waitlist, the new-table form with private tables and their invites, and an invite
/// a friend sent. It makes or renews the guest and reads what the server offers first.
/// Every request goes through `APIClient`, one for each thing the guest does, and the
/// table list is read again every few seconds while the lobby is on screen, as a page's is.
@MainActor
@Observable
public final class LobbyModel {
    public enum State: Equatable, Sendable {
        case loading
        case ready(ConfigResponse, guest: SessionResponse)
        /// The server no longer serves this build (P5D.11): it names the oldest it does.
        case updateNeeded(oldest: Int)
        /// The guest was deleted (P5D.11); `erased` is false while a hand under way still
        /// held their seat, whose chips and data go when it ends.
        case deleted(erased: Bool)
        case failed(String)
    }

    public private(set) var state: State = .loading
    public let server: Server
    /// Play chips in the wallet, once known.
    public private(set) var balance: Int?
    /// The wallet as last read, with its bankroll and reloads (P11.2).
    public private(set) var wallet: WalletResponse?
    /// The open tables that match `filters`, once read.
    public private(set) var tables: [TableSummary]?
    /// The table list's filters; setting them reads the list again.
    public var filters = TableFilters() {
        didSet { if filters != oldValue { tablesTask?.cancel(); tablesTask = Task { await refreshTables() } } }
    }
    /// The new-table form's choices.
    public var form = NewTableForm()
    /// Selected practice table size (`2`, `6`, or `9` seats, P15.3).
    public var practiceSeats: Int = 2
    /// Selected practice stack depth (`20`, `40`, `100`, or `200` BB, P15.3).
    public var practiceStackBB: Int = 100
    /// Persistent SM-2 mastery progress across all 10 strategy drill packs (P15.3).
    public private(set) var drillProgress: DrillProgressResponse?
    /// What the guest asked for that is still on its way, so its button can say so.
    public private(set) var busy: Busy?
    /// The last request the server refused or that failed, in words.
    public private(set) var error: String?
    /// An invite the guest opened, and the table it is for once read.
    public private(set) var invite: InviteState?
    /// A private table the guest just made, whose invite the table offers at once (P6.7a).
    /// The table screen clears it once it has shown the invite.
    public var madePrivate: String?
    private var tablesTask: Task<Void, Never>?

    /// What is on its way.
    public enum Busy: Sendable, Hashable {
        case practice(bot: String?)
        case setup
        case playNow
        case quickSeat
        case table(String)
        case newTable
        case invite
        case reload(ReloadKind)
    }

    /// An invite code, and what the server said of it.
    public struct InviteState: Sendable, Hashable {
        public var code: String
        public var table: TableSummary?
        /// The invite could not be read: closed, expired or unknown, in the server's words.
        public var error: String?
        /// The invited table refused the seat or the line asked for from another table (P6A.3).
        public var refused: String?
    }
    /// The guest's API client, shared with the table screen.
    public let client: APIClient

    /// The server's config, once the lobby has read it.
    public var config: ConfigResponse? {
        if case let .ready(config, _) = state { return config }
        return nil
    }
    /// The build checked against the server's oldest: this one, or in a debug build's
    /// UI test an older one it pretends to be.
    private let build: Int

    public init(client: APIClient, build: Int = AppBuild.number) {
        self.client = client
        self.server = client.server
        self.build = build
    }

    /// One-click practice (P6.0b, P15.3): the guest's practice table, followed by `table`, at
    /// 2, 6 or 9 seats and 20/40/100/200 BB against RiverMind Easy or the trained bot `bot`.
    public func practice(
        bot: String? = nil, seats: Int? = nil, stackBB: Int? = nil, on table: TableConnection
    ) async throws {
        let started: PracticeResponse
        if seats != nil || stackBB != nil {
            started = try await client.practiceExtended(
                PracticeExtendedRequest(bot: bot, seats: seats, stackBB: stackBB))
        } else {
            started = try await client.practice(PracticeRequest(bot: bot))
        }
        if table.tableID != started.tableID || table.status == .idle { table.follow(started.tableID) }
    }

    /// The lobby's practice button: as `practice`, with its failure shown.
    public func startPractice(
        bot: String? = nil, seats: Int? = nil, stackBB: Int? = nil, on table: TableConnection
    ) async {
        await run(.practice(bot: bot)) {
            try await self.practice(bot: bot, seats: seats, stackBB: stackBB, on: table)
        }
    }

    /// Start a set-up practice hand from a finished replay decision or a focused drill (P8.6, P10.6).
    public func startPracticeSetup(_ request: PracticeSetupRequest, on table: TableConnection) async {
        await run(.setup) {
            let started = try await self.client.practiceSetup(request)
            table.follow(started.tableID)
        }
    }

    /// Start a set-up practice hand from any 2..9 seat replay decision or any of the 10 drills (P15.3).
    public func startPracticeSetupExtended(_ request: PracticeSetupExtendedRequest, on table: TableConnection) async {
        await run(.setup) {
            let started = try await self.client.practiceSetupExtended(request)
            table.follow(started.tableID)
        }
    }

    /// `GET /api/drills/progress`: load the 10-pack strategy drill catalog & SM-2 mastery state (P15.3).
    public func refreshDrillProgress() async {
        guard let progress = try? await client.drillProgress() else { return }
        drillProgress = progress
    }

    // MARK: - The wallet and the tables

    /// `GET /api/wallet`: the balance, for the buy-ins and the list's “Sit down”.
    public func refreshWallet() async {
        guard let wallet = try? await client.wallet() else { return }
        self.wallet = wallet
        balance = wallet.balance
    }

    /// Reads the wallet every `seconds` until the task is cancelled, as a page does while its
    /// lobby shows (`+page.svelte`, every 3 seconds): leaving a table mid-hand cashes out only
    /// when that hand ends, a moment after the lobby is back, and until the app read the
    /// wallet again its “Sit down” and “Join the waitlist” stayed off for chips it already had.
    public func watchWallet(every seconds: Double = 3) async {
        while !Task.isCancelled {
            await refreshWallet()
            try? await Task.sleep(for: .seconds(seconds))
        }
    }

    /// `POST /api/wallet/reload`: claims the daily bonus or a bust reload (P11.2).
    public func claimReload(_ kind: ReloadKind) async {
        guard busy == nil else { return }
        await run(.reload(kind)) {
            let wallet = try await self.client.reload(kind)
            self.wallet = wallet
            self.balance = wallet.balance
        }
    }

    /// `GET /api/tables` with the filters. An answer to filters that have changed since is
    /// dropped, as the page drops it.
    public func refreshTables() async {
        let asked = filters
        do {
            let listed = try await client.tables(
                seats: asked.seats, bigBlind: asked.bigBlind, open: asked.openOnly ? true : nil,
                maxBuyInBB: asked.maxBuyInBB, ante: asked.ante)
            if asked == filters { tables = listed.tables }
        } catch is CancellationError {
            return
        } catch {
            if asked == filters { self.error = "Could not load the tables: \(error.localizedDescription)" }
        }
    }

    /// Reads the table list every `seconds` until the task is cancelled, as a page does
    /// while its lobby shows (`LobbyTables.svelte`, every 3 seconds).
    public func watchTables(every seconds: Double = 3) async {
        while !Task.isCancelled {
            await refreshTables()
            try? await Task.sleep(for: .seconds(seconds))
        }
    }

    /// “Play now”, the lobby's first button: the busiest open table of any size and any
    /// blinds, or a new one with bots, whatever the list's filters say.
    public func playNow(on table: TableConnection) async {
        await run(.playNow) {
            let seat = try await self.client.quickSeat(QuickSeatRequest())
            self.arrive(seat, on: table)
        }
    }

    /// Quick seat: the busiest table that fits the filters, or a new one with bots.
    public func quickSeat(on table: TableConnection) async {
        await run(.quickSeat) {
            let seat = try await self.client.quickSeat(
                QuickSeatRequest(seats: self.filters.seats, bigBlind: self.filters.bigBlind))
            self.arrive(seat, on: table)
        }
    }

    /// “Sit down” at a listed or invited table: a seat now, or held until a bot there
    /// finishes its hand, and taken as soon as it is ready.
    public func takeSeat(at id: String, invite code: String? = nil, on table: TableConnection) async {
        await run(.table(id)) {
            let seat = try await self.client.takeSeat(table: id, SeatRequest(invite: code))
            self.arrive(seat, on: table)
        }
    }

    /// “Give up” a seat held at a listed table.
    public func giveUpHold(at id: String) async {
        await run(.table(id)) { try await self.client.giveUpSeat(table: id) }
    }

    /// “Join the waitlist” of a full table; a seat is held for the guest when one opens.
    @discardableResult
    public func joinWaitlist(at id: String, invite code: String? = nil) async -> Int? {
        var position: Int?
        await run(.table(id)) {
            position = try await self.client.joinWaitlist(
                table: id, WaitlistRequest(invite: code)
            ).position
        }
        return position
    }

    /// “Leave the line”.
    public func leaveWaitlist(at id: String) async {
        await run(.table(id)) { try await self.client.leaveWaitlist(table: id) }
    }

    /// “Watch” a listed table, or go back to the guest's seat there.
    public func watch(_ id: String, on table: TableConnection) {
        table.follow(id)
    }

    /// “Sit down” on the new-table form: a table with the form's choices, the guest in seat 0.
    public func newTable(_ config: ConfigResponse, on table: TableConnection) async {
        let request = form.normalized(config: config, balance: balance).request
        await run(.newTable) {
            let created = try await self.client.newTable(request)
            self.madePrivate = request.isPrivate == true ? created.tableID : nil
            table.follow(created.tableID)
            await self.refreshWallet()
        }
    }

    // MARK: - Invites

    /// Opens an invite from a link or a code: reads the table it is for (`GET /api/invites`).
    public func openInvite(_ code: String) async {
        invite = InviteState(code: code)
        do {
            let listed = try await client.invite(code)
            if invite?.code == code { invite?.table = listed }
        } catch is CancellationError {
            return
        } catch {
            if invite?.code == code { invite?.error = error.localizedDescription }
        }
    }

    /// Takes a seat at the invited table, or joins its waitlist when it is full.
    public func acceptInvite(on table: TableConnection) async {
        guard let state = invite, let listed = state.table else { return }
        if LobbyWords.hasRoom(listed) || listed.hold != nil {
            await takeSeat(at: listed.tableID, invite: state.code, on: table)
            if error == nil { invite = nil }
        } else if await joinWaitlist(at: listed.tableID, invite: state.code) != nil {
            await openInvite(state.code)
        }
    }

    /// “Leave and join” an invite opened while the guest is at a table (P6A.3). The invited
    /// table's seat is taken first, and the table the guest is at is left only once it has
    /// been, so a refusal leaves them where they were, seated and dealt in. A full table's
    /// line is joined the same way, and leaving then goes to the lobby, which shows the
    /// guest's place in it. An invite to the table the guest is watching takes a seat there.
    public func leaveAndAcceptInvite(on table: TableConnection) async {
        guard busy == nil, let state = invite, let listed = state.table else { return }
        let here = table.tableID == listed.tableID
        busy = .invite
        defer { busy = nil }
        invite?.refused = nil
        do {
            if LobbyWords.hasRoom(listed) || listed.hold != nil {
                let seat = try await client.takeSeat(table: listed.tableID, SeatRequest(invite: state.code))
                if !here { table.leave() }
                if invite?.code == state.code { invite = nil }
                arrive(seat, on: table)
            } else {
                _ = try await client.joinWaitlist(table: listed.tableID, WaitlistRequest(invite: state.code))
                if !here { table.leave() }
                await openInvite(state.code)
                await refreshWallet()
            }
        } catch is CancellationError {
            return
        } catch {
            if invite?.code == state.code { invite?.refused = error.localizedDescription }
        }
    }

    /// Puts the invite away.
    public func dismissInvite() {
        invite = nil
    }

    // MARK: - Running a request

    private func arrive(_ seat: SeatResponse, on table: TableConnection) {
        table.balance = balance
        table.arrive(seat, buyIn: nil)
        Task { await refreshWallet() }
    }

    /// Runs what the guest asked for with its button marked busy, and shows a refusal or a
    /// failure in words. The table list is read again afterwards.
    private func run(_ what: Busy, _ work: @escaping @MainActor () async throws -> Void) async {
        busy = what
        error = nil
        defer { busy = nil }
        do {
            try await work()
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
        await refreshTables()
    }

    /// `GET /api/config`, then `POST /api/session`, as a page does on load. The config
    /// comes first so that a build the server no longer serves asks to be updated before
    /// it makes a guest.
    public func load() async {
        state = .loading
        do {
            let config = try await client.config()
            guard AppBuild.isSupported(by: config, build: build) else {
                state = .updateNeeded(oldest: config.oldestAppBuild ?? AppBuild.number)
                return
            }
            let guest = try await client.startSession()
            balance = guest.balance
            form = form.normalized(config: config, balance: guest.balance)
            state = .ready(config, guest: guest)
        } catch is CancellationError {
            return
        } catch {
            state = .failed(error.localizedDescription)
        }
    }

    /// The app signed in or out (P11.1), so the session may now be another player's. A table
    /// followed as the player before is let go, and the lobby shows the player the app now
    /// is, without passing through `.loading`, so a profile pushed over it stays.
    public func accountChanged(leaving table: TableConnection? = nil) async {
        guard case let .ready(config, before) = state else { return await load() }
        do {
            let guest = try await client.startSession()
            if guest.playerID != before.playerID {
                table?.disconnect()
                table?.forgetTable()
            }
            balance = guest.balance
            state = .ready(config, guest: guest)
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Deletes this guest and their data (P5D.11), after the screen has asked twice. The
    /// table connection lets go of the table first, so it does not try to rejoin.
    public func deleteGuest(leaving table: TableConnection? = nil) async {
        table?.disconnect()
        do {
            let answer = try await client.deleteGuest()
            table?.forgetTable()
            state = .deleted(erased: answer.erased)
        } catch is CancellationError {
            return
        } catch {
            state = .failed(error.localizedDescription)
        }
    }
}

/// The table list's filters (`LobbyTables.svelte`): nil is “Any”.
public struct TableFilters: Sendable, Hashable {
    public var seats: Int?
    public var bigBlind: Int?
    /// Only tables with a seat a person can take.
    public var openOnly = false
    /// Optional buy-in depth filter (`100` for standard, `200` for deep cash; nil = Any, P13.3).
    public var maxBuyInBB: Int?
    /// Optional cash ante filter (`true` = ante tables, `false` = no ante, nil = Any, P13.3).
    public var ante: Bool?

    public init(
        seats: Int? = nil, bigBlind: Int? = nil, openOnly: Bool = false, maxBuyInBB: Int? = nil, ante: Bool? = nil
    ) {
        self.seats = seats
        self.bigBlind = bigBlind
        self.openOnly = openOnly
        self.maxBuyInBB = maxBuyInBB
        self.ante = ante
    }
}

/// The new-table form (`NlLobby.svelte`): its defaults, and the rules that keep its
/// choices to what the server offers and the wallet covers (extended in P13.3 & P14.1).
public struct NewTableForm: Sendable, Hashable {
    /// The kind `bots` takes for a table that waits for people.
    public static let noBots = "none"
    /// Selectable stack-depth ceilings (BB) on public cash tables (P13.3).
    public static let publicDepthOptions = [100, 200]
    /// Selectable stack-depth ceilings (BB) on private tables (P14.1).
    public static let privateDepthOptions = [40, 70, 100, 150, 200]
    /// Action clock durations (seconds) selectable on private home-game tables (P14.1).
    public static let actionClockOptions = [15, 20, 30, 45, 60]
    /// Time bank reserves (seconds) selectable on private home-game tables (P14.1).
    public static let timeBankOptions = [0, 30, 60]
    /// Maximum character length for custom private table names (P14.1).
    public static let maxTableNameLength = 48

    public var seats = 6
    /// A bot kind, or `noBots` to leave the other seats for people.
    public var bots = "heuristic"
    public var isPrivate = false
    public var bigBlind = 100
    /// The buy-in in big blinds, within `40...maxBuyInBB`.
    public var buyInBlinds = 100
    /// Maximum buy-in depth in big blinds (`100` or `200` on public; `40...200` on private, P13.3/P14.1).
    public var maxBuyInBB = 100
    /// Optional per-hand ante in chips (`0...effectiveBigBlind`, P13.3/P14.1).
    public var ante = 0

    // MARK: Private home-game options (strictly ignored on public tables, D-41 / P14.1)

    /// Optional custom table name for private tables (≤48 chars, profanity-filtered server-side).
    public var customName = ""
    /// Whether to use custom private small/big blinds instead of standard stakes tiers.
    public var useCustomBlinds = false
    public var customSmallBlind = 50
    public var customBigBlind = 100
    /// Action clock in seconds (`15 / 20 / 30 / 45 / 60`).
    public var actionSeconds = 20
    /// Time bank reserve in seconds (`0 / 30 / 60`).
    public var timeBankSeconds = 30
    /// Whether to specify a per-seat bot mix (`seatBots`) instead of one uniform bot kind.
    public var useSeatMix = false
    /// Per-seat bot kinds for private tables (index 0 is always `nil` for the host; `nil` = open human seat).
    public var seatBots: [String?] = []
    /// Opt-in unanimous Run It Twice house rule (private tables only, D-41).
    public var allowRunItTwice = false
    /// Opt-in post-fold Rabbit Hunting house rule (private tables only, D-41).
    public var allowRabbitHunt = false

    public init() {}

    /// The active big blind used for buy-in & ante calculations.
    public var effectiveBigBlind: Int {
        if isPrivate && useCustomBlinds {
            return max(2, min(10_000, customBigBlind))
        }
        return bigBlind
    }

    /// Standard ante chip presets for a given big blind (`0`, ~10%, 20%, 25%, 50%, 100% of BB).
    public static func antePresets(bigBlind: Int) -> [Int] {
        let bb = max(2, bigBlind)
        let raw = [0, bb / 10, bb / 5, bb / 4, bb / 2, bb]
        var seen: Set<Int> = []
        return raw.filter { $0 >= 0 && $0 <= bb && seen.insert($0).inserted }.sorted()
    }

    /// Buy-in options (in big blinds) for the current stack-depth ceiling.
    public var buyInChoices: [Int] {
        let base = maxBuyInBB > 100 ? [40, 70, 100, 150, 200] : LobbyWords.buyIns
        let filtered = base.filter { $0 <= maxBuyInBB }
        return filtered.isEmpty ? [40] : filtered
    }

    /// The buy-ins the wallet covers at the chosen blinds and stack depth.
    public func affordable(balance: Int?) -> [Int] {
        let bb = effectiveBigBlind
        return buyInChoices.filter { balance == nil || $0 * bb <= balance! }
    }

    /// The form with its choices kept to what is offered, as the page's effects keep them:
    /// seats and blinds the server offers, a bot that plays the chosen size (RiverMind
    /// Easy when the chosen one does not), valid stack depth/ante/clock bounds, and the
    /// largest buy-in the wallet covers when the chosen one is more than it holds.
    public func normalized(config: ConfigResponse, balance: Int?) -> NewTableForm {
        var form = self
        if !config.seatCounts.contains(form.seats), let fallback = config.seatCounts.last(where: { $0 <= 6 })
            ?? config.seatCounts.first
        {
            form.seats = fallback
        }
        if !config.stakes.contains(where: { $0.bigBlind == form.bigBlind }),
           let first = config.stakes.first(where: { $0.bigBlind == 100 }) ?? config.stakes.first
        {
            form.bigBlind = first.bigBlind
        }
        if form.isPrivate {
            form.maxBuyInBB = max(40, min(200, form.maxBuyInBB))
            form.customBigBlind = max(2, min(10_000, form.customBigBlind))
            form.customSmallBlind = max(1, min(form.customBigBlind, form.customSmallBlind))
            if !Self.actionClockOptions.contains(form.actionSeconds) { form.actionSeconds = 20 }
            if !Self.timeBankOptions.contains(form.timeBankSeconds) { form.timeBankSeconds = 30 }
            if form.customName.count > Self.maxTableNameLength {
                form.customName = String(form.customName.prefix(Self.maxTableNameLength))
            }
        } else {
            if !Self.publicDepthOptions.contains(form.maxBuyInBB) { form.maxBuyInBB = 100 }
        }
        form.ante = max(0, min(form.effectiveBigBlind, form.ante))
        let offered = LobbyWords.bots(config.bots, for: form.seats)
        let fallbackBot = offered.first { $0.kind == "heuristic" }?.kind ?? offered.first?.kind ?? Self.noBots
        if form.bots != Self.noBots, !offered.contains(where: { $0.kind == form.bots }) {
            form.bots = fallbackBot
        }
        // Keep per-seat bot mix sized to `seats` with seat 0 reserved for the host.
        if form.useSeatMix {
            var resized = Array(repeating: String?.none, count: form.seats)
            for idx in 1..<form.seats {
                let chosen: String?
                if idx < form.seatBots.count {
                    chosen = form.seatBots[idx]
                } else {
                    chosen = form.bots == Self.noBots ? nil : form.bots
                }
                if let chosen, !offered.contains(where: { $0.kind == chosen }) {
                    resized[idx] = fallbackBot == Self.noBots ? nil : fallbackBot
                } else {
                    resized[idx] = chosen
                }
            }
            form.seatBots = resized
        }
        let affordable = form.affordable(balance: balance)
        if let most = affordable.last, !affordable.contains(form.buyInBlinds) { form.buyInBlinds = most }
        return form
    }

    /// `POST /api/tables`'s body. No bots is an explicit null: a missing `bots` would be
    /// the server's default bot. Private-only house rules & custom settings are strictly
    /// omitted on public tables (D-41).
    public var request: NewTableRequest {
        let bb = effectiveBigBlind
        let trimmedName = customName.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedName: String? = isPrivate && !trimmedName.isEmpty ? trimmedName : nil
        let resolvedSmallBlind: Int? = isPrivate && useCustomBlinds ? max(1, min(bb, customSmallBlind)) : nil
        let resolvedAnte: Int? = ante > 0 ? min(ante, bb) : nil
        let resolvedMaxBB: Int? = maxBuyInBB != 100 ? maxBuyInBB : nil
        let resolvedAction: Int? = isPrivate && actionSeconds != 20 ? actionSeconds : nil
        let resolvedBank: Int? = isPrivate && timeBankSeconds != 30 ? timeBankSeconds : nil
        let resolvedSeatBots: [String?]? = isPrivate && useSeatMix ? normalizedSeatMix : nil
        let resolvedRIT: Bool? = isPrivate && allowRunItTwice ? true : nil
        let resolvedRabbit: Bool? = isPrivate && allowRabbitHunt ? true : nil

        let usesNullBots = resolvedSeatBots == nil && bots == Self.noBots
        return NewTableRequest(
            seats: seats,
            bots: resolvedSeatBots != nil ? nil : (bots == Self.noBots ? nil : bots),
            bigBlind: bb,
            buyIn: buyInBlinds * bb,
            isPrivate: isPrivate,
            name: resolvedName,
            smallBlind: resolvedSmallBlind,
            ante: resolvedAnte,
            maxBuyInBB: resolvedMaxBB,
            actionSeconds: resolvedAction,
            timeBankSeconds: resolvedBank,
            seatBots: resolvedSeatBots,
            allowRunItTwice: resolvedRIT,
            allowRabbitHunt: resolvedRabbit,
            nulls: usesNullBots ? [.bots] : []
        )
    }

    private var normalizedSeatMix: [String?] {
        var result = Array(repeating: String?.none, count: max(2, seats))
        for idx in 1..<result.count {
            if idx < seatBots.count {
                result[idx] = seatBots[idx]
            } else {
                result[idx] = bots == Self.noBots ? nil : bots
            }
        }
        return result
    }
}

extension ConfigResponse {
    /// Blinds as the lobby's form writes them, such as `500/1000`, ungrouped (`NlLobby.svelte`).
    public static func blinds(_ stakes: Stakes) -> String {
        "\(stakes.smallBlind)/\(stakes.bigBlind)"
    }

    /// A chip count grouped by commas, as the site's `toLocaleString('en-US')` writes it.
    public static func chips(_ amount: Int) -> String {
        let digits = String(amount.magnitude)
        var grouped = ""
        for (index, digit) in digits.enumerated() {
            if index > 0, (digits.count - index) % 3 == 0 { grouped.append(",") }
            grouped.append(digit)
        }
        return amount < 0 ? "-" + grouped : grouped
    }
}
