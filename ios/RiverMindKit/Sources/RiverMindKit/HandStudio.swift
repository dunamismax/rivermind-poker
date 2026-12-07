import Foundation

// Hand History Studio models, filter query builder, private bookmarks, personal
// exports and upgraded Hand Replay helpers (P15.1), mirroring
// `web/src/lib/nl/hand-studio.ts` while keeping `ProtocolV2.swift` and
// `Replay.steps` untouched for `DisplayParityTests` and `ProtocolFixtureTests`.

/// Format filter values for `GET /api/hands` and `GET /api/hands/export`.
public enum HandFormatKind: String, CaseIterable, Sendable, Hashable, Codable {
    case cash
    case tournament
    case practice

    public var title: String {
        switch self {
        case .cash: "Cash"
        case .tournament: "Tournament"
        case .practice: "Practice"
        }
    }
}

/// Result filter values for `GET /api/hands` and `GET /api/hands/export`.
public enum HandResultFilter: String, CaseIterable, Sendable, Hashable, Codable {
    case won
    case lost
    case big

    public var title: String {
        switch self {
        case .won: "Won"
        case .lost: "Lost"
        case .big: "Big pots"
        }
    }
}

/// Position filter values for `GET /api/hands`.
public enum HandPositionFilter: String, CaseIterable, Sendable, Hashable, Codable {
    case ep = "EP"
    case mp = "MP"
    case co = "CO"
    case btn = "BTN"
    case sb = "SB"
    case bb = "BB"
}

/// Personal export formats supported by `GET /api/hands/:id/export` and `/api/hands/export`.
/// Strictly personal exports — never public shared replay links (D-37).
public enum HandExportFormat: String, CaseIterable, Sendable, Hashable, Codable {
    case pokerstars
    case phh
    case json

    public var label: String {
        switch self {
        case .pokerstars: "PokerStars (.txt)"
        case .phh: "PHH (.phh)"
        case .json: "JSON (.json)"
        }
    }

    public var shortLabel: String {
        switch self {
        case .pokerstars: "PokerStars"
        case .phh: "PHH"
        case .json: "JSON"
        }
    }

    public func fileExtension(single: Bool) -> String {
        switch self {
        case .pokerstars: "txt"
        case .phh: single ? "phh" : "phhs"
        case .json: "json"
        }
    }
}

/// A personal exported hand (or filtered batch) returned by the server.
public struct HandExportFile: Sendable, Hashable {
    public var format: HandExportFormat
    public var filename: String
    public var content: String
    public var contentType: String

    public init(format: HandExportFormat, filename: String, content: String, contentType: String) {
        self.format = format
        self.filename = filename
        self.content = content
        self.contentType = contentType
    }
}

/// Private study bookmark attached to a hand the player was dealt into (P15.1).
public struct HandBookmark: Codable, Sendable, Hashable {
    public var tags: [String]
    public var note: String

    public init(tags: [String] = [], note: String = "") {
        self.tags = tags
        self.note = note
    }
}

/// Request body for `POST /api/hands/:id/bookmark`.
public struct HandBookmarkRequest: Encodable, Sendable, Hashable {
    public var tags: [String]
    public var note: String

    public init(tags: [String], note: String) {
        self.tags = tags
        self.note = note
    }
}

/// Response body from `POST /api/hands/:id/bookmark`.
public struct HandBookmarkResponse: Decodable, Sendable, Hashable {
    public var handID: String
    public var tags: [String]
    public var note: String
    public var updatedAt: Double

    enum CodingKeys: String, CodingKey {
        case handID = "hand_id"
        case tags
        case note
        case updatedAt = "updated_at"
    }

    public var bookmark: HandBookmark {
        HandBookmark(tags: tags, note: note)
    }
}

/// `HandSummary` plus the optional P15.1 `tournament` flag and private `bookmark`.
public struct HandStudioSummary: Decodable, Sendable, Hashable, Identifiable {
    public var summary: HandSummary
    public var tournament: Bool
    public var bookmark: HandBookmark?

