import RiverMindKit
import SwiftUI

/// An invite opened while the app is at a table (P6A.3), over the felt as the hand review is:
/// the zone and its buttons stay where they are, so a turn that comes while it is open can be
/// played. The invited table's stakes and seats, what leaving costs when a hand is under way,
/// and “Leave and join” or “Stay here”: nothing leaves the table until the guest chooses, and
/// the table is left only once the invited one has taken them (`leaveAndAcceptInvite`).
struct InviteCard: View {
    let lobby: LobbyModel
    let table: TableConnection
    let invite: LobbyModel.InviteState

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("You are invited")
                .kitFont(Metrics.textL)
                .foregroundStyle(Palette.gold.color)
                .accessibilityAddTraits(.isHeader)
            details
                .frame(maxWidth: .infinity, alignment: .leading)
            buttons
        }
        .padding(14)
        .frame(maxWidth: 420, alignment: .leading)
        .kitFrame(.raised)
        .padding(8)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("tableInvite")
    }

    private var offer: InviteAtTable.Offer {
        InviteAtTable.offer(invite, at: table.view, balance: lobby.balance)
    }

    @ViewBuilder private var details: some View {
        if let listed = invite.table {
            Text(LobbyWords.inviteLine(listed))
                .foregroundStyle(Palette.paper.text)
                .accessibilityIdentifier("tableInvite.table")
            Text(InviteAtTable.seatsLine(listed))
                .foregroundStyle(Palette.paperShade.text)
                .accessibilityIdentifier("tableInvite.seats")
        }
        switch offer {
        case .reading:
            ProgressView()
        case let .unusable(error):
            Text(error)
                .foregroundStyle(Palette.redLight.color)
                .accessibilityIdentifier("tableInvite.error")
        case .here:
            Text("It is for the table you are at.")
                .foregroundStyle(Palette.paperShade.text)
                .accessibilityIdentifier("tableInvite.here")
        case let .waiting(position):
            Text("You are number \(position) in line for a seat there.")
                .foregroundStyle(Palette.greenLight.color)
                .accessibilityIdentifier("tableInvite.waiting")
        case let .join(full, short):
            if let short {
                Text(short)
                    .foregroundStyle(Palette.redLight.color)
                    .accessibilityIdentifier("tableInvite.short")
            } else if let cost = InviteAtTable.leaveCost(table.view), !joinsHere {
                Text(cost)
                    .foregroundStyle(Palette.goldLight.color)
                    .accessibilityIdentifier("tableInvite.cost")
            }
            if full {
                Text("It is full: you would join the line for a seat.")
                    .foregroundStyle(Palette.paperShade.text)
            }
        }
        if let refused = invite.refused {
            Text(refused)
                .foregroundStyle(Palette.redLight.color)
                .accessibilityIdentifier("tableInvite.refused")
        }
    }

    @ViewBuilder private var buttons: some View {
        switch offer {
        case let .join(full, short):
            Button {
                Task { await lobby.leaveAndAcceptInvite(on: table) }
            } label: {
                Text(joinLabel(full: full))
            }
            .buttonStyle(.kit(.amber, wide: true))
            .disabled(lobby.busy != nil || short != nil || !canLeave)
            .accessibilityIdentifier("tableInvite.join")
            Button("Stay here") { lobby.dismissInvite() }
                .buttonStyle(.kit(wide: true))
                .accessibilityIdentifier("tableInvite.stay")
        default:
            Button(offer == .reading ? "Stay here" : "Close") { lobby.dismissInvite() }
                .buttonStyle(.kit(wide: true))
                .accessibilityIdentifier("tableInvite.stay")
        }
    }

    /// The invite is for the table the guest is watching: joining leaves nothing.
    private var joinsHere: Bool {
        invite.table?.tableID != nil && invite.table?.tableID == table.tableID
    }

    /// The leave goes over the table's socket, so it waits for the table to be joined:
    /// sent before, the server would never hear it and keep the guest's seat and chips.
    private var canLeave: Bool {
        joinsHere || (table.connected && table.view != nil)
    }

    private func joinLabel(full: Bool) -> String {
        if lobby.busy == .invite { return "Joining…" }
        if !canLeave { return "Joining the table…" }
        if joinsHere { return full ? "Join the line" : "Take a seat" }
        return full ? "Leave and join the line" : "Leave and join"
    }
}
