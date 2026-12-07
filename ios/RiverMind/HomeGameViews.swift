import RiverMindKit
import SwiftUI

/// Live host controls sheet for private home-game tables (P14.1).
/// Lets the host pause/resume dealing between hands, add/swap/remove bots in open or bot
/// seats, and kick seated human players with confirmation.
struct HostControlsSheet: View {
    let lobby: LobbyModel
    let table: TableConnection
    @State private var kickSeat: Int?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            if let view = table.view, HomeGameWords.isPrivateHost(view) {
                let offered = LobbyWords.bots(lobby.config?.bots ?? [], for: view.settings.seatCount)
                let paused = view.paused == true
                let kickName = kickSeat.flatMap { view.seats[safe: $0] ?? nil }?.name ?? "this player"
                Form {
                    Section {
                        HStack {
                            Label(
                                paused ? "Dealing paused" : "Dealing active",
                                systemImage: paused ? "pause.circle.fill" : "play.circle.fill"
                            )
                            .foregroundStyle(paused ? Palette.goldLight.color : Palette.greenLight.color)
                            Spacer()
                            Button(paused ? "Resume" : "Pause") {
                                table.hostPause(!paused)
                            }
                            .buttonStyle(.kit(paused ? .green : .amber, small: true))
                            .disabled(!table.connected)
                            .accessibilityIdentifier("host.pauseToggle")
                        }
                    } header: {
                        Text("Game flow")
                    } footer: {
                        Text("Pausing holds the next deal once the current hand finishes.")
                    }

                    Section {
                        ForEach(0..<view.settings.seatCount, id: \.self) { seatIndex in
                            seatRow(seatIndex: seatIndex, info: view.seats[safe: seatIndex] ?? nil, view: view, offered: offered)
                        }
                    } header: {
                        Text("Seats & bots")
                    } footer: {
                        Text("Add, swap or remove bots mid-session, or remove a seated player cleanly with their chips refunded.")
                    }

                    let rules = HomeGameWords.houseRuleBadges(view.settings)
                    Section("Private table rules") {
                        LabeledContent("Blinds", value: ChipFormat.blinds(
                            small: view.settings.smallBlind, big: view.settings.bigBlind,
                            ante: view.settings.ante, inBB: false))
                        LabeledContent("Action clock", value: "\(Int(view.settings.actionSeconds))s · bank \(Int(view.settings.timeBankSeconds))s")
                        LabeledContent("House rules", value: rules.isEmpty ? "Standard" : rules.joined(separator: ", "))
                    }
                }
                .scrollContentBackground(.hidden)
                .navigationTitle("Host controls")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { dismiss() }
                            .accessibilityIdentifier("host.done")
                    }
                }
                .confirmationDialog(
                    "Remove \(kickName) from this table?",
                    isPresented: Binding(
                        get: { kickSeat != nil },
                        set: { if !$0 { kickSeat = nil } }
                    ),
                    titleVisibility: .visible
                ) {
                    Button("Kick \(kickName)", role: .destructive) {
                        if let seat = kickSeat {
                            table.hostKick(seat: seat)
                        }
                        kickSeat = nil
                    }
                    .accessibilityIdentifier("host.kickConfirm")
                    Button("Cancel", role: .cancel) { kickSeat = nil }
                } message: {
                    Text("Their remaining stack is returned to their play-chip wallet cleanly.")
                }
            } else {
                ContentUnavailableView("Host controls unavailable", systemImage: "person.badge.key")
            }
        }
        .kitPage()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("host.sheet")
    }

    @ViewBuilder
    private func seatRow(seatIndex: Int, info: SeatInfo?, view: TableView, offered: [BotOption]) -> some View {
        HStack(spacing: 8) {
            Text("#\(seatIndex + 1)")
                .font(.caption.monospacedDigit())
                .foregroundStyle(Palette.haze.text)
                .frame(width: 24, alignment: .leading)
            if let info {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) {
                        Text(info.name)
                            .foregroundStyle(Palette.paper.color)
                            .lineLimit(1)
                        if info.host == true {
                            Tag(text: "Host", colour: Palette.gold, ink: Palette.ink)
                        } else if info.kind == .bot {
                            Tag(text: "Bot", colour: Palette.violetDeep, ink: Palette.violetLight)
                        }
                    }
                    Text("\(ConfigResponse.chips(info.stack)) chips")
                        .kitFont(Metrics.textXS)
                        .foregroundStyle(Palette.mist.text)
                }
                Spacer()
                if info.kind == .bot {
                    botPickerMenu(seatIndex: seatIndex, currentBot: info.bot, offered: offered)
                } else if info.seat != view.you.seat {
                    Button("Kick", role: .destructive) {
                        kickSeat = seatIndex
                    }
                    .buttonStyle(.kit(.red, small: true))
                    .disabled(!table.connected)
                    .accessibilityIdentifier("host.kick.\(seatIndex)")
                }
            } else {
                Text("Open seat")
                    .foregroundStyle(Palette.haze.text)
                Spacer()
                botPickerMenu(seatIndex: seatIndex, currentBot: nil, offered: offered)
            }
        }
    }

    private func botPickerMenu(seatIndex: Int, currentBot: String?, offered: [BotOption]) -> some View {
        Menu {
            ForEach(offered) { option in
                Button {
                    table.hostBot(seat: seatIndex, bot: option.kind)
                } label: {
                    if currentBot == option.kind {
                        Label(option.label, systemImage: "checkmark")
                    } else {
                        Text(option.label)
                    }
                }
            }
            if currentBot != nil {
                Divider()
                Button("Remove bot", role: .destructive) {
                    table.hostBot(seat: seatIndex, bot: nil)
                }
            }
        } label: {
            Text(currentBot == nil ? "Add bot" : "Swap bot")
        }
        .buttonStyle(.kit(small: true))
        .disabled(!table.connected)
        .accessibilityIdentifier("host.bot.\(seatIndex)")
    }
}

