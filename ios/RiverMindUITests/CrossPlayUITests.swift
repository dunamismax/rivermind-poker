import XCTest

/// Cross-play (P5D.7): the app at a table with two people in Playwright's browsers, run by
/// `ios/crossplay.sh`, which seats them first and names the table. The app checks or calls
/// at each turn, records the result each hand ended with for the script to compare with
/// the browsers', and must see the people in the browsers act.
@MainActor
final class CrossPlayUITests: XCTestCase {
    func testPlaysWithPeopleInBrowsers() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["RIVERMIND_CROSSPLAY"] == "1", let id = environment["RIVERMIND_JOIN_TABLE"],
              let server = environment["RIVERMIND_SERVER"]
        else { throw XCTSkip("run by ios/crossplay.sh") }
        let names = (environment["RIVERMIND_CROSSPLAY_NAMES"] ?? "").split(separator: "|").map(String.init)
        let hands = Int(environment["RIVERMIND_CROSSPLAY_HANDS"] ?? "") ?? 3
        continueAfterFailure = false

        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launchEnvironment["RIVERMIND_JOIN_TABLE"] = id
        app.launch()
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["table.screen"].waitForExistence(timeout: 30))
        // The two people from the browsers are at the table.
        for name in names {
            let seat = any.matching(NSPredicate(format: "label CONTAINS %@", ": \(name),")).firstMatch
            XCTAssertTrue(seat.waitForExistence(timeout: 30), "\(name) is not at the table")
        }

        let call = app.buttons["table.call"]
        var results: [Int: String] = [:]
        var first: Int?
        let deadline = Date().addingTimeInterval(300)
        while Date() < deadline {
            if let (number, ended) = Self.handAndResult(app) {
                if first == nil { first = number }
                if !ended.isEmpty { results[number] = ended }
                if let first, number >= first + hands + 1 { break }
            }
            if call.exists && call.isEnabled && call.isHittable {
                call.tap()
                usleep(300_000)
            } else {
                usleep(150_000)
            }
        }
        XCTAssertGreaterThanOrEqual(results.count, hands, "the app saw \(results.count) hands end")
        let lines = results.keys.sorted().map { "{\"hand\":\($0),\"result\":\(Self.json(results[$0]!))}" }
        print("CROSSPLAY-RESULTS [" + lines.joined(separator: ",") + "]")

        // The app saw each person in a browser act.
        app.buttons["table.logButton"].tap()
        for name in names {
            let line = app.staticTexts.matching(
                NSPredicate(format: "label MATCHES %@", "^\(NSRegularExpression.escapedPattern(for: name)) (checks|calls|folds|bets|raises).*")
            ).firstMatch
            XCTAssertTrue(line.waitForExistence(timeout: 30), "no action by \(name) in the hand log")
        }
        app.buttons["Close"].firstMatch.tap()
        app.buttons["table.leave"].tap()
    }

    /// The hand's number and the result shown, read from one snapshot of the screen. Each
    /// read of an element's label queries the app again, so reading the number and the result
    /// one after the other can pair a hand with the next hand's empty result (P7.8's crossplay
    /// runs, 2026-12-02); a snapshot holds both from the same moment.
    private static func handAndResult(_ app: XCUIApplication) -> (Int, String)? {
        guard let root = try? app.snapshot() else { return nil }
        var hand: String?
        var result = ""
        var stack: [any XCUIElementSnapshot] = [root]
        while let node = stack.popLast() {
            switch node.identifier {
            case "table.hand": hand = node.label
            case "table.result": result = node.label
            default: stack.append(contentsOf: node.children)
            }
        }
        guard let match = hand?.firstMatch(of: /Hand #(\d+)/), let number = Int(match.1) else { return nil }
        return (number, result)
    }

    private static func json(_ text: String) -> String {
        let data = try! JSONSerialization.data(withJSONObject: [text])
        let array = String(decoding: data, as: UTF8.self)
        return String(array.dropFirst().dropLast())
    }
}
