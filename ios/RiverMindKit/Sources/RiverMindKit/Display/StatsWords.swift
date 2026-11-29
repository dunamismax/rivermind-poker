import Foundation

/// The words of the stats panel (P6.2), ported from `web/src/lib/nl/stats.ts` and held to
/// it by the display fixture.
public enum StatsWords {
    public struct Line: Sendable, Hashable, Decodable {
        public enum Key: String, Sendable, Hashable, Decodable {
            case hands, net, vpip, pfr, bb
        }

        public let key: Key
        public let label: String
        public let value: String
        /// What the figure means, for a screen reader.
        public let about: String
    }

    public static let title = "Your stats"
    public static let note = "From hands at tables played for your wallet’s chips. Practice hands do not count."
    public static let none = "No hands at a wallet table yet: your stats start with your first one."

    public static func lines(_ stats: StatsResponse) -> [Line] {
        [
            Line(key: .hands, label: "Hands", value: count(Double(stats.hands)), about: "Hands you were dealt into"),
            Line(key: .net, label: "Net chips", value: signed(Double(stats.net)), about: "Chips won less chips lost"),
            Line(
                key: .vpip, label: "VPIP", value: rate(stats.vpip),
                about: "How often you put chips in before the flop by choice: a call, bet or raise"),
            Line(key: .pfr, label: "PFR", value: rate(stats.pfr), about: "How often you raised before the flop"),
            Line(
                key: .bb, label: "BB/100", value: stats.bbPer100.map(signed) ?? "–",
                about: "Big blinds won per 100 hands"),
        ]
    }

    /// The line under the figures about practice hands, or nil when there are none.
    public static func practiceLine(_ stats: StatsResponse) -> String? {
        let n = stats.practiceHands
        guard n != 0 else { return nil }
        return "\(count(Double(n))) practice hand\(n == 1 ? "" : "s") not counted."
    }

    /// The note under the figures, with the practice line when there is one.
    public static func footer(_ stats: StatsResponse) -> String {
        practiceLine(stats).map { "\(note) \($0)" } ?? note
    }

    /// `toLocaleString('en-US')`: grouped thousands and at most three decimals, trailing
    /// zeros dropped. The server sends rates rounded to one decimal, which `toFixed`'s
    /// rounding of the exact binary value gives as ICU's does.
    static func count(_ value: Double) -> String {
        let fixed = Faces.toFixed(abs(value), 3)
        let parts = fixed.split(separator: ".", omittingEmptySubsequences: false)
        let whole = Int(parts[0]) ?? 0
        var fraction = parts.count > 1 ? String(parts[1]) : ""
        while fraction.hasSuffix("0") { fraction.removeLast() }
        let digits = ConfigResponse.chips(whole) + (fraction.isEmpty ? "" : "." + fraction)
        return value < 0 ? "-" + digits : digits
    }

    static func signed(_ value: Double) -> String {
        value > 0 ? "+" + count(value) : count(value)
    }

    static func rate(_ value: Double?) -> String {
        value.map { "\(Faces.toFixed($0, 1))%" } ?? "–"
    }
}