/// Overlay banner shown at the top of the felt when a private table host pauses dealing (P14.1).
struct PausedByHostBanner: View {
    let isHost: Bool
    let connected: Bool
    let resume: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "pause.circle.fill")
                .foregroundStyle(Palette.goldLight.color)
            Text("Dealing paused by host")
                .font(.system(size: Metrics.textS, weight: .semibold))
                .foregroundStyle(Palette.paper.color)
            if isHost {
                Button("Resume", action: resume)
                    .buttonStyle(.kit(.green, small: true))
                    .disabled(!connected)
                    .accessibilityIdentifier("table.pausedResume")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .kitFrame(.raised)
        .padding(.top, 6)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("table.pausedBanner")
    }
}

/// Opt-in unanimous Run It Twice consent prompt overlaid over the felt during a pre-river all-in (P14.1).
struct RunItTwicePromptCard: View {
    let vote: RunItTwiceVote
    let clockOffset: Double
    let connected: Bool
    let decide: (Bool) -> Void

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.5)) { context in
            let now = context.date.timeIntervalSince1970 - clockOffset
            let left = max(0, Int((Double(vote.deadline) - now).rounded(.up)))
            VStack(spacing: 6) {
                HStack(spacing: 6) {
                    Image(systemName: "rectangle.on.rectangle")
                        .foregroundStyle(Palette.goldLight.color)
                    Text("Run It Twice?")
                        .font(.system(size: Metrics.textS, weight: .bold))
                        .foregroundStyle(Palette.goldLight.color)
                    Text("· \(vote.accepted.count)/\(vote.seats.count) · \(left)s")
                        .font(.system(size: Metrics.textXS, weight: .semibold).monospacedDigit())
                        .foregroundStyle(Palette.mist.text)
                }
                if vote.canVote {
                    HStack(spacing: 8) {
                        Button("Run Twice") { decide(true) }
                            .buttonStyle(.kit(.amber, small: true))
                            .disabled(!connected)
                            .accessibilityIdentifier("table.rit.accept")
                        Button("Run Once") { decide(false) }
                            .buttonStyle(.kit(small: true))
                            .disabled(!connected)
                            .accessibilityIdentifier("table.rit.decline")
                    }
                } else {
                    Text("Waiting for all-in players to decide…")
                        .font(.system(size: Metrics.textXS))
                        .foregroundStyle(Palette.mist.text)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .kitFrame(.glow)
            .padding(.top, 8)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("table.rit.prompt")
        }
    }
}
