import Foundation

// Exact postflop `rivermind-solver` coaching models, 10-pack strategy drill catalog & SM-2
// mastery tracking, Automated Leak Finder, multi-format practice requests (2/6/9 seats,
// 20/40/100/200 BB), and ephemeral PokerStars/PHH hand import (P15.3).
//
// Additive to `ProtocolV2.swift` and `CoachWords.swift` so generated protocol fixtures
// and `DisplayParityTests` stay untouched.

/// Supported practice table sizes (P15.3).
public enum PracticeFormat {
    public static let seatCounts: [Int] = [2, 6, 9]
    public static let stackBBs: [Int] = [20, 40, 100, 200]
}

// MARK: - Multi-format practice & setup requests

/// Additive `POST /api/practice` request supporting 2/6/9 seats and 20/40/100/200 BB (P15.3).
public struct PracticeExtendedRequest: Encodable, Sendable, Hashable {
    public var bot: String?
    public var seats: Int?
    public var stackBB: Int?

    public init(bot: String? = nil, seats: Int? = nil, stackBB: Int? = nil) {
        self.bot = bot
        self.seats = seats
        self.stackBB = stackBB
    }

    enum CodingKeys: String, CodingKey {
        case bot
        case seats
        case stackBB = "stack_bb"
    }
}

/// Additive `POST /api/practice/setup` request supporting all 10 drills, 2..9 seats & stack depths (P15.3).
public struct PracticeSetupExtendedRequest: Encodable, Sendable, Hashable {
    public var kind: SetupKind
    public var bot: String?
    public var handID: String?
    public var actionIndex: Int?
    public var drill: String?
    public var seats: Int?
    public var stackBB: Int?

    public init(
        kind: SetupKind,
        bot: String? = nil,
        handID: String? = nil,
        actionIndex: Int? = nil,
        drill: String? = nil,
        seats: Int? = nil,
        stackBB: Int? = nil
    ) {
        self.kind = kind
        self.bot = bot
        self.handID = handID
        self.actionIndex = actionIndex
        self.drill = drill
        self.seats = seats
        self.stackBB = stackBB
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case bot
        case handID = "hand_id"
        case actionIndex = "action_index"
        case drill
        case seats
        case stackBB = "stack_bb"
    }
}

struct PracticeCoachExtendedRequest: Encodable, Sendable {
    var tableID: String
    var actionIndex: Int?
    var solve: Bool?

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case actionIndex = "action_index"
        case solve
    }
}

struct HandCoachPostRequest: Encodable, Sendable {
    var actionIndex: Int?
    var solve: Bool

    enum CodingKeys: String, CodingKey {
        case actionIndex = "action_index"
        case solve
    }
}

// MARK: - Exact postflop `rivermind-solver` solver breakdown

/// One solver action in a `rivermind-solver` postflop breakdown (P15.3).
public struct CoachActionSummary: Codable, Sendable, Hashable, Identifiable {
    public var index: Int
    public var label: String
    public var text: String
    public var shortCode: String
    public var amountTo: Double?
    public var percentOfPot: Double?
    public var rangeFrequency: Double
    public var heroFrequency: Double?
    public var heroEvChips: Double?
    public var heroEvBB: Double?
    public var heroEvLossBB: Double?
    public var heroEvLossPctOfPot: Double?
    public var grade: String?

    public var id: Int { index }

    public init(
        index: Int,
        label: String,
        text: String,
        shortCode: String,
        amountTo: Double? = nil,
        percentOfPot: Double? = nil,
        rangeFrequency: Double,
        heroFrequency: Double? = nil,
        heroEvChips: Double? = nil,
        heroEvBB: Double? = nil,
        heroEvLossBB: Double? = nil,
        heroEvLossPctOfPot: Double? = nil,
        grade: String? = nil
    ) {
        self.index = index
        self.label = label
        self.text = text
        self.shortCode = shortCode
        self.amountTo = amountTo
        self.percentOfPot = percentOfPot
        self.rangeFrequency = rangeFrequency
        self.heroFrequency = heroFrequency
        self.heroEvChips = heroEvChips
        self.heroEvBB = heroEvBB
        self.heroEvLossBB = heroEvLossBB
        self.heroEvLossPctOfPot = heroEvLossPctOfPot
        self.grade = grade
    }

    enum CodingKeys: String, CodingKey {
        case index
        case label
        case text
        case shortCode = "short_code"
        case amountTo = "amount_to"
        case percentOfPot = "percent_of_pot"
        case rangeFrequency = "range_frequency"
        case heroFrequency = "hero_frequency"
        case heroEvChips = "hero_ev_chips"
        case heroEvBB = "hero_ev_bb"
        case heroEvLossBB = "hero_ev_loss_bb"
        case heroEvLossPctOfPot = "hero_ev_loss_pct_of_pot"
        case grade
    }
}

/// Solver evaluation of the action hero actually chose (P15.3).
public struct ChosenActionEval: Codable, Sendable, Hashable {
    public var actionIndex: Int
    public var label: String
    public var shortCode: String
    public var frequency: Double
    public var evChips: Double
    public var evBB: Double
    public var evLossBB: Double
    public var evLossPctOfPot: Double
    public var grade: String

    public init(
        actionIndex: Int,
        label: String,
        shortCode: String,
        frequency: Double,
        evChips: Double,
        evBB: Double,
        evLossBB: Double,
        evLossPctOfPot: Double,
        grade: String
    ) {
        self.actionIndex = actionIndex
        self.label = label
        self.shortCode = shortCode
        self.frequency = frequency
        self.evChips = evChips
        self.evBB = evBB
        self.evLossBB = evLossBB
        self.evLossPctOfPot = evLossPctOfPot
        self.grade = grade
    }

    enum CodingKeys: String, CodingKey {
        case actionIndex = "action_index"
        case label
        case shortCode = "short_code"
        case frequency
        case evChips = "ev_chips"
        case evBB = "ev_bb"
        case evLossBB = "ev_loss_bb"
        case evLossPctOfPot = "ev_loss_pct_of_pot"
        case grade
    }
}

