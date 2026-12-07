import ActivityKit
import RiverMindKit
import SwiftUI
import WidgetKit

/// Lock Screen & Dynamic Island Live Activity for an active RiverMind cash or tournament table (P16.3).
/// Displays active turn countdown, blinds, pot, status, and (in tournaments) current rank &
/// next blind-level timer. Private hole cards are never included in `RiverMindTableActivityAttributes`.
struct TableLiveActivityWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: RiverMindTableActivityAttributes.self) { context in
            LockScreenTableView(attributes: context.attributes, state: context.state)
                .activityBackgroundTint(Palette.night.color)
                .activitySystemActionForegroundColor(Palette.goldLight.color)
                .widgetURL(TableLiveActivityBuilder.tableURL(tableID: context.attributes.tableID))
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 4) {
                            Image(systemName: context.attributes.isTournament ? "trophy.fill" : "suit.spade.fill")
                                .font(.caption2)
                                .foregroundStyle(Palette.gold.color)
                            Text(context.attributes.isTournament ? "Tournament" : "Cash")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(Palette.mist.text)
                        }
                        Text(context.state.blindsText)
                            .font(.caption.weight(.bold).monospacedDigit())
                            .foregroundStyle(Palette.paper.color)
                            .lineLimit(1)
                    }
                }
                DynamicIslandExpandedRegion(.trailing) {
                    VStack(alignment: .trailing, spacing: 2) {
                        if context.state.isMyTurn, let deadline = context.state.turnDeadline {
                            Text("Your turn")
                                .font(.caption2.weight(.bold))
                                .foregroundStyle(Palette.goldLight.color)
                            Text(timerInterval: Date()...max(Date(), deadline), countsDown: true)
                                .font(.caption.weight(.bold).monospacedDigit())
                                .foregroundStyle(Palette.goldLight.color)
                                .frame(minWidth: 38, alignment: .trailing)
                        } else {
                            Text(context.state.potText)
                                .font(.caption.weight(.semibold).monospacedDigit())
                                .foregroundStyle(Palette.goldLight.color)
                                .lineLimit(1)
                        }
                    }
                }
                DynamicIslandExpandedRegion(.center) {
                    Text(context.attributes.tableName)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Palette.paper.color)
                        .lineLimit(1)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack(spacing: 10) {
                        Text(context.state.statusText)
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(context.state.isMyTurn ? Palette.goldLight.color : Palette.mist.text)
                            .lineLimit(1)
                        Spacer()
                        if context.attributes.isTournament {
                            tournamentFooter(state: context.state)
                        } else {
                            Text(context.state.potText)
                                .font(.caption2.weight(.semibold).monospacedDigit())
                                .foregroundStyle(Palette.paperShade.text)
                        }
                    }
                }
            } compactLeading: {
                HStack(spacing: 4) {
                    Image(systemName: context.state.isMyTurn ? "bolt.circle.fill" : "suit.spade.fill")
                        .font(.caption2)
                        .foregroundStyle(context.state.isMyTurn ? Palette.goldLight.color : Palette.gold.color)
                    if context.state.isMyTurn {
                        Text("Turn")
                            .font(.caption2.weight(.bold))
                            .foregroundStyle(Palette.goldLight.color)
                    } else if context.attributes.isTournament, let rank = context.state.tournamentRank {
                        Text("#\(rank)")
                            .font(.caption2.weight(.bold).monospacedDigit())
                            .foregroundStyle(Palette.paper.color)
                    } else {
                        Text(context.state.blindsText)
                            .font(.caption2.weight(.semibold).monospacedDigit())
                            .foregroundStyle(Palette.paper.color)
                            .lineLimit(1)
                    }
                }
            } compactTrailing: {
                if context.state.isMyTurn, let deadline = context.state.turnDeadline {
                    Text(timerInterval: Date()...max(Date(), deadline), countsDown: true)
                        .font(.caption2.weight(.bold).monospacedDigit())
                        .foregroundStyle(Palette.goldLight.color)
                        .frame(maxWidth: 44, alignment: .trailing)
                } else if context.attributes.isTournament, let nextLevel = context.state.nextLevelAt {
                    Text(timerInterval: Date()...max(Date(), nextLevel), countsDown: true)
                        .font(.caption2.weight(.semibold).monospacedDigit())
                        .foregroundStyle(Palette.mist.text)
                        .frame(maxWidth: 48, alignment: .trailing)
                } else {
                    Text(context.state.potText)
                        .font(.caption2.weight(.semibold).monospacedDigit())
                        .foregroundStyle(Palette.goldLight.color)
                        .lineLimit(1)
                }
            } minimal: {
                Image(systemName: context.state.isMyTurn ? "bolt.circle.fill" : "suit.spade.fill")
                    .font(.caption2)
                    .foregroundStyle(context.state.isMyTurn ? Palette.goldLight.color : Palette.gold.color)
            }
            .widgetURL(TableLiveActivityBuilder.tableURL(tableID: context.attributes.tableID))
        }
    }

    @ViewBuilder
    private func tournamentFooter(state: RiverMindTableActivityAttributes.ContentState) -> some View {
        HStack(spacing: 6) {
            if let rank = state.tournamentRank, let left = state.tournamentPlayersLeft {
                Text("#\(rank)/\(left)")
                    .font(.caption2.weight(.bold).monospacedDigit())
                    .foregroundStyle(Palette.goldLight.color)
            } else if let left = state.tournamentPlayersLeft {
                Text("\(left) left")
                    .font(.caption2.weight(.semibold).monospacedDigit())
                    .foregroundStyle(Palette.mist.text)
            }
            if let level = state.tournamentLevel {
                Text("L\(level)")
                    .font(.caption2.weight(.semibold).monospacedDigit())
                    .foregroundStyle(Palette.paperShade.text)
            }
            if let nextLevel = state.nextLevelAt {
                Text(timerInterval: Date()...max(Date(), nextLevel), countsDown: true)
                    .font(.caption2.weight(.semibold).monospacedDigit())
                    .foregroundStyle(Palette.mist.text)
                    .frame(maxWidth: 46, alignment: .trailing)
            }
        }
    }
}

