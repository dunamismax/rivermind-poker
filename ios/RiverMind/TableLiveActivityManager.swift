import ActivityKit
import Foundation
import RiverMindKit

/// Manages the active table's `ActivityKit` Live Activity & Dynamic Island lifecycle (P16.3).
/// Strictly opt-in (`Preferences.liveActivities`), deduplicates state updates, ends cleanly when
/// leaving the table or finishing a tournament, and never passes private hole cards.
@MainActor
final class TableLiveActivityManager {
    private var currentTableID: String?
    private var lastState: RiverMindTableActivityAttributes.ContentState?

    func sync(
        view: TableView?,
        clockOffset: Double,
        tournamentDetail: TournamentDetailResponse?,
        displayInBB: Bool,
        enabled: Bool
    ) {
        guard enabled,
              let view,
              let snapshot = TableLiveActivityBuilder.snapshot(
                  from: view,
                  clockOffset: clockOffset,
                  tournamentDetail: tournamentDetail,
                  displayInBB: displayInBB
              )
        else {
            endAll()
            return
        }

        guard ActivityAuthorizationInfo().areActivitiesEnabled else {
            endAll()
            return
        }

        let nextState = RiverMindTableActivityAttributes.ContentState(snapshot: snapshot)
        if currentTableID == snapshot.tableID, lastState == nextState {
            return
        }

        currentTableID = snapshot.tableID
        lastState = nextState
        let attributes = RiverMindTableActivityAttributes(snapshot: snapshot)
        let stale = staleDate(for: nextState)
        Task.detached {
            await Self.applyOffMain(attributes: attributes, state: nextState, staleDate: stale)
        }
    }

    func endAll() {
        currentTableID = nil
        lastState = nil
        Self.endAllActive()
    }

    static func endAllActive() {
        Task.detached {
            await Self.endAllOffMain()
        }
    }

    private func staleDate(for state: RiverMindTableActivityAttributes.ContentState) -> Date {
        if let deadline = state.turnDeadline {
            return deadline.addingTimeInterval(30)
        }
        if let nextLevel = state.nextLevelAt {
            return max(Date().addingTimeInterval(120), nextLevel.addingTimeInterval(30))
        }
        return Date().addingTimeInterval(300)
    }

    private nonisolated static func applyOffMain(
        attributes: RiverMindTableActivityAttributes,
        state: RiverMindTableActivityAttributes.ContentState,
        staleDate: Date
    ) async {
        let content = ActivityContent(state: state, staleDate: staleDate)
        let active = Activity<RiverMindTableActivityAttributes>.activities
        var matched: Activity<RiverMindTableActivityAttributes>?
        for item in active {
            if item.attributes.tableID == attributes.tableID, matched == nil {
                matched = item
            } else {
                await item.end(nil, dismissalPolicy: .immediate)
            }
        }
        if let matched {
            await matched.update(content)
        } else {
            _ = try? Activity.request(attributes: attributes, content: content, pushType: nil)
        }
    }

    private nonisolated static func endAllOffMain() async {
        for item in Activity<RiverMindTableActivityAttributes>.activities {
            await item.end(nil, dismissalPolicy: .immediate)
        }
    }
}