/// Solver metrics for hero's exact two-card combo (P15.3).
public struct HeroComboCoach: Codable, Sendable, Hashable {
    public var cards: String
    public var handClass: String
    public var reach: Double
    public var equity: Double?
    public var eqr: Double?
    public var evChips: Double?
    public var evBB: Double?
    public var bestEvChips: Double?
    public var bestEvBB: Double?
    public var bestActionIndex: Int?
    public var madeHand: String
    public var draws: [String]
    public var chosenAction: ChosenActionEval?

    public init(
        cards: String,
        handClass: String,
        reach: Double,
        equity: Double? = nil,
        eqr: Double? = nil,
        evChips: Double? = nil,
        evBB: Double? = nil,
        bestEvChips: Double? = nil,
        bestEvBB: Double? = nil,
        bestActionIndex: Int? = nil,
        madeHand: String,
        draws: [String] = [],
        chosenAction: ChosenActionEval? = nil
    ) {
        self.cards = cards
        self.handClass = handClass
        self.reach = reach
        self.equity = equity
        self.eqr = eqr
        self.evChips = evChips
        self.evBB = evBB
        self.bestEvChips = bestEvChips
        self.bestEvBB = bestEvBB
        self.bestActionIndex = bestActionIndex
        self.madeHand = madeHand
        self.draws = draws
        self.chosenAction = chosenAction
    }

    enum CodingKeys: String, CodingKey {
        case cards
        case handClass = "hand_class"
        case reach
        case equity
        case eqr
        case evChips = "ev_chips"
        case evBB = "ev_bb"
        case bestEvChips = "best_ev_chips"
        case bestEvBB = "best_ev_bb"
        case bestActionIndex = "best_action_index"
        case madeHand = "made_hand"
        case draws
        case chosenAction = "chosen_action"
    }
}

/// One cell of the 13x13 canonical hand-class range matrix (P15.3).
public struct RangeMatrixCell: Codable, Sendable, Hashable, Identifiable {
    public var row: Int
    public var col: Int
    public var label: String
    public var comboCount: Int
    public var reach: Double
    public var actionFreqs: [Double]?
    public var evChips: Double?
    public var evBB: Double?
    public var equity: Double?

    public var id: String { "\(row)-\(col)-\(label)" }

    public init(
        row: Int,
        col: Int,
        label: String,
        comboCount: Int,
        reach: Double,
        actionFreqs: [Double]? = nil,
        evChips: Double? = nil,
        evBB: Double? = nil,
        equity: Double? = nil
    ) {
        self.row = row
        self.col = col
        self.label = label
        self.comboCount = comboCount
        self.reach = reach
        self.actionFreqs = actionFreqs
        self.evChips = evChips
        self.evBB = evBB
        self.equity = equity
    }

    enum CodingKeys: String, CodingKey {
        case row
        case col
        case label
        case comboCount = "combo_count"
        case reach
        case actionFreqs = "action_freqs"
        case evChips = "ev_chips"
        case evBB = "ev_bb"
        case equity
    }

    /// Index of the highest-frequency solver action for this hand class, if any.
    public var dominantActionIndex: Int? {
        guard let freqs = actionFreqs, !freqs.isEmpty else { return nil }
        return freqs.enumerated().max(by: { $0.element < $1.element })?.offset
    }
}

/// Exact bounded heads-up postflop solver breakdown from `rivermind-solver` (P15.3).
public struct CoachSolverBreakdown: Codable, Sendable, Hashable {
    public var engine: String
    public var street: String
    public var board: [String]
    public var line: String
    public var lineMatched: Bool
    public var actingPosition: String
    public var pot: Double
    public var effectiveStack: Double
    public var bigBlind: Double
    public var oopRange: String
    public var ipRange: String
    public var iterations: Int
    public var exploitabilityPctOfPot: Double
    public var reachedTarget: Bool
    public var timedOut: Bool
    public var elapsedMs: Int
    public var rangeEquity: Double?
    public var opponentRangeEquity: Double?
    public var rangeEvChips: Double?
    public var rangeEvBB: Double?
    public var rangeEqr: Double?
    public var actions: [CoachActionSummary]
    public var hero: HeroComboCoach?
    public var rangeMatrix: [RangeMatrixCell]
    public var caveats: [String]

    public init(
        engine: String = "rivermind-solver",
        street: String,
        board: [String],
        line: String = "",
        lineMatched: Bool = true,
        actingPosition: String,
        pot: Double,
        effectiveStack: Double,
        bigBlind: Double,
        oopRange: String = "",
        ipRange: String = "",
        iterations: Int,
        exploitabilityPctOfPot: Double,
        reachedTarget: Bool,
        timedOut: Bool = false,
        elapsedMs: Int,
        rangeEquity: Double? = nil,
        opponentRangeEquity: Double? = nil,
        rangeEvChips: Double? = nil,
        rangeEvBB: Double? = nil,
        rangeEqr: Double? = nil,
        actions: [CoachActionSummary] = [],
        hero: HeroComboCoach? = nil,
        rangeMatrix: [RangeMatrixCell] = [],
        caveats: [String] = []
    ) {
        self.engine = engine
        self.street = street
        self.board = board
        self.line = line
        self.lineMatched = lineMatched
        self.actingPosition = actingPosition
        self.pot = pot
        self.effectiveStack = effectiveStack
        self.bigBlind = bigBlind
        self.oopRange = oopRange
        self.ipRange = ipRange
        self.iterations = iterations
        self.exploitabilityPctOfPot = exploitabilityPctOfPot
        self.reachedTarget = reachedTarget
        self.timedOut = timedOut
        self.elapsedMs = elapsedMs
        self.rangeEquity = rangeEquity
        self.opponentRangeEquity = opponentRangeEquity
        self.rangeEvChips = rangeEvChips
        self.rangeEvBB = rangeEvBB
        self.rangeEqr = rangeEqr
        self.actions = actions
        self.hero = hero
        self.rangeMatrix = rangeMatrix
        self.caveats = caveats
    }