private struct LockScreenTableView: View {
    let attributes: RiverMindTableActivityAttributes
    let state: RiverMindTableActivityAttributes.ContentState

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: attributes.isTournament ? "trophy.fill" : "suit.spade.fill")
                    .foregroundStyle(Palette.gold.color)
                Text(attributes.tableName)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.paper.color)
                    .lineLimit(1)
                Spacer()
                if state.isMyTurn, let deadline = state.turnDeadline {
                    HStack(spacing: 4) {
                        Circle()
                            .fill(Palette.goldLight.color)
                            .frame(width: 7, height: 7)
                        Text("Your turn")
                            .font(.caption.weight(.bold))
                        Text(timerInterval: Date()...max(Date(), deadline), countsDown: true)
                            .font(.caption.weight(.bold).monospacedDigit())
                            .frame(minWidth: 34, alignment: .trailing)
                    }
                    .foregroundStyle(Palette.ink.color)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Palette.gold.color, in: .capsule)
                } else {
                    Text(state.statusText)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(state.paused ? Palette.goldLight.color : Palette.mist.text)
                        .lineLimit(1)
                }
            }

            HStack(spacing: 12) {
                Label(state.blindsText, systemImage: "circle.grid.2x1.fill")
                    .font(.caption.weight(.semibold).monospacedDigit())
                    .foregroundStyle(Palette.paperShade.text)
                Text(state.potText)
                    .font(.caption.weight(.bold).monospacedDigit())
                    .foregroundStyle(Palette.goldLight.color)
                Spacer()
                if attributes.isTournament {
                    HStack(spacing: 6) {
                        if let rank = state.tournamentRank, let left = state.tournamentPlayersLeft {
                            Text("#\(rank)/\(left)")
                                .font(.caption.weight(.bold).monospacedDigit())
                                .foregroundStyle(Palette.goldLight.color)
                        } else if let left = state.tournamentPlayersLeft {
                            Text("\(left) left")
                                .font(.caption.weight(.semibold).monospacedDigit())
                                .foregroundStyle(Palette.mist.text)
                        }
                        if let level = state.tournamentLevel {
                            Text("L\(level)")
                                .font(.caption.weight(.semibold).monospacedDigit())
                                .foregroundStyle(Palette.paperShade.text)
                        }
                        if let nextLevel = state.nextLevelAt {
                            HStack(spacing: 2) {
                                Image(systemName: "timer")
                                    .font(.caption2)
                                Text(timerInterval: Date()...max(Date(), nextLevel), countsDown: true)
                                    .font(.caption.weight(.semibold).monospacedDigit())
                                    .frame(minWidth: 38, alignment: .trailing)
                            }
                            .foregroundStyle(Palette.mist.text)
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}
