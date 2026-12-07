import Foundation
import Testing

@testable import RiverMindKit

/// Unit tests for P14.3 Play-Money Home-Game Clubs (`Clubs.swift`) and opt-in
/// `push_settings.club` notifications + `/clubs` deep link routing (`Push.swift`).
@MainActor
struct ClubsTests {
    @Test func clubValidationAndPermissionsFollowServerRules() {
        #expect(ClubsWords.nameProblem("ab") != nil)
        #expect(ClubsWords.nameProblem("Friday Night Felt") == nil)
        #expect(ClubsWords.tagProblem("A") != nil)
        #expect(ClubsWords.tagProblem("A-B") != nil)
        #expect(ClubsWords.tagProblem("FNF") == nil)
        #expect(ClubsWords.formatBB100(12.34) == "+12.3")
        #expect(ClubsWords.formatBB100(nil) == "—")

        let owner = ClubMember(ref: "p1", name: "Alice", role: .owner, joinedAt: 1, you: true)
        let admin = ClubMember(ref: "p2", name: "Bob", role: .admin, joinedAt: 2, you: false)
        let member = ClubMember(ref: "p3", name: "Cara", role: .member, joinedAt: 3, you: false)

        #expect(ClubsWords.canManageRoles(myRole: .owner))
        #expect(!ClubsWords.canManageRoles(myRole: .admin))
        #expect(!ClubsWords.canRemove(myRole: .owner, target: owner))
        #expect(ClubsWords.canRemove(myRole: .owner, target: admin))
        #expect(!ClubsWords.canRemove(myRole: .admin, target: admin))
        #expect(ClubsWords.canRemove(myRole: .admin, target: member))
        #expect(!ClubsWords.canRemove(myRole: .member, target: admin))
    }