    enum CodingKeys: String, CodingKey {
        case engine
        case street
        case board
        case line
        case lineMatched = "line_matched"
        case actingPosition = "acting_position"
        case pot
        case effectiveStack = "effective_stack"
        case bigBlind = "big_blind"
        case oopRange = "oop_range"
        case ipRange = "ip_range"
        case iterations
        case exploitabilityPctOfPot = "exploitability_pct_of_pot"
        case reachedTarget = "reached_target"
        case timedOut = "timed_out"
        case elapsedMs = "elapsed_ms"
        case rangeEquity = "range_equity"
        case opponentRangeEquity = "opponent_range_equity"
        case rangeEvChips = "range_ev_chips"
        case rangeEvBB = "range_ev_bb"
        case rangeEqr = "range_eqr"
        case actions
        case hero
        case rangeMatrix = "range_matrix"
        case caveats
    }

    /// Look up the cell at `(row, col)` in the 13x13 matrix.
    public func cell(row: Int, col: Int) -> RangeMatrixCell? {
        rangeMatrix.first { $0.row == row && $0.col == col }
    }
}

/// Extended verdict adding exact solver EV loss and grade when present (P15.3).
public struct DeepCoachVerdict: Codable, Sendable, Hashable {
    public var action: ActionKind
    public var amount: Int?
    public var label: String
    public var rating: CoachRating
    public var summary: String
    public var evLossBB: Double?
    public var evLossPctOfPot: Double?
    public var solverGrade: String?

    public init(
        action: ActionKind,
        amount: Int? = nil,
        label: String,
        rating: CoachRating,
        summary: String,
        evLossBB: Double? = nil,
        evLossPctOfPot: Double? = nil,
        solverGrade: String? = nil
    ) {
        self.action = action
        self.amount = amount
        self.label = label
        self.rating = rating
        self.summary = summary
        self.evLossBB = evLossBB
        self.evLossPctOfPot = evLossPctOfPot
        self.solverGrade = solverGrade
    }

    public init(base: CoachVerdict) {
        self.init(
            action: base.action,
            amount: base.amount,
            label: base.label,
            rating: base.rating,
            summary: base.summary
        )
    }

    enum CodingKeys: String, CodingKey {
        case action
        case amount
        case label
        case rating
        case summary
        case evLossBB = "ev_loss_bb"
        case evLossPctOfPot = "ev_loss_pct_of_pot"
        case solverGrade = "solver_grade"
    }
}

/// Extended bot mix adding live HU river search metadata in Practice Coach (P15.3).
public struct DeepCoachBotMix: Codable, Sendable, Hashable {
    public var bot: String
    public var label: String
    public var champion: String
    public var report: String?
    public var trainedDepths: [Int]
    public var depthUsed: Int
    public var approximate: Bool
    public var notes: [String]
    public var actions: [CoachAction]
    public var unavailableReason: String?
    public var searched: Bool?
    public var searchAction: String?
    public var searchSeconds: Double?

    public init(
        bot: String,
        label: String,
        champion: String,
        report: String? = nil,
        trainedDepths: [Int],
        depthUsed: Int,
        approximate: Bool,
        notes: [String],
        actions: [CoachAction],
        unavailableReason: String? = nil,
        searched: Bool? = nil,
        searchAction: String? = nil,
        searchSeconds: Double? = nil
    ) {
        self.bot = bot
        self.label = label
        self.champion = champion
        self.report = report
        self.trainedDepths = trainedDepths
        self.depthUsed = depthUsed
        self.approximate = approximate
        self.notes = notes
        self.actions = actions
        self.unavailableReason = unavailableReason
        self.searched = searched
        self.searchAction = searchAction
        self.searchSeconds = searchSeconds
    }

    public init(base: CoachBotMix) {
        self.init(
            bot: base.bot,
            label: base.label,
            champion: base.champion,
            report: base.report,
            trainedDepths: base.trainedDepths,
            depthUsed: base.depthUsed,
            approximate: base.approximate,
            notes: base.notes,
            actions: base.actions,
            unavailableReason: base.unavailableReason
        )
    }

    enum CodingKeys: String, CodingKey {
        case bot
        case label
        case champion
        case report
        case trainedDepths = "trained_depths"
        case depthUsed = "depth_used"
        case approximate
        case notes
        case actions
        case unavailableReason = "unavailable_reason"
        case searched
        case searchAction = "search_action"
        case searchSeconds = "search_seconds"
    }
}

/// Full P15.3 coaching advice combining fundamentals, blueprint mix, live HU search,
/// and optional `rivermind-solver` postflop solver results.
public struct DeepCoachAdvice: Codable, Sendable, Hashable {
    public var actionIndex: Int?
    public var street: Street
    public var position: String
    public var effectiveBB: Double
    public var pot: Int
    public var toCall: Int
    public var potOddsPct: Double?
    public var equityPct: Double?
    public var handLabel: String
    public var principles: [String]
    public var bot: DeepCoachBotMix?
    public var verdict: DeepCoachVerdict?
    public var solver: CoachSolverBreakdown?
    public var solverNote: String?

    public init(
        actionIndex: Int? = nil,
        street: Street,
        position: String,
        effectiveBB: Double,
        pot: Int,
        toCall: Int,
        potOddsPct: Double? = nil,
        equityPct: Double? = nil,
        handLabel: String,
        principles: [String],
        bot: DeepCoachBotMix? = nil,
        verdict: DeepCoachVerdict? = nil,
        solver: CoachSolverBreakdown? = nil,
        solverNote: String? = nil
    ) {
        self.actionIndex = actionIndex
        self.street = street
        self.position = position
        self.effectiveBB = effectiveBB
        self.pot = pot
        self.toCall = toCall
        self.potOddsPct = potOddsPct
        self.equityPct = equityPct
        self.handLabel = handLabel
        self.principles = principles
        self.bot = bot
        self.verdict = verdict
        self.solver = solver
        self.solverNote = solverNote
    }