    public var id: String { summary.handID }
    public var handID: String { summary.handID }
    public var tableID: String { summary.tableID }
    public var tableName: String { summary.tableName }
    public var handNo: Int { summary.handNo }
    public var at: Double { summary.at }
    public var cards: [Card] { summary.cards }
    public var board: [Card] { summary.board }
    public var pot: Int { summary.pot }
    public var net: Int { summary.net }
    public var smallBlind: Int { summary.smallBlind }
    public var bigBlind: Int { summary.bigBlind }
    public var seatCount: Int { summary.seatCount }
    public var showdown: Bool { summary.showdown }
    public var practice: Bool { summary.practice == true }

    enum ExtraKeys: String, CodingKey {
        case tournament
        case bookmark
    }

    public init(summary: HandSummary, tournament: Bool = false, bookmark: HandBookmark? = nil) {
        self.summary = summary
        self.tournament = tournament
        self.bookmark = bookmark
    }

    public init(from decoder: Decoder) throws {
        summary = try HandSummary(from: decoder)
        let extra = try decoder.container(keyedBy: ExtraKeys.self)
        tournament = try extra.decodeIfPresent(Bool.self, forKey: .tournament) ?? false
        bookmark = try extra.decodeIfPresent(HandBookmark.self, forKey: .bookmark)
    }
}

/// Response from `GET /api/hands` with optional P15.1 bookmark/tournament metadata.
public struct HandStudioListResponse: Decodable, Sendable, Hashable {
    public var hands: [HandStudioSummary]
    public var more: Bool

    public init(hands: [HandStudioSummary], more: Bool) {
        self.hands = hands
        self.more = more
    }
}

/// `HandDetail` plus the optional P15.1 private `bookmark`.
public struct HandStudioDetail: Decodable, Sendable, Hashable {
    public var detail: HandDetail
    public var bookmark: HandBookmark?

    enum ExtraKeys: String, CodingKey {
        case bookmark
    }

    public init(detail: HandDetail, bookmark: HandBookmark? = nil) {
        self.detail = detail
        self.bookmark = bookmark
    }

    public init(from decoder: Decoder) throws {
        detail = try HandDetail(from: decoder)
        let extra = try decoder.container(keyedBy: ExtraKeys.self)
        bookmark = try extra.decodeIfPresent(HandBookmark.self, forKey: .bookmark)
    }
}

/// All live `GET /api/hands` query filter parameters (P15.1).
public struct HandStudioFilters: Sendable, Hashable {
    public var kind: HandFormatKind?
    public var stakes: String
    public var seats: Int?
    public var result: HandResultFilter?
    public var showdown: Bool?
    public var position: HandPositionFilter?
    public var opponent: String
    public var from: Date?
    public var to: Date?
    public var bookmarked: Bool?
    public var tag: String

    public init(
        kind: HandFormatKind? = nil,
        stakes: String = "",
        seats: Int? = nil,
        result: HandResultFilter? = nil,
        showdown: Bool? = nil,
        position: HandPositionFilter? = nil,
        opponent: String = "",
        from: Date? = nil,
        to: Date? = nil,
        bookmarked: Bool? = nil,
        tag: String = ""
    ) {
        self.kind = kind
        self.stakes = stakes
        self.seats = seats
        self.result = result
        self.showdown = showdown
        self.position = position
        self.opponent = opponent
        self.from = from
        self.to = to
        self.bookmarked = bookmarked
        self.tag = tag
    }

    /// Number of active filter constraints.
    public var activeCount: Int {
        var count = 0
        if kind != nil { count += 1 }
        if !stakes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { count += 1 }
        if seats != nil { count += 1 }
        if result != nil { count += 1 }
        if showdown != nil { count += 1 }
        if position != nil { count += 1 }
        if !opponent.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { count += 1 }
        if from != nil { count += 1 }
        if to != nil { count += 1 }
        if bookmarked != nil { count += 1 }
        if !tag.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { count += 1 }
        return count
    }

    public var isEmpty: Bool { activeCount == 0 }