    @Test func clubEndpointsEncodeAndDecodeCleanly() async throws {
        let server = try #require(Server(origin: "http://127.0.0.1:4320"))
        let clubDetailJSON = """
        {
          "id": "club_abc123",
          "name": "Friday Night Felt",
          "tag": "FNF",
          "invite_code": "K8M2P9Q4RT",
          "role": "owner",
          "member_count": 2,
          "season_started_at": 1700000000,
          "created_at": 1700000000,
          "members": [
            {"ref": "ref_a", "name": "Alice", "role": "owner", "joined_at": 1700000000, "you": true},
            {"ref": "ref_b", "name": "Bob", "role": "member", "joined_at": 1700000100, "you": false}
          ],
          "tables": [],
          "tournaments": []
        }
        """
        let listJSON = """
        {
          "clubs": [
            {
              "id": "club_abc123",
              "name": "Friday Night Felt",
              "tag": "FNF",
              "invite_code": "K8M2P9Q4RT",
              "role": "owner",
              "member_count": 2,
              "active_games": 1,
              "season_started_at": 1700000000,
              "created_at": 1700000000
            }
          ],
          "unable": null
        }
        """
        let boardJSON = """
        {
          "club_id": "club_abc123",
          "period": "season",
          "season_started_at": 1700000000,
          "entries": [
            {
              "rank": 1,
              "ref": "ref_a",
              "name": "Alice",
              "role": "owner",
              "hands": 45,
              "cash_net": 2400,
              "bb_per_100": 53.3,
              "tournaments_played": 2,
              "tournament_wins": 1,
              "tournament_cashes": 2,
              "tournament_net": 1500,
              "tournament_points": 16,
              "you": true
            }
          ]
        }
        """

        let client = APIClient(server: server, session: MemorySessionStore()) { request in
            let url = try #require(request.url)
            let method = request.httpMethod ?? "GET"
            let http = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: nil,
                headerFields: ["Content-Type": "application/json"])!
            let noContent = HTTPURLResponse(url: url, statusCode: 204, httpVersion: nil, headerFields: nil)!

            switch (method, url.path) {
            case ("GET", "/api/clubs"):
                return (Data(listJSON.utf8), http)
            case ("POST", "/api/clubs"):
                return (Data(clubDetailJSON.utf8), http)
            case ("POST", "/api/clubs/join"):
                return (Data(clubDetailJSON.utf8), http)
            case ("GET", "/api/clubs/club_abc123"):
                return (Data(clubDetailJSON.utf8), http)
            case ("POST", "/api/clubs/club_abc123/members/ref_b/role"):
                return (Data(clubDetailJSON.utf8), http)
            case ("DELETE", "/api/clubs/club_abc123/members/ref_b"):
                return (Data(), noContent)
            case ("POST", "/api/clubs/club_abc123/leave"):
                return (Data(), noContent)
            case ("GET", "/api/clubs/club_abc123/leaderboard"):
                #expect(url.query == "period=season")
                return (Data(boardJSON.utf8), http)
            case ("POST", "/api/tables"):
                let body = String(decoding: request.httpBody ?? Data(), as: UTF8.self)
                #expect(body.contains(#""club_id":"club_abc123""#))
                #expect(body.contains(#""bots":null"#))
                #expect(body.contains(#""private":true"#))
                return (Data(#"{"table_id":"t_club1","seat":0,"invite":"INV123"}"#.utf8), http)
            case ("POST", "/api/tournaments"):
                let body = String(decoding: request.httpBody ?? Data(), as: UTF8.self)
                #expect(body.contains(#""club_id":"club_abc123""#))
                #expect(body.contains(#""kind":"mtt""#))
                #expect(body.contains(#""field":18"#))
                return (Data(#"{"table_id":"mtt_club1","seat":0,"invite":"INV456"}"#.utf8), http)
            default:
                throw APIError.status(404, detail: "unexpected \(method) \(url.path)")
            }
        }

        let listed = try await client.clubs()
        #expect(listed.clubs.count == 1)
        #expect(listed.clubs[0].tag == "FNF")
        #expect(listed.clubs[0].activeGames == 1)

        let created = try await client.createClub(name: "Friday Night Felt", tag: "FNF")
        #expect(created.inviteCode == "K8M2P9Q4RT")

        let joined = try await client.joinClub(inviteCode: "K8M2P9Q4RT")
        #expect(joined.members.count == 2)

        let board = try await client.clubLeaderboard("club_abc123", period: .season)
        #expect(board.entries.first?.totalNet == 3900)
        #expect(board.entries.first?.tournamentPoints == 16)

        _ = try await client.setClubMemberRole(clubID: "club_abc123", ref: "ref_b", role: .admin)
        try await client.removeClubMember(clubID: "club_abc123", ref: "ref_b")

        let cash = try await client.newClubTable(
            NewClubTableRequest(seats: 6, bots: nil, bigBlind: 100, buyIn: 10000, clubID: "club_abc123"))
        #expect(cash.tableID == "t_club1")

        let mtt = try await client.newClubTournament(
            NewClubTournamentRequest(seats: 9, buyIn: 0, levelSeconds: 180, bots: "hard", kind: .mtt, field: 18, clubID: "club_abc123"))
        #expect(mtt.tableID == "mtt_club1")

        try await client.leaveClub("club_abc123")
    }

    @Test func clubPushPreferenceAndDeepLinkRoutesWork() async throws {
        actor ClubState {
            var enabled = false
            func set(_ v: Bool) { enabled = v }
        }
        let state = ClubState()
        let server = try #require(Server(origin: "http://127.0.0.1:4320"))
        let client = APIClient(server: server, session: MemorySessionStore()) { request in
            let url = try #require(request.url)
            let http = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: nil,
                headerFields: ["Content-Type": "application/json"])!
            if url.path == "/api/push" && request.httpMethod == "GET" {
                let storedClub = await state.enabled
                let json = #"{"web_key":null,"apns":true,"preferences":{"turn":true,"friends":true,"invites":true,"club":\#(storedClub)},"subscriptions":1}"#
                return (Data(json.utf8), http)
            }
            if url.path == "/api/push/preferences" && request.httpMethod == "PUT" {
                let decoded = try JSONDecoder().decode(ExtendedPushPreferences.self, from: request.httpBody ?? Data())
                await state.set(decoded.club)
                let json = #"{"web_key":null,"apns":true,"preferences":{"turn":\#(decoded.turn),"friends":\#(decoded.friends),"invites":\#(decoded.invites),"club":\#(decoded.club)},"subscriptions":1}"#
                return (Data(json.utf8), http)
            }
            throw APIError.status(404, detail: "unexpected \(url.path)")
        }

        final class MockPermission: PushPermission {
            func request() async -> Bool { true }
            func register() {}
            func unregister() {}
        }

        let suiteName = "ClubsTests.push.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defaults.removePersistentDomain(forName: suiteName)

        let push = AppPush(service: client, permission: MockPermission(), sandbox: true, defaults: defaults)
        await push.start()
        #expect(push.offered)
        #expect(push.clubAlerts == false)

        await push.setClub(true)
        #expect(push.clubAlerts == true)
        #expect(push.preferences?.turn == true)

        // Updating another preference preserves `clubAlerts == true`.
        await push.set(PushPreferences(turn: true, friends: false, invites: true))
        #expect(push.clubAlerts == true)
        #expect(push.preferences?.friends == false)

        // Deep-link routing for club notifications
        #expect(AppRoute.parse("/clubs?club=club_abc&table=t_77") == .table("t_77"))
        #expect(AppRoute.parse("/clubs?club=club_abc") == .clubs("club_abc"))
        #expect(AppRoute.parse("/clubs") == .clubs(nil))
    }
}