    public init(base: CoachAdvice) {
        self.init(
            actionIndex: base.actionIndex,
            street: base.street,
            position: base.position,
            effectiveBB: base.effectiveBB,
            pot: base.pot,
            toCall: base.toCall,
            potOddsPct: base.potOddsPct,
            equityPct: base.equityPct,
            handLabel: base.handLabel,
            principles: base.principles,
            bot: base.bot.map(DeepCoachBotMix.init(base:)),
            verdict: base.verdict.map(DeepCoachVerdict.init(base:))
        )
    }

    enum CodingKeys: String, CodingKey {
        case actionIndex = "action_index"
        case street
        case position
        case effectiveBB = "effective_bb"
        case pot
        case toCall = "to_call"
        case potOddsPct = "pot_odds_pct"
        case equityPct = "equity_pct"
        case handLabel = "hand_label"
        case principles
        case bot
        case verdict
        case solver
        case solverNote = "solver_note"
    }

    /// Base `CoachAdvice` view for `HandStudio.coachOverviewItems`.
    public var base: CoachAdvice {
        CoachAdvice(
            actionIndex: actionIndex,
            street: street,
            position: position,
            effectiveBB: effectiveBB,
            pot: pot,
            toCall: toCall,
            potOddsPct: potOddsPct,
            equityPct: equityPct,
            handLabel: handLabel,
            principles: principles,
            bot: bot.map {
                CoachBotMix(
                    bot: $0.bot,
                    label: $0.label,
                    champion: $0.champion,
                    report: $0.report,
                    trainedDepths: $0.trainedDepths,
                    depthUsed: $0.depthUsed,
                    approximate: $0.approximate,
                    notes: $0.notes,
                    actions: $0.actions,
                    unavailableReason: $0.unavailableReason
                )
            },
            verdict: verdict.map {
                CoachVerdict(
                    action: $0.action,
                    amount: $0.amount,
                    label: $0.label,
                    rating: $0.rating,
                    summary: $0.summary
                )
            }
        )
    }
}

/// Full P15.3 `GET`/`POST /api/hands/{id}/coach` response.
public struct DeepHandCoachResponse: Codable, Sendable, Hashable {
    public var handID: String
    public var canReplayFromHere: Bool
    public var decisions: [DeepCoachAdvice]

    public init(handID: String, canReplayFromHere: Bool, decisions: [DeepCoachAdvice]) {
        self.handID = handID
        self.canReplayFromHere = canReplayFromHere
        self.decisions = decisions
    }

    enum CodingKeys: String, CodingKey {
        case handID = "hand_id"
        case canReplayFromHere = "can_replay_from_here"
        case decisions
    }
}

// MARK: - 10 Strategy Drill Packs & SM-2 Spaced-Repetition Progress

/// Persistent SM-2 mastery record for a single drill pack (`GET`/`POST /api/drills/progress`, P15.3).
public struct DrillProgressRecord: Codable, Sendable, Hashable {
    public var drillID: String
    public var attempts: Int
    public var solidCount: Int
    public var mixedCount: Int
    public var unusualCount: Int
    public var streak: Int
    public var bestStreak: Int
    public var masteryScore: Double
    public var easeFactor: Double
    public var intervalDays: Double
    public var nextReviewAt: Double?
    public var lastPracticedAt: Double?
    public var due: Bool

    public init(
        drillID: String,
        attempts: Int = 0,
        solidCount: Int = 0,
        mixedCount: Int = 0,
        unusualCount: Int = 0,
        streak: Int = 0,
        bestStreak: Int = 0,
        masteryScore: Double = 0,
        easeFactor: Double = 2.5,
        intervalDays: Double = 0,
        nextReviewAt: Double? = nil,
        lastPracticedAt: Double? = nil,
        due: Bool = true
    ) {
        self.drillID = drillID
        self.attempts = attempts
        self.solidCount = solidCount
        self.mixedCount = mixedCount
        self.unusualCount = unusualCount
        self.streak = streak
        self.bestStreak = bestStreak
        self.masteryScore = masteryScore
        self.easeFactor = easeFactor
        self.intervalDays = intervalDays
        self.nextReviewAt = nextReviewAt
        self.lastPracticedAt = lastPracticedAt
        self.due = due
    }

    enum CodingKeys: String, CodingKey {
        case drillID = "drill_id"
        case attempts
        case solidCount = "solid_count"
        case mixedCount = "mixed_count"
        case unusualCount = "unusual_count"
        case streak
        case bestStreak = "best_streak"
        case masteryScore = "mastery_score"
        case easeFactor = "ease_factor"
        case intervalDays = "interval_days"
        case nextReviewAt = "next_review_at"
        case lastPracticedAt = "last_practiced_at"
        case due
    }

    public var isMastered: Bool {
        masteryScore >= 80 && attempts >= 5
    }
}

/// One of the 10 strategy drill packs combined with its persistent SM-2 progress (P15.3).
public struct DrillPackWithProgress: Codable, Sendable, Hashable, Identifiable {
    public var id: String
    public var title: String
    public var summary: String
    public var focus: String
    public var defaultSeats: Int
    public var supportedSeats: [Int]
    public var defaultStackBB: Int
    public var progress: DrillProgressRecord

    public init(
        id: String,
        title: String,
        summary: String,
        focus: String,
        defaultSeats: Int,
        supportedSeats: [Int],
        defaultStackBB: Int,
        progress: DrillProgressRecord
    ) {
        self.id = id
        self.title = title
        self.summary = summary
        self.focus = focus
        self.defaultSeats = defaultSeats
        self.supportedSeats = supportedSeats
        self.defaultStackBB = defaultStackBB
        self.progress = progress
    }

    enum CodingKeys: String, CodingKey {
        case id
        case title
        case summary
        case focus
        case defaultSeats = "default_seats"
        case supportedSeats = "supported_seats"
        case defaultStackBB = "default_stack_bb"
        case progress
    }
}