    /// Build query items for `GET /api/hands` or `GET /api/hands/export`.
    public func queryItems(
        limit: Int? = nil,
        before: String? = nil,
        format: HandExportFormat? = nil
    ) -> [URLQueryItem] {
        var items: [URLQueryItem] = []
        if let format { items.append(URLQueryItem(name: "format", value: format.rawValue)) }
        if let limit { items.append(URLQueryItem(name: "limit", value: String(limit))) }
        if let before, !before.isEmpty { items.append(URLQueryItem(name: "before", value: before)) }
        if let kind { items.append(URLQueryItem(name: "kind", value: kind.rawValue)) }
        let trimmedStakes = stakes.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedStakes.isEmpty { items.append(URLQueryItem(name: "stakes", value: trimmedStakes)) }
        if let seats, (2...9).contains(seats) { items.append(URLQueryItem(name: "seats", value: String(seats))) }
        if let result { items.append(URLQueryItem(name: "result", value: result.rawValue)) }
        if let showdown { items.append(URLQueryItem(name: "showdown", value: showdown ? "true" : "false")) }
        if let position { items.append(URLQueryItem(name: "position", value: position.rawValue)) }
        let trimmedOpponent = opponent.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedOpponent.isEmpty { items.append(URLQueryItem(name: "opponent", value: trimmedOpponent)) }
        if let from { items.append(URLQueryItem(name: "from", value: String(Int(from.timeIntervalSince1970)))) }
        if let to { items.append(URLQueryItem(name: "to", value: String(Int(to.timeIntervalSince1970)))) }
        if let bookmarked { items.append(URLQueryItem(name: "bookmarked", value: bookmarked ? "true" : "false")) }
        let trimmedTag = tag.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedTag.isEmpty { items.append(URLQueryItem(name: "tag", value: trimmedTag)) }
        return items
    }
}

/// Pure helpers for Hand History Studio and upgraded Hand Replay (P15.1).
public enum HandStudio {
    /// Quick preset tags offered in the bookmark editor and tag filter.
    public static let presetTags = [
        "Review", "Bluff", "Cooler", "Mistake", "Hero Call", "Value", "3-Bet Pot", "All-In",
    ]
    public static let maxTags = 10
    public static let maxTagLength = 32
    public static let maxNoteLength = 500

    /// Toggle a tag in a bookmark tag list (case-insensitive dedup, capped at `maxTags`).
    public static func toggleTag(_ tags: [String], _ tag: String) -> [String] {
        let trimmed = tag.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed.count <= maxTagLength else { return tags }
        let needle = trimmed.lowercased()
        if tags.contains(where: { $0.lowercased() == needle }) {
            return tags.filter { $0.lowercased() != needle }
        }
        guard tags.count < maxTags else { return tags }
        return tags + [trimmed]
    }

    /// Default personal export filename for a single hand or filtered batch.
    public static func exportFilename(format: HandExportFormat, handID: String?) -> String {
        let ext = format.fileExtension(single: handID != nil)
        if let handID { return "rivermind-hand-\(handID).\(ext)" }
        return "rivermind-hands.\(ext)"
    }

    // MARK: - Upgraded Hand Replay helpers

    /// Extract each seat's starting stack from `detail.text` header lines (`"<name>: 10,000 chips"`),
    /// emitted by the server in ascending seat order before `*** Hole cards ***`.
    public static func parseStartingStacks(_ detail: HandDetail) -> [Int: Int] {
        var headerLines: [(name: String, amount: Int)] = []
        let lines = detail.text.split(separator: "\n", omittingEmptySubsequences: false)
        for (i, raw) in lines.enumerated() {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("***") { break }
            if i < 2 { continue }
            guard line.hasSuffix(" chips") else { continue }
            let withoutSuffix = line.dropLast(" chips".count)
            guard let colon = withoutSuffix.range(of: ": ", options: .backwards) else { continue }
            let name = String(withoutSuffix[..<colon.lowerBound])
            let digits = String(withoutSuffix[colon.upperBound...]).replacingOccurrences(of: ",", with: "")
            guard !name.isEmpty, !digits.isEmpty, digits.allSatisfy(\.isNumber), let amount = Int(digits), amount >= 0
            else { continue }
            headerLines.append((name: name, amount: amount))
        }

        var stacks: [Int: Int] = [:]
        let ordered = detail.seats.sorted { $0.seat < $1.seat }
        if headerLines.count == ordered.count {
            for (idx, seat) in ordered.enumerated() {
                stacks[seat.seat] = headerLines[idx].amount
            }
            return stacks
        }

        // Fallback: match by seat name for synthetic or partial fixtures.
        var used = Set<Int>()
        for seat in ordered {
            if let foundIdx = headerLines.indices.first(where: { !used.contains($0) && headerLines[$0].name == seat.name }) {
                used.insert(foundIdx)
                stacks[seat.seat] = headerLines[foundIdx].amount
            }
        }
        return stacks
    }

