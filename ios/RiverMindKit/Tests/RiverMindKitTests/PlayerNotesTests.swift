import Foundation
import Testing
@testable import RiverMindKit

@MainActor
@Suite struct PlayerNotesTests {
    private let bobRef = "0123456789abcdef"
    private let carolRef = "fedcba9876543210"

    private func freshDefaults(_ name: String = UUID().uuidString) -> UserDefaults {
        let suite = "com.rivermindpoker.tests.notes.\(name)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        return defaults
    }

    @Test func validatesRefsClampsNotesAndDistinguishesUsernames() {
        #expect(PlayerNotesStore.allTagsCount == 6)
        #expect(PlayerNotesStore.isValidRef(bobRef))
        #expect(PlayerNotesStore.isValidRef("0123456789ABCDEF"))
        #expect(!PlayerNotesStore.isValidRef("short"))
        #expect(!PlayerNotesStore.isValidRef("zzzzzzzzzzzzzzzz"))

        let over = String(repeating: "a", count: 515)
        let clamped = PlayerNotesStore.clampNote(over)
        #expect(PlayerNotesStore.noteLength(clamped) == PlayerNotesStore.maxNoteLength)

        #expect(PlayerNotesStore.isAccountUsername("Ace_High"))
        #expect(!PlayerNotesStore.isAccountUsername("Keen Marten 47"))
        #expect(!PlayerNotesStore.isAccountUsername("ab"))
        #expect(!PlayerNotesStore.isAccountUsername("1player"))
    }