/// Aggregate mastery summary across all 10 strategy drills (P15.3).
public struct DrillProgressSummary: Codable, Sendable, Hashable {
    public var totalAttempts: Int
    public var masteredCount: Int
    public var dueCount: Int
    public var averageMastery: Double

    public init(totalAttempts: Int = 0, masteredCount: Int = 0, dueCount: Int = 10, averageMastery: Double = 0) {
        self.totalAttempts = totalAttempts
        self.masteredCount = masteredCount
        self.dueCount = dueCount
        self.averageMastery = averageMastery
    }

    enum CodingKeys: String, CodingKey {
        case totalAttempts = "total_attempts"
        case masteredCount = "mastered_count"
        case dueCount = "due_count"
        case averageMastery = "average_mastery"
    }
}

/// Response from `GET /api/drills/progress` (P15.3).
public struct DrillProgressResponse: Codable, Sendable, Hashable {
    public var drills: [DrillPackWithProgress]
    public var summary: DrillProgressSummary

    public init(drills: [DrillPackWithProgress], summary: DrillProgressSummary) {
        self.drills = drills
        self.summary = summary
    }
}

/// Request body for `POST /api/drills/progress` (P15.3).
public struct RecordDrillProgressRequest: Encodable, Sendable, Hashable {
    public var drillID: String
    public var rating: CoachRating
    public var evLossBB: Double?

    public init(drillID: String, rating: CoachRating, evLossBB: Double? = nil) {
        self.drillID = drillID
        self.rating = rating
        self.evLossBB = evLossBB
    }

    enum CodingKeys: String, CodingKey {
        case drillID = "drill_id"
        case rating
        case evLossBB = "ev_loss_bb"
    }
}

/// Response from `POST /api/drills/progress` (P15.3).
public struct RecordDrillProgressResponse: Codable, Sendable, Hashable {
    public var recorded: DrillProgressRecord
    public var drills: [DrillPackWithProgress]
    public var summary: DrillProgressSummary

    public var progressResponse: DrillProgressResponse {
        DrillProgressResponse(drills: drills, summary: summary)
    }
}

/// Offline fallback catalog mirroring `DRILL_CATALOG` in `web/src/lib/server/api/drills.ts`
/// so all 10 drills render immediately before `GET /api/drills/progress` completes.
public enum StrategyDrillCatalog {
    public static let all: [DrillPackWithProgress] = [
        DrillPackWithProgress(
            id: "preflop_open",
            title: "Preflop opening",
            summary: "Choose open-raises, limps and folds with clean sizing across positions.",
            focus: "Position, hand selection and +1 BB per limper sizing.",
            defaultSeats: 2,
            supportedSeats: [2, 6, 9],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "preflop_open")
        ),
        DrillPackWithProgress(
            id: "facing_3bet",
            title: "Facing a 3-bet",
            summary: "Defend, 4-bet or fold after your open raise gets re-raised preflop.",
            focus: "Position, suited playability and defending without over-folding.",
            defaultSeats: 2,
            supportedSeats: [2, 6, 9],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "facing_3bet")
        ),
        DrillPackWithProgress(
            id: "short_stack",
            title: "Short-stack push/fold",
            summary: "Play 15 BB effective stacks where shove-or-fold math dominates.",
            focus: "All-in equity, pot odds and folding equity at shallow depth.",
            defaultSeats: 2,
            supportedSeats: [2, 6],
            defaultStackBB: 15,
            progress: DrillProgressRecord(drillID: "short_stack")
        ),
        DrillPackWithProgress(
            id: "river_bluff_catch",
            title: "River bluff-catching",
            summary: "Face a meaningful river bet on a completed 5-card board.",
            focus: "Pot odds, blockers and defending enough bluff-catchers.",
            defaultSeats: 2,
            supportedSeats: [2, 6],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "river_bluff_catch")
        ),
        DrillPackWithProgress(
            id: "cbet_ip",
            title: "Flop C-bet in position",
            summary: "You raised preflop in position and the Big Blind checked the flop to you.",
            focus: "Board texture, range advantage, value vs semi-bluff sizing and check-backs.",
            defaultSeats: 2,
            supportedSeats: [2, 6],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "cbet_ip")
        ),
        DrillPackWithProgress(
            id: "facing_cbet",
            title: "Facing a flop C-bet",
            summary: "You defended the Big Blind and now face a continuation bet on the flop.",
            focus: "Minimum defense frequency, floating in/out of position and check-raising draws.",
            defaultSeats: 2,
            supportedSeats: [2, 6],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "facing_cbet")
        ),
        DrillPackWithProgress(
            id: "bb_defense",
            title: "Big Blind defense",
            summary: "Face a late-position open raise from the Big Blind with discounted pot odds.",
            focus: "Defending wide enough vs steals with calls and polarized 3-bets.",
            defaultSeats: 6,
            supportedSeats: [2, 6, 9],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "bb_defense")
        ),
        DrillPackWithProgress(
            id: "turn_barrel",
            title: "Turn second barrel",
            summary: "Your flop continuation bet was called and your opponent checks the turn.",
            focus: "Selecting strong value and equity-driven turn barrels vs checking back.",
            defaultSeats: 2,
            supportedSeats: [2, 6],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "turn_barrel")
        ),
        DrillPackWithProgress(
            id: "squeeze_spot",
            title: "Preflop squeeze spot",
            summary: "An early open and a cold-call create dead money before action reaches you.",
            focus: "3-bet squeeze sizing with strong value hands and blocker semi-bluffs.",
            defaultSeats: 6,
            supportedSeats: [6, 9],
            defaultStackBB: 100,
            progress: DrillProgressRecord(drillID: "squeeze_spot")
        ),
        DrillPackWithProgress(
            id: "icm_short_stack",
            title: "ICM short-stack pressure",
            summary: "12 BB stacks with antes in a tournament-style bubble pressure spot.",
            focus: "Ante-adjusted push/fold thresholds and tighter calling ranges under ICM.",
            defaultSeats: 6,
            supportedSeats: [2, 6, 9],
            defaultStackBB: 12,
            progress: DrillProgressRecord(drillID: "icm_short_stack")
        ),
    ]

    public static func title(for id: String) -> String {
        all.first(where: { $0.id == id })?.title ?? id
    }

    public static func resolvedSeats(for drill: DrillPackWithProgress, preferred: Int) -> Int {
        drill.supportedSeats.contains(preferred) ? preferred : drill.defaultSeats
    }
}

