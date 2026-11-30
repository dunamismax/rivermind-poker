import Testing
@testable import RiverMindKit

/// The table's keys on a hardware keyboard (P6A.10): what each key does, as the page's
/// `tableKey` and voice keydown have it, and V held to talk.
struct TalkKeyTests {
    @Test func theKeysAreThePages() {
        #expect(TableKey("f") == .fold)
        #expect(TableKey("F") == .fold)
        #expect(TableKey("c") == .call)
        #expect(TableKey("R") == .raise)
        #expect((1...5).map { TableKey(String($0)) } == (0...4).map { .size($0) })
        #expect(TableKey("m") == .mute)
        #expect(TableKey("D") == .deafen)
        #expect(TableKey("v") == .talk)
        // As shortcuts.spec.ts: no other key acts.
        for key in ["0", "6", "a", "x", "\r", " ", "\u{1b}", "", "ff"] {
            #expect(TableKey(key) == nil, "\(key)")
        }
    }

    @Test func onlyVIsHeldSoEachKeyActsByOnePath() {
        let keys: [TableKey] = [.fold, .call, .raise, .size(0), .size(4), .mute, .deafen, .talk]
        #expect(keys.filter(\.held) == [.talk])
        // Every key the settings list maps to one action.
        let listed = TableKeys.shortcuts.flatMap { $0.keys == "1 to 5" ? ["1", "2", "3", "4", "5"] : [$0.keys] }
        #expect(listed.allSatisfy { TableKey($0) != nil })
        #expect(Set(listed.compactMap(TableKey.init).map { "\($0)" }).count == listed.count)
    }

    static let talking = TalkKey.Context(inVoice: true, pushToTalk: true, shortcuts: true, editing: false, modified: false)

    @Test func holdingVTalksAndLettingGoStops() {
        var key = TalkKey()
        #expect(key.down(Self.talking) == .press)
        #expect(key.held)
        // A keyboard's repeat, or a second report of the press, presses once.
        #expect(key.down(Self.talking) == nil)
        #expect(key.up() == .release)
        #expect(!key.held)
        #expect(key.up() == nil)
    }

    @Test func vDoesNothingWhereThePageWouldNot() {
        var cases: [TalkKey.Context] = []
        for change in [\TalkKey.Context.inVoice, \.pushToTalk, \.shortcuts] {
            var context = Self.talking
            context[keyPath: change] = false
            cases.append(context)
        }
        for change in [\TalkKey.Context.editing, \.modified] {
            var context = Self.talking
            context[keyPath: change] = true
            cases.append(context)
        }
        for context in cases {
            var key = TalkKey()
            #expect(key.down(context) == nil, "\(context)")
            #expect(key.up() == nil, "a release with nothing pressed tells the page nothing")
        }
    }
}