    @Test func persistsGuestNotesLocallyAndBulkImportsOnSignIn() async throws {
        let defaults = freshDefaults()
        let importedJSON = #"""
        {"notes":[
          {"ref":"0123456789abcdef","tag":"tag","note":"Server newer note","updated_at":1800000100},
          {"ref":"fedcba9876543210","tag":"friend","note":"Home game reg","updated_at":1800000200}
        ]}
        """#
        let server = FakeServer([
            "POST /api/notes/import": [.init(body: Data(importedJSON.utf8))],
            "GET /api/notes": [.init(body: Data(importedJSON.utf8))],
        ])
        let client = APIClient(server: local, transport: server.transport)

        // 1. Guest saves two notes locally without touching HTTP
        let guestStore = PlayerNotesStore(client: client, defaults: defaults, now: { 1_800_000_000 })
        #expect(await guestStore.save(ref: bobRef, name: "Bob_Pro", tag: .maniac, note: "Local older note"))
        #expect(await guestStore.save(ref: carolRef, name: "Carol_Home", tag: .friend, note: "Home game reg"))
        #expect(server.requests.isEmpty)

        // 2. Reloaded store still sees persisted guest notes and remembered names (for HandReplayView)
        let reloaded = PlayerNotesStore(client: client, defaults: defaults)
        #expect(reloaded.note(forRef: bobRef)?.tag == .maniac)
        #expect(reloaded.note(forRef: nil, name: "carol_home")?.tag == .friend)

        // 3. Signing in bulk-imports guest notes via POST /api/notes/import (overwrite: false)
        await reloaded.sync(signedIn: true)
        #expect(server.requests.count == 1)
        #expect(server.requests[0].httpMethod == "POST")
        #expect(server.requests[0].url?.path() == "/api/notes/import")
        #expect(reloaded.note(forRef: bobRef)?.tag == .tag)
        #expect(reloaded.note(forRef: bobRef)?.note == "Server newer note")
        #expect(reloaded.note(forRef: carolRef)?.tag == .friend)

        // 4. Subsequent sync with no local staging uses GET /api/notes
        await reloaded.sync(signedIn: true)
        #expect(server.requests.count == 2)
        #expect(server.requests[1].httpMethod == "GET")
        #expect(server.requests[1].url?.path() == "/api/notes")
    }

    @Test func signedInSaveUpdateAndDeleteUseNotesEndpoints() async throws {
        let defaults = freshDefaults()
        let savedJSON = #"{"ref":"0123456789abcdef","tag":"lag","note":"3-bets light","updated_at":1800000300}"#
        let noteOnlyJSON = #"{"ref":"0123456789abcdef","tag":null,"note":"Calls down wide","updated_at":1800000400}"#
        let server = FakeServer([
            "GET /api/notes": [.init(body: Data(#"{"notes":[]}"#.utf8))],
            "PUT /api/notes/0123456789abcdef": [
                .init(body: Data(savedJSON.utf8)),
                .init(body: Data(noteOnlyJSON.utf8)),
            ],
            "DELETE /api/notes/0123456789abcdef": [.init(status: 204, body: Data())],
        ])
        let client = APIClient(server: local, transport: server.transport)
        let store = PlayerNotesStore(client: client, defaults: defaults)
        await store.sync(signedIn: true)

        #expect(await store.save(ref: bobRef, name: "Bob_Pro", tag: .lag, note: "3-bets light"))
        #expect(store.note(forRef: bobRef)?.tag == .lag)

        // Clearing tag while keeping note encodes explicit null for tag
        #expect(await store.save(ref: bobRef, tag: nil, note: "Calls down wide"))
        let putBody = try #require(server.requests[2].httpBody)
        let rawPut = try #require(String(data: putBody, encoding: .utf8))
        #expect(rawPut.contains(#""tag":null"#))
        #expect(store.note(forRef: bobRef)?.tag == nil)
        #expect(store.note(forRef: bobRef)?.note == "Calls down wide")

        // Deleting removes entry via DELETE /api/notes/{ref}
        #expect(await store.delete(ref: bobRef))
        #expect(store.note(forRef: bobRef) == nil)
        #expect(server.requests.last?.httpMethod == "DELETE")
    }

    @Test func decodesFriendTableIDAndSendsRefFriendRequest() async throws {
        let friendsJSON = #"""
        {
          "friends": [
            {
              "ref": "0123456789abcdef",
              "name": "Alice_Pro",
              "status": "friends",
              "since": 1800000000,
              "presence": "playing",
              "table_name": "High Stakes",
              "table_id": "tbl_public_42"
            },
            {
              "ref": "fedcba9876543210",
              "name": "Bob_Pro",
              "status": "incoming",
              "since": 1800000050,
              "presence": null,
              "table_name": null,
              "table_id": null
            }
          ],
          "invites": [],
          "unable": null
        }
        """#
        let server = FakeServer([
            "GET /api/friends": [.init(body: Data(friendsJSON.utf8))],
            "POST /api/friends": [.init(status: 201, body: Data(friendsJSON.utf8))],
        ])
        let client = APIClient(server: local, transport: server.transport)
        let model = FriendsModel(client: client)
        await model.load()

        let list = try #require(model.list.value)
        #expect(list.friends.count == 2)
        #expect(list.friends[0].tableID == "tbl_public_42")
        #expect(list.friends[1].tableID == nil)
        #expect(FriendWords.friendLine(list.friends[0].base) == "At a table: High Stakes")

        // One-tap Add friend by seat ref sends {"ref": "..."}
        _ = try await client.askFriend(ref: "0123456789ABCDEF")
        let req = try #require(server.requests.last)
        #expect(req.httpMethod == "POST")
        #expect(req.url?.path() == "/api/friends")
        let sent = try JSONSerialization.jsonObject(with: try #require(req.httpBody)) as? [String: Any]
        #expect(sent?["ref"] as? String == "0123456789abcdef")
    }
}

private extension PlayerNotesStore {
    nonisolated static var allTagsCount: Int { PlayerNoteTag.allCases.count }
}

/// Live server integration test for P14.2 `/api/notes` CRUD + import and `/api/friends`.
@Suite(.enabled(if: Server.from(environment: ProcessInfo.processInfo.environment) != nil))
@MainActor
struct PlayerNotesLocalServerTests {
    let server = Server.from(environment: ProcessInfo.processInfo.environment)!

    @Test func roundTripsPrivateNotesAndImportAgainstLiveServer() async throws {
        let client = APIClient(server: server)
        _ = try await client.startSession()
        let targetRef = "0123456789abcdef"
        let importRef = "fedcba9876543210"

        #expect(try await client.playerNotes().isEmpty)

        let saved = try await client.savePlayerNote(ref: targetRef, tag: .lag, note: "3-bets BTN wide")
        #expect(saved.ref == targetRef)
        #expect(saved.tag == .lag)
        #expect(saved.note == "3-bets BTN wide")

        let imported = try await client.importPlayerNotes([
            PlayerNoteImportEntry(ref: targetRef, tag: .nit, note: "Should not overwrite"),
            PlayerNoteImportEntry(ref: importRef, tag: .friend, note: "Home game regular"),
        ])
        #expect(imported.count == 2)
        #expect(imported.first(where: { $0.ref == targetRef })?.tag == .lag)
        #expect(imported.first(where: { $0.ref == importRef })?.tag == .friend)

        try await client.deletePlayerNote(ref: targetRef)
        try await client.deletePlayerNote(ref: importRef)
        #expect(try await client.playerNotes().isEmpty)

        // Friends list decodes cleanly (with unable message for anonymous guest)
        let friends = try await client.friendsList()
        #expect(friends.unable != nil)
    }
}