// MARK: - Automated Leak Finder (`GET /api/analytics/leaks`)

/// Open severity string matching `LeakSeverity` (`high`, `medium`, `low`).
public struct LeakSeverity: RawRepresentable, Codable, Sendable, Hashable {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let high = Self(rawValue: "high")
    public static let medium = Self(rawValue: "medium")
    public static let low = Self(rawValue: "low")

    public var label: String {
        switch self {
        case .high: "High"
        case .medium: "Medium"
        case .low: "Low"
        default: rawValue.capitalized
        }
    }
}

/// One detected statistical leak returned by `GET /api/analytics/leaks` (P15.3).
public struct DetectedLeak: Codable, Sendable, Hashable, Identifiable {
    public var id: String
    public var metric: String
    public var title: String
    public var severity: LeakSeverity
    public var observed: Double
    public var baselineMin: Double
    public var baselineMax: Double
    public var unit: String
    public var explanation: String
    public var recommendedDrills: [String]

    public init(
        id: String,
        metric: String,
        title: String,
        severity: LeakSeverity,
        observed: Double,
        baselineMin: Double,
        baselineMax: Double,
        unit: String = "%",
        explanation: String,
        recommendedDrills: [String]
    ) {
        self.id = id
        self.metric = metric
        self.title = title
        self.severity = severity
        self.observed = observed
        self.baselineMin = baselineMin
        self.baselineMax = baselineMax
        self.unit = unit
        self.explanation = explanation
        self.recommendedDrills = recommendedDrills
    }

    enum CodingKeys: String, CodingKey {
        case id
        case metric
        case title
        case severity
        case observed
        case baselineMin = "baseline_min"
        case baselineMax = "baseline_max"
        case unit
        case explanation
        case recommendedDrills = "recommended_drills"
    }

    public var observedFormatted: String {
        unit == "%" ? "\(Self.fmt(observed))%" : Self.fmt(observed)
    }

    public var baselineFormatted: String {
        let suffix = unit == "%" ? "%" : ""
        return "\(Self.fmt(baselineMin))–\(Self.fmt(baselineMax))\(suffix)"
    }

    private static func fmt(_ value: Double) -> String {
        value.truncatingRemainder(dividingBy: 1) == 0 ? String(Int(value)) : String(format: "%.1f", value)
    }
}

/// Response from `GET /api/analytics/leaks` (P15.3).
public struct LeakFinderResponse: Codable, Sendable, Hashable {
    public var handsAnalyzed: Int
    public var minSampleHands: Int
    public var sufficientSample: Bool
    public var leaks: [DetectedLeak]

    public init(
        handsAnalyzed: Int,
        minSampleHands: Int = 20,
        sufficientSample: Bool,
        leaks: [DetectedLeak]
    ) {
        self.handsAnalyzed = handsAnalyzed
        self.minSampleHands = minSampleHands
        self.sufficientSample = sufficientSample
        self.leaks = leaks
    }

    enum CodingKeys: String, CodingKey {
        case handsAnalyzed = "hands_analyzed"
        case minSampleHands = "min_sample_hands"
        case sufficientSample = "sufficient_sample"
        case leaks
    }
}

// MARK: - Ephemeral External Hand Import (`POST /api/practice/import-hand`, Q-18)

public struct ImportHandRequest: Encodable, Sendable, Hashable {
    public var text: String
    public var solveSpot: Int?

    public init(text: String, solveSpot: Int? = nil) {
        self.text = text
        self.solveSpot = solveSpot
    }

    enum CodingKeys: String, CodingKey {
        case text
        case solveSpot = "solve_spot"
    }
}

public struct ParsedActionEntry: Codable, Sendable, Hashable {
    public var street: String
    public var player: String
    public var kind: String
    public var amount: Double?
    public var allIn: Bool

    enum CodingKeys: String, CodingKey {
        case street
        case player
        case kind
        case amount
        case allIn = "all_in"
    }
}

public struct ParsedSeatSummary: Codable, Sendable, Hashable, Identifiable {
    public var seatNumber: Int
    public var name: String
    public var position: String
    public var startingStack: Double
    public var holeCards: String?
    public var isHero: Bool

    public var id: Int { seatNumber }

    enum CodingKeys: String, CodingKey {
        case seatNumber = "seat_number"
        case name
        case position
        case startingStack = "starting_stack"
        case holeCards = "hole_cards"
        case isHero = "is_hero"
    }
}

public struct SuggestedRanges: Codable, Sendable, Hashable {
    public var oopRange: String
    public var ipRange: String
    public var note: String?

    enum CodingKeys: String, CodingKey {
        case oopRange = "oop_range"
        case ipRange = "ip_range"
        case note
    }
}

public struct ImportedSpotSummary: Codable, Sendable, Hashable {
    public var street: String
    public var board: String
    public var boardCards: [String]
    public var activePlayers: Int
    public var solvableHeadsUp: Bool
    public var unsolvableReason: String?
    public var oopPosition: String?
    public var ipPosition: String?
    public var oopPlayer: String?
    public var ipPlayer: String?
    public var startingPotRaw: Double
    public var effectiveStackRaw: Double
    public var startingPotBB: Double?
    public var effectiveStackBB: Double?
    public var potType: String
    public var preflopAggressor: String
    public var suggestedRanges: SuggestedRanges?
    public var streetSummary: String