    /// A seat's stack remaining at `step`, given its starting stack.
    public static func liveSeatStack(
        step: ReplayStep,
        seat seatIndex: Int,
        startingStacks: [Int: Int]
    ) -> Int? {
        guard let start = startingStacks[seatIndex],
              let seat = step.seats.first(where: { $0.seat == seatIndex })
        else { return nil }
        if step.kind == .result, let net = seat.net {
            return max(0, start + net)
        }
        return max(0, start - seat.total)
    }

    /// Stack-to-pot ratio at a replay step.
    public struct SprReading: Sendable, Hashable {
        public let effectiveStack: Int
        public let pot: Int
        public let ratio: Double
        public let label: String

        public init(effectiveStack: Int, pot: Int, ratio: Double, label: String) {
            self.effectiveStack = effectiveStack
            self.pot = pot
            self.ratio = ratio
            self.label = label
        }
    }

    /// Compute live Stack-to-Pot Ratio (SPR = effective stack / pot) at `step`.
    /// When the viewer (`you`) is still active, effective stack is `min(heroStack, max(otherActiveStacks))`;
    /// otherwise it is the second-largest stack among active seats.
    public static func stepSpr(step: ReplayStep, startingStacks: [Int: Int]) -> SprReading? {
        guard step.kind != .result, step.pot > 0 else { return nil }
        let active = step.seats.filter { !$0.folded }
        guard active.count >= 2 else { return nil }

        var entries: [(seat: ReplaySeat, stack: Int)] = []
        entries.reserveCapacity(active.count)
        for s in active {
            guard let start = startingStacks[s.seat] else { return nil }
            entries.append((s, max(0, start - s.total)))
        }

        let effectiveStack: Int
        if let hero = entries.first(where: { $0.seat.you }) {
            let maxOther = entries
                .filter { $0.seat.seat != hero.seat.seat }
                .map(\.stack)
                .max() ?? 0
            effectiveStack = min(hero.stack, maxOther)
        } else {
            let sorted = entries.map(\.stack).sorted(by: >)
            effectiveStack = sorted.count > 1 ? sorted[1] : 0
        }

        let ratio = Double(effectiveStack) / Double(step.pot)
        let label = ratio >= 100 ? String(Int(ratio.rounded())) : Faces.toFixed(ratio, 1)
        return SprReading(effectiveStack: effectiveStack, pot: step.pot, ratio: ratio, label: label)
    }

    public enum JumpStageId: String, CaseIterable, Sendable, Hashable {
        case pre, flop, turn, river, showdown
    }

    public struct StreetJumpTarget: Sendable, Hashable, Identifiable {
        public let id: JumpStageId
        public let label: String
        public let stepIndex: Int?

        public init(id: JumpStageId, label: String, stepIndex: Int?) {
            self.id = id
            self.label = label
            self.stepIndex = stepIndex
        }
    }

    /// Direct street jump targets (`Pre` / `Flop` / `Turn` / `River` / `Showdown`) for a replay.
    public static func streetJumpTargets(_ steps: [ReplayStep]) -> [StreetJumpTarget] {
        func findStreet(_ street: Street) -> Int? {
            if let dealIdx = steps.firstIndex(where: { $0.kind == .street && $0.street == street }) {
                return dealIdx
            }
            return steps.firstIndex(where: { $0.street == street })
        }
        let showdownIdx = steps.firstIndex(where: { $0.kind == .showdown })
        return [
            StreetJumpTarget(id: .pre, label: "Pre", stepIndex: steps.isEmpty ? nil : 0),
            StreetJumpTarget(id: .flop, label: "Flop", stepIndex: findStreet(.flop)),
            StreetJumpTarget(id: .turn, label: "Turn", stepIndex: findStreet(.turn)),
            StreetJumpTarget(id: .river, label: "River", stepIndex: findStreet(.river)),
            StreetJumpTarget(id: .showdown, label: "Showdown", stepIndex: showdownIdx),
        ]
    }