    enum CodingKeys: String, CodingKey {
        case street
        case board
        case boardCards = "board_cards"
        case activePlayers = "active_players"
        case solvableHeadsUp = "solvable_heads_up"
        case unsolvableReason = "unsolvable_reason"
        case oopPosition = "oop_position"
        case ipPosition = "ip_position"
        case oopPlayer = "oop_player"
        case ipPlayer = "ip_player"
        case startingPotRaw = "starting_pot_raw"
        case effectiveStackRaw = "effective_stack_raw"
        case startingPotBB = "starting_pot_bb"
        case effectiveStackBB = "effective_stack_bb"
        case potType = "pot_type"
        case preflopAggressor = "preflop_aggressor"
        case suggestedRanges = "suggested_ranges"
        case streetSummary = "street_summary"
    }
}

public struct ParsedHandSummary: Codable, Sendable, Hashable {
    public var format: String
    public var handID: String?
    public var tableName: String?
    public var isTournament: Bool
    public var unitKind: String
    public var currency: String?
    public var smallBlind: Double?
    public var bigBlind: Double?
    public var ante: Double?
    public var playerCount: Int
    public var heroName: String?
    public var heroCards: String?
    public var potType: String
    public var board: [String]
    public var seats: [ParsedSeatSummary]
    public var actions: [ParsedActionEntry]
    public var spots: [ImportedSpotSummary]
    public var warnings: [String]

    enum CodingKeys: String, CodingKey {
        case format
        case handID = "hand_id"
        case tableName = "table_name"
        case isTournament = "is_tournament"
        case unitKind = "unit_kind"
        case currency
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
        case ante
        case playerCount = "player_count"
        case heroName = "hero_name"
        case heroCards = "hero_cards"
        case potType = "pot_type"
        case board
        case seats
        case actions
        case spots
        case warnings
    }
}

/// Response from `POST /api/practice/import-hand` (Q-18: strictly ephemeral, never persisted).
public struct EphemeralImportedHand: Codable, Sendable, Hashable {
    public var ephemeral: Bool
    public var notice: String
    public var parsed: ParsedHandSummary
    public var spots: [ImportedSpotSummary]
    public var solvedSpotIndex: Int?
    public var solvedSpot: CoachSolverBreakdown?
    public var caveats: [String]

    enum CodingKeys: String, CodingKey {
        case ephemeral
        case notice
        case parsed
        case spots
        case solvedSpotIndex = "solved_spot_index"
        case solvedSpot = "solved_spot"
        case caveats
    }
}

// MARK: - Formatting & Synthetic Replay Helpers

public enum CoachSolverWords {
    public static let ranks = ["A", "K", "Q", "J", "T", "9", "8", "7", "6", "5", "4", "3", "2"]

    /// Canonical 13x13 hand-class label at `(row, col)` (0 = Ace .. 12 = Deuce).
    public static func matrixLabel(row: Int, col: Int) -> String {
        guard row >= 0, row < 13, col >= 0, col < 13 else { return "" }
        if row == col { return "\(ranks[row])\(ranks[col])" }
        if row < col { return "\(ranks[row])\(ranks[col])s" }
        return "\(ranks[col])\(ranks[row])o"
    }

    public static func formatEVBB(_ value: Double) -> String {
        let rounded = (value * 100).rounded() / 100
        let sign = rounded > 0 ? "+" : ""
        return "\(sign)\(String(format: "%.2f", rounded)) BB"
    }

    public static func formatEVLossBB(_ value: Double) -> String {
        let clamped = max(0, (value * 100).rounded() / 100)
        if clamped < 0.005 { return "0.00 BB" }
        return "-\(String(format: "%.2f", clamped)) BB"
    }

    public static func formatChips(_ value: Double) -> String {
        let rounded = (value * 10).rounded() / 10
        if rounded.truncatingRemainder(dividingBy: 1) == 0 {
            return ConfigResponse.chips(Int(rounded))
        }
        return String(format: "%.1f", rounded)
    }

    public static func gradeLabel(_ grade: String) -> String {
        switch grade.lowercased() {
        case "best": "Best"
        case "good": "Good"
        case "inaccuracy": "Inaccuracy"
        case "mistake": "Mistake"
        case "blunder": "Blunder"
        default: grade.capitalized
        }
    }

    /// Parse a single card string like `"Ah"`, `"Td"`, `"2c"` into a `ProtocolV2.Card`.
    public static func parseCard(_ raw: String) -> Card? {
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard s.count == 2 else { return nil }
        let chars = Array(s)
        let rankMap: [Character: Int] = [
            "2": 2, "3": 3, "4": 4, "5": 5, "6": 6, "7": 7, "8": 8,
            "9": 9, "T": 10, "t": 10, "J": 11, "j": 11, "Q": 12, "q": 12,
            "K": 13, "k": 13, "A": 14, "a": 14,
        ]
        let suitMap: [Character: Suit] = [
            "c": .clubs, "C": .clubs,
            "d": .diamonds, "D": .diamonds,
            "h": .hearts, "H": .hearts,
            "s": .spades, "S": .spades,
        ]
        guard let rank = rankMap[chars[0]], let suit = suitMap[chars[1]] else { return nil }
        return Card(rank: rank, suit: suit)
    }

    /// Parse one or more cards from `"Ah Kd"`, `"AhKd"`, or `["Ah", "Kd"]`.
    public static func parseCards(_ raw: String) -> [Card] {
        let compact = raw.replacingOccurrences(of: " ", with: "")
            .replacingOccurrences(of: ",", with: "")
            .replacingOccurrences(of: "[", with: "")
            .replacingOccurrences(of: "]", with: "")
        var out: [Card] = []
        let chars = Array(compact)
        var i = 0
        while i + 1 < chars.count {
            let pair = String([chars[i], chars[i + 1]])
            if let card = parseCard(pair) {
                out.append(card)
                i += 2
            } else {
                i += 1
            }
        }
        return out
    }

    /// Build a strictly in-memory `HandDetail` from an imported PokerStars/PHH hand so
    /// `HandReplayView` can step through it natively without persisting anything (Q-18).
    public static func syntheticHandDetail(from parsed: ParsedHandSummary, rawText: String) -> HandDetail? {
        guard !parsed.seats.isEmpty else { return nil }
        // Scale fractional currency amounts (e.g. $0.50/$1.00) by 100 so Replay keeps integer chips.
        let needsScale = [parsed.smallBlind, parsed.bigBlind, parsed.ante]
            .compactMap { $0 }
            .contains { $0.truncatingRemainder(dividingBy: 1) != 0 }
            || parsed.seats.contains { $0.startingStack.truncatingRemainder(dividingBy: 1) != 0 }
            || parsed.actions.compactMap(\.amount).contains { $0.truncatingRemainder(dividingBy: 1) != 0 }
        let scale: Double = needsScale ? 100 : 1
        let toChips: (Double) -> Int = { max(0, Int(($0 * scale).rounded())) }

        let sb = toChips(parsed.smallBlind ?? max(1, (parsed.bigBlind ?? 2) / 2))
        let bb = max(1, toChips(parsed.bigBlind ?? 2))

        var seatIndexByName: [String: Int] = [:]
        var handSeats: [HandSeat] = []
        var buttonIndex = 0
        var heroSeatIndex = 0
        var heroCards: [Card] = parsed.heroCards.map(parseCards) ?? []

        for (idx, seat) in parsed.seats.enumerated() {
            seatIndexByName[seat.name] = idx
            let parsedHole = seat.holeCards.map(parseCards)
            let cards = (parsedHole?.isEmpty == false) ? parsedHole : (seat.isHero && !heroCards.isEmpty ? heroCards : nil)
            if seat.isHero {
                heroSeatIndex = idx
                if heroCards.isEmpty, let c = cards { heroCards = c }
            }
            if seat.position.uppercased() == "BTN" || seat.position.uppercased() == "BU" || seat.position.uppercased() == "SB/BTN" {
                buttonIndex = idx
            }
            handSeats.append(
                HandSeat(
                    seat: idx,
                    name: seat.name,
                    kind: .human,
                    bot: nil,
                    you: seat.isHero,
                    cards: cards,
                    shown: cards != nil && !seat.isHero,
                    net: 0
                )
            )
        }

        // Convert parsed actions into `ActionRecord`s, mapping street strings and tracking street totals.
        var posts: [Post] = []
        var actions: [ActionRecord] = []
        var streetTotals: [Int: Int] = [:]
        var currentStreet: Street = .preFlop
        var totalPot = 0

        for entry in parsed.actions {
            guard let seatIdx = seatIndexByName[entry.player] else { continue }
            let street = mapStreet(entry.street)
            if street != currentStreet {
                currentStreet = street
                streetTotals.removeAll()
            }
            let kindLower = entry.kind.lowercased()
            let amt = entry.amount.map(toChips) ?? 0
            if kindLower.contains("ante") {
                if amt > 0 {
                    posts.append(Post(seat: seatIdx, kind: .ante, amount: amt, allIn: entry.allIn))
                    totalPot += amt
                }
                continue
            }
            if kindLower.contains("small") || kindLower == "sb" || kindLower == "post_sb" {
                if amt > 0 {
                    posts.append(Post(seat: seatIdx, kind: .smallBlind, amount: amt, allIn: entry.allIn))
                    streetTotals[seatIdx, default: 0] += amt
                    totalPot += amt
                }
                continue
            }
            if kindLower.contains("big") || kindLower == "bb" || kindLower == "post_bb" {
                if amt > 0 {
                    posts.append(Post(seat: seatIdx, kind: .bigBlind, amount: amt, allIn: entry.allIn))
                    streetTotals[seatIdx, default: 0] += amt
                    totalPot += amt
                }
                continue
            }

            let actionKind: ActionKind
            var added = amt
            var to = streetTotals[seatIdx, default: 0]
            if kindLower.contains("fold") {
                actionKind = .fold
                added = 0
            } else if kindLower.contains("check") {
                actionKind = .check
                added = 0
            } else if kindLower.contains("call") {
                actionKind = .call
                to += added
                streetTotals[seatIdx] = to
                totalPot += added
            } else if kindLower.contains("raise") {
                actionKind = .raise
                let prev = streetTotals[seatIdx, default: 0]
                if amt >= prev {
                    to = amt
                    added = max(0, amt - prev)
                } else {
                    to = prev + amt
                    added = amt
                }
                streetTotals[seatIdx] = to
                totalPot += added
            } else if kindLower.contains("bet") || kindLower.contains("all") {
                actionKind = .bet
                let prev = streetTotals[seatIdx, default: 0]
                to = prev + added
                streetTotals[seatIdx] = to
                totalPot += added
            } else {
                continue
            }

            actions.append(
                ActionRecord(
                    seat: seatIdx,
                    street: street,
                    action: actionKind,
                    to: to,
                    added: added,
                    allIn: entry.allIn
                )
            )
        }

        let board = parsed.board.compactMap(parseCard)
        let summary = HandSummary(
            handID: parsed.handID ?? "ephemeral-import",
            tableID: "ephemeral",
            tableName: parsed.tableName ?? "Imported \(parsed.format.uppercased()) hand",
            handNo: 1,
            at: Date().timeIntervalSince1970,
            seat: heroSeatIndex,
            seatCount: handSeats.count,
            smallBlind: sb,
            bigBlind: bb,
            cards: heroCards,
            board: board,
            pot: totalPot,
            net: 0,
            showdown: board.count == 5,
            practice: true
        )

        return HandDetail(
            hand: summary,
            button: buttonIndex,
            seats: handSeats,
            posts: posts,
            actions: actions,
            pots: [],
            uncalled: nil,
            text: rawText
        )
    }

    private static func mapStreet(_ raw: String) -> Street {
        switch raw.lowercased() {
        case "preflop", "pre_flop", "pre-flop": .preFlop
        case "flop": .flop
        case "turn": .turn
        case "river": .river
        default: .preFlop
        }
    }
}