    /// Which street jump button matches `step` (`nil` on the settled result step).
    public static func activeJumpStage(_ step: ReplayStep) -> JumpStageId? {
        if step.kind == .result { return nil }
        if step.kind == .showdown { return .showdown }
        switch step.street {
        case .preFlop: return .pre
        case .flop: return .flop
        case .turn: return .turn
        case .river: return .river
        default: return nil
        }
    }

    /// Map 0-based `action_index` into `detail.actions` to its `ReplayStep` index.
    public static func stepIndexByAction(_ steps: [ReplayStep]) -> [Int: Int] {
        var map: [Int: Int] = [:]
        var actionIndex = 0
        for (i, step) in steps.enumerated() where step.kind == .action {
            map[actionIndex] = i
            actionIndex += 1
        }
        return map
    }

    /// All `ReplayStep` indices where `viewerSeat` made a decision.
    public static func heroDecisionSteps(_ steps: [ReplayStep], viewerSeat: Int?) -> [Int] {
        guard let viewerSeat else { return [] }
        return steps.indices.filter { steps[$0].kind == .action && steps[$0].acting == viewerSeat }
    }

    /// Next hero decision step index after `currentIndex`, wrapping to the first hero decision
    /// when at or past the last one (e.g. when a hand opens on Result).
    public static func nextDecisionStep(
        _ steps: [ReplayStep],
        currentIndex: Int,
        viewerSeat: Int?
    ) -> Int? {
        let decisions = heroDecisionSteps(steps, viewerSeat: viewerSeat)
        guard !decisions.isEmpty else { return nil }
        if let after = decisions.first(where: { $0 > currentIndex }) { return after }
        if decisions.count == 1 && decisions[0] == currentIndex { return nil }
        return decisions[0]
    }

    /// A clickable full-hand Coach verdict overview pill mapping a rated hero decision to its replay step.
    public struct CoachOverviewItem: Sendable, Hashable, Identifiable {
        public var id: Int { actionIndex }
        public let actionIndex: Int
        public let stepIndex: Int
        public let street: Street
        public let streetLabel: String
        public let rating: CoachRating
        public let ratingLabel: String
        public let actionLabel: String

        public init(
            actionIndex: Int,
            stepIndex: Int,
            street: Street,
            streetLabel: String,
            rating: CoachRating,
            ratingLabel: String,
            actionLabel: String
        ) {
            self.actionIndex = actionIndex
            self.stepIndex = stepIndex
            self.street = street
            self.streetLabel = streetLabel
            self.rating = rating
            self.ratingLabel = ratingLabel
            self.actionLabel = actionLabel
        }
    }

    public static func shortStreetLabel(_ street: Street) -> String {
        switch street {
        case .preFlop: "Pre"
        case .flop: "Flop"
        case .turn: "Turn"
        case .river: "River"
        default: street.rawValue.capitalized
        }
    }

    public static func shortRatingLabel(_ rating: CoachRating) -> String {
        switch rating {
        case .solid: "Solid"
        case .mixed: "Mixed"
        case .unusual: "Unusual"
        default: rating.rawValue.capitalized
        }
    }

    /// Build clickable Coach verdict overview pills mapping each rated hero decision to its replay step.
    public static func coachOverviewItems(
        _ steps: [ReplayStep],
        decisions: [CoachAdvice]
    ) -> [CoachOverviewItem] {
        let byAction = stepIndexByAction(steps)
        var items: [CoachOverviewItem] = []
        for decision in decisions {
            guard let actionIndex = decision.actionIndex,
                  let verdict = decision.verdict,
                  let stepIndex = byAction[actionIndex]
            else { continue }
            items.append(
                CoachOverviewItem(
                    actionIndex: actionIndex,
                    stepIndex: stepIndex,
                    street: decision.street,
                    streetLabel: shortStreetLabel(decision.street),
                    rating: verdict.rating,
                    ratingLabel: shortRatingLabel(verdict.rating),
                    actionLabel: verdict.label))
        }
        return items
    }
}
