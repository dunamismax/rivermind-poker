import RiverMindKit
import SwiftUI

/// The menu for another person's seat (P4.5, P14.2, App Review's guideline 1.2): mute, which hides
/// their reactions; block, which also keeps quick seat from seating the two together; report, for
/// review; View profile & one-tap Add friend (by seat `ref`) for named accounts; and a strictly
/// private ≤500-char note & 6 color-tag editor (Q-4).
struct SeatMenu: View {
    let lobby: LobbyModel
    let model: TableModel
    let table: TableConnection
    let seat: Int
    @State private var reason = ReportReason.abuse
    @State private var noteTag: PlayerNoteTag?
    @State private var noteText = ""
    @State private var loadedRef: String?
    @State private var noteStatus: String?
    @State private var friendStatus: String?
    @State private var friendError: String?
    @State private var addingFriend = false
    @Environment(\.dismiss) private var dismiss
    @Environment(PlayerNotesStore.self) private var notes: PlayerNotesStore?

    var body: some View {
        NavigationStack {
            if let info = table.view?.seats[safe: seat] ?? nil, info.kind == .human {
                let relation = model.relationOf(info.ref)
                let namedAccount = info.ref != nil && PlayerNotesStore.isAccountUsername(info.name)
                Form {
                    Section {
                        HStack(spacing: 10) {
                            ArtView(named: Faces.avatar(info))
                                .frame(width: 32, height: 32)
                                .overlay(alignment: .bottomTrailing) {
                                    if let tag = noteTag {
                                        Circle()
                                            .fill(tag.color.color)
                                            .frame(width: 10, height: 10)
                                            .overlay(Circle().strokeBorder(Palette.ink.color, lineWidth: 1.5))
                                            .offset(x: 2, y: 2)
                                    }
                                }
                            Text(info.name).foregroundStyle(Palette.goldLight.color)
                            if let tag = noteTag {
                                Tag(text: tag.label, colour: tag.deepColor, ink: tag.ink)
                            }
                            if relation != nil {
                                Text(Safety.relationText(relation))
                                    .foregroundStyle(Palette.greenLight.color)
                                    .accessibilityIdentifier("seatMenu.relation")
                            }
                        }
                        if namedAccount, let ref = info.ref {
                            NavigationLink {
                                PlayerProfileView(lobby: lobby, name: info.name)
                            } label: {
                                Label("View profile", systemImage: "person.crop.circle")
                            }
                            .accessibilityIdentifier("seatMenu.viewProfile")

                            Button {
                                Task { await addFriend(ref: ref, name: info.name) }
                            } label: {
                                Label(
                                    addingFriend ? "Adding…" : (friendStatus ?? "Add friend"),
                                    systemImage: friendStatus != nil ? "person.badge.checkmark" : "person.badge.plus"
                                )
                            }
                            .disabled(addingFriend || friendStatus != nil)
                            .accessibilityIdentifier("seatMenu.addFriend")

                            if let friendError {
                                Text(friendError)
                                    .font(.footnote)
                                    .foregroundStyle(Palette.redLight.color)
                                    .accessibilityIdentifier("seatMenu.friendError")
                            }
                        }
                        HStack(spacing: 10) {
                            Button(relation == .mute ? "Unmute" : "Mute") {
                                Task { await model.toggle(.mute, seat: seat) }
                            }
                            .buttonStyle(.kit(chosen: relation == .mute, small: true))
                            .accessibilityIdentifier("seatMenu.mute")
                            Button(relation == .block ? "Unblock" : "Block") {
                                Task { await model.toggle(.block, seat: seat) }
                            }
                            .buttonStyle(.kit(.red, chosen: relation == .block, small: true))
                            .accessibilityIdentifier("seatMenu.block")
                        }
                        .disabled(model.busy)
                    } footer: {
                        Text("Muting hides their reactions. Blocking also keeps quick seat from seating you together.")
                    }
                    Section {
                        Picker("Reason", selection: $reason) {
                            ForEach(Safety.reportReasons, id: \.reason) { Text($0.text).tag($0.reason) }
                        }
                        .accessibilityIdentifier("seatMenu.reason")
                        Button("Report") { Task { await model.report(seat: seat, reason: reason) } }
                            .buttonStyle(.kit(.amber, small: true))
                            .disabled(model.busy)
                            .accessibilityIdentifier("seatMenu.report")
                        if let reported = model.reported {
                            Text(reported)
                                .foregroundStyle(Palette.greenLight.color)
                                .accessibilityIdentifier("seatMenu.reported")
                        }
                    } header: {
                        Text("Report")
                    } footer: {
                        if reason == .voice { Text(Safety.voiceReportNote) }
                    }
                    if let ref = info.ref, notes != nil {
                        privateNoteSection(ref: ref, name: info.name)
                    }
                }
                .scrollContentBackground(.hidden)
                .navigationTitle("Player")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Close") { dismiss() }.accessibilityIdentifier("seatMenu.close")
                    }
                }
                .task(id: info.ref) {
                    loadNote(for: info.ref)
                }
            } else {
                ContentUnavailableView("They left the seat", systemImage: "person.slash")
            }
        }
        .kitPage()
        .accessibilityIdentifier("seatMenu")
    }

    @ViewBuilder
    private func privateNoteSection(ref: String, name: String) -> some View {
        let count = PlayerNotesStore.noteLength(noteText)
        let hasSaved = notes?.note(forRef: ref) != nil
        Section {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 88), spacing: 6)], spacing: 6) {
                ForEach(PlayerNoteTag.allCases) { tag in
                    let selected = noteTag == tag
                    Button {
                        noteTag = selected ? nil : tag
                        noteStatus = nil
                    } label: {
                        HStack(spacing: 5) {
                            Circle()
                                .fill(tag.color.color)
                                .frame(width: 8, height: 8)
                            Text(tag.label)
                                .font(.system(size: Metrics.textXS, weight: .semibold))
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 6)
                        .padding(.horizontal, 6)
                        .background(
                            selected ? tag.deepColor.color : Palette.ink.color.opacity(0.6),
                            in: .rect(cornerRadius: Metrics.radiusS))
                        .overlay(
                            RoundedRectangle(cornerRadius: Metrics.radiusS)
                                .strokeBorder(
                                    selected ? tag.color.color : Palette.dusk.color.opacity(0.45),
                                    lineWidth: selected ? 1.5 : 1))
                        .foregroundStyle(selected ? tag.ink.color : Palette.paper.color)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(tag.label), \(tag.detail)")
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityIdentifier("seatMenu.tag.\(tag.rawValue)")
                }
            }
            .padding(.vertical, 2)

            VStack(alignment: .leading, spacing: 4) {
                TextField("Private note (optional)", text: $noteText, axis: .vertical)
                    .lineLimit(3...6)
                    .onChange(of: noteText) { _, next in
                        let clamped = PlayerNotesStore.clampNote(next)
                        if clamped != next { noteText = clamped }
                        noteStatus = nil
                    }
                    .accessibilityIdentifier("seatMenu.note")
                HStack {
                    Text("\(count)/\(PlayerNotesStore.maxNoteLength)")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(count >= PlayerNotesStore.maxNoteLength ? Palette.amber.color : Palette.haze.text)
                    Spacer()
                }
            }

            HStack(spacing: 10) {
                Button(notes?.busy == true ? "Saving…" : "Save note") {
                    Task { await saveNote(ref: ref, name: name) }
                }
                .buttonStyle(.kit(.gold, small: true))
                .disabled(notes?.busy == true)
                .accessibilityIdentifier("seatMenu.saveNote")

                if hasSaved || noteTag != nil || !noteText.isEmpty {
                    Button("Clear") {
                        Task { await clearNote(ref: ref) }
                    }
                    .buttonStyle(.kit(.slate, small: true))
                    .disabled(notes?.busy == true)
                    .accessibilityIdentifier("seatMenu.clearNote")
                }
            }

            if let noteStatus {
                Text(noteStatus)
                    .font(.footnote)
                    .foregroundStyle(Palette.greenLight.color)
                    .accessibilityIdentifier("seatMenu.noteStatus")
            }
            if let error = notes?.error {
                Text(error)
                    .font(.footnote)
                    .foregroundStyle(Palette.redLight.color)
            }
        } header: {
            Text("Private note & tag")
        } footer: {
            Text("Only visible to you. Syncs to your account when signed in, or stays on this iPhone as a guest.")
        }
    }

    private func loadNote(for ref: String?) {
        guard let ref, loadedRef != ref else { return }
        loadedRef = ref
        let existing = notes?.note(forRef: ref)
        noteTag = existing?.tag
        noteText = existing?.note ?? ""
        noteStatus = nil
        friendStatus = nil
        friendError = nil
    }

    private func saveNote(ref: String, name: String) async {
        guard let notes else { return }
        if await notes.save(ref: ref, name: name, tag: noteTag, note: noteText) {
            noteStatus = (noteTag == nil && noteText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                ? "Note cleared."
                : "Saved privately."
        }
    }

    private func clearNote(ref: String) async {
        guard let notes else { return }
        noteTag = nil
        noteText = ""
        if await notes.delete(ref: ref) {
            noteStatus = "Note cleared."
        }
    }

    private func addFriend(ref: String, name: String) async {
        addingFriend = true
        friendError = nil
        defer { addingFriend = false }
        do {
            let list = try await lobby.client.askFriend(ref: ref)
            notes?.remember(friends: list.friends)
            let normalized = PlayerNotesStore.normalizeRef(ref)
            if let entry = list.friends.first(where: { PlayerNotesStore.normalizeRef($0.ref) == normalized }) {
                switch entry.status {
                case .friends: friendStatus = "Friends with \(name)"
                case .outgoing: friendStatus = "Request sent"
                default: friendStatus = "Request sent"
                }
            } else {
                friendStatus = "Request sent"
            }
        } catch {
            friendError = error.localizedDescription
        }
    }
}

/// The hand log: the table's events, newest first, each naming who sat there then.
struct HandLogSheet: View {
    let model: TableModel
    let table: TableConnection
    /// The settings, at the table (P5D.13): the bar has no room for them on a small phone.
    let openSettings: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if let view = table.view {
                    let lines = TableFeelDisplay.richLogLines(model.runout.active ? Runout.log(table.log) : table.log, view)
                    List {
                        Section {
                            if lines.isEmpty {
                                Text("Nothing yet")
                                    .kitFont(Metrics.textS)
                                    .foregroundStyle(Palette.mist.text)
                            }
                            ForEach(Array(lines.enumerated()), id: \.element.seq) { index, line in
                                Text(line.text)
                                    .kitFont(Metrics.textS)
                                    .foregroundStyle(index == 0 ? Palette.paper.color : Palette.mist.text)
                            }
                        } footer: {
                            Text("Play chips only: they can never be bought, sold or cashed out.")
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.haze.text)
                        }
                        .listRowBackground(Palette.deepSlate.color)
                    }
                    .scrollContentBackground(.hidden)
                    .accessibilityIdentifier("table.log")
                }
            }
            .navigationTitle("Hand log")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                // “Review last hand” is in the log's heading, as on the site (P6.1).
                if let view = table.view, TableWords.me(view) != nil {
                    ToolbarItem(placement: .topBarLeading) {
                        // “Review”, not the site's “Review last hand”: beside the gear and
                        // Close, the whole phrase left the title “Hand…” on a phone 402 points
                        // wide. VoiceOver still hears it all.
                        Button("Review") {
                            let settled = view.hand.flatMap { hand in
                                hand.result != nil && TableWords.dealtIn(view) ? hand.handNo : nil
                            }
                            dismiss()
                            Task { await model.openReview(handNo: settled) }
                        }
                        .disabled(!TableWords.reviewable(view) || model.review.loading)
                        .accessibilityLabel("Review last hand")
                        .accessibilityIdentifier("table.reviewLast")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button(action: openSettings) {
                        Label("Settings", systemImage: "gearshape")
                    }
                    .accessibilityIdentifier("table.settings")
                }
                ToolbarItem(placement: .confirmationAction) { Button("Close") { dismiss() } }
            }
        }
        .kitPage()
    }
}

/// Adding chips to the stack and configuring automatic between-hand cash-table top-up (P13.3).
struct RebuySheet: View {
    let table: TableConnection
    @State private var amount = 0
    @State private var autoMode = AutoRebuyMode.off
    @State private var autoTarget = 0
    @State private var autoThreshold = 0
    @State private var savedAutoNotice: String?
    @Environment(\.dismiss) private var dismiss
    @Environment(Preferences.self) private var preferences

    var body: some View {
        let view = table.view
        let room = view.map(TableWords.rebuyRoom) ?? 0
        let settings = view?.settings
        let bb = max(1, settings?.bigBlind ?? 100)
        let minBuy = settings?.minBuyIn ?? (bb * 40)
        let maxBuy = settings?.maxBuyIn ?? (bb * 100)
        let step = max(bb, bb * 5)
        NavigationStack {
            Form {
                Section {
                    if room > 0 {
                        Text("Add up to \(ConfigResponse.chips(room)) play chips from your wallet.")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.mist.text)
                        HStack(spacing: 10) {
                            TextField("Amount", value: $amount, format: .number.grouping(.never))
                                .keyboardType(.numberPad)
                                .multilineTextAlignment(.trailing)
                                .textFieldStyle(KitFieldStyle())
                                .frame(width: 130)
                                .accessibilityLabel("Rebuy amount")
                                .accessibilityIdentifier("rebuy.amount")
                            Spacer()
                            Button("Rebuy") {
                                if table.rebuy(min(max(1, amount), room)) { dismiss() }
                            }
                            .buttonStyle(.kit(.amber, small: true))
                            .disabled(amount <= 0 || !table.connected)
                            .accessibilityIdentifier("rebuy.confirm")
                        }
                    } else {
                        Text("Your stack is already at the table maximum (\(ConfigResponse.chips(maxBuy)) chips).")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.mist.text)
                    }
                } header: {
                    Text("Manual rebuy")
                }

                if let view, HomeGameWords.isCashTable(view) {
                    Section {
                        Picker("Auto-top-up", selection: $autoMode) {
                            Text("Off").tag(AutoRebuyMode.off)
                            Text("Below").tag(AutoRebuyMode.belowThreshold)
                            Text("Full stack").tag(AutoRebuyMode.fullStack)
                        }
                        .pickerStyle(.segmented)
                        .accessibilityIdentifier("rebuy.autoMode")

                        if autoMode == .belowThreshold {
                            Stepper(
                                "When below \(ChipFormat.amount(autoThreshold, bigBlind: bb, inBB: preferences.displayInBB))",
                                value: $autoThreshold,
                                in: minBuy...maxBuy,
                                step: step
                            )
                            .accessibilityIdentifier("rebuy.autoThreshold")
                        }
                        if autoMode == .belowThreshold || autoMode == .fullStack {
                            let targetFloor = autoMode == .belowThreshold ? max(minBuy, autoThreshold) : minBuy
                            Stepper(
                                "Top up to \(ChipFormat.amount(max(targetFloor, autoTarget), bigBlind: bb, inBB: preferences.displayInBB))",
                                value: Binding(
                                    get: { max(targetFloor, min(maxBuy, autoTarget)) },
                                    set: { autoTarget = max(targetFloor, min(maxBuy, $0)) }
                                ),
                                in: targetFloor...maxBuy,
                                step: step
                            )
                            .accessibilityIdentifier("rebuy.autoTarget")
                        }

                        Button("Save auto-top-up") {
                            let targetVal: Int? = autoMode == .off ? nil : max(minBuy, min(maxBuy, autoTarget))
                            let threshVal: Int? = autoMode == .belowThreshold ? max(minBuy, min(maxBuy, autoThreshold)) : nil
                            if table.setAutoRebuy(mode: autoMode, target: targetVal, threshold: threshVal) {
                                savedAutoNotice = autoMode == .off
                                    ? "Auto-top-up turned off."
                                    : "Auto-top-up saved (\(HomeGameWords.autoRebuyTitle(autoMode)))."
                            }
                        }
                        .buttonStyle(.kit(.gold, wide: true))
                        .disabled(!table.connected)
                        .accessibilityIdentifier("rebuy.autoSave")

                        if let savedAutoNotice {
                            Text(savedAutoNotice)
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.greenLight.color)
                                .accessibilityIdentifier("rebuy.autoStatus")
                        }
                    } header: {
                        Text("Auto-top-up (cash)")
                    } footer: {
                        Text("Automatically tops up between hands from your play-chip wallet. Never spends more than your wallet balance.")
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .navigationTitle(room > 0 ? "Rebuy & Auto-top-up" : "Auto-top-up")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
            }
            .onAppear {
                amount = max(0, room)
                let cfg = table.view?.you.autoRebuy
                autoMode = cfg?.mode ?? .off
                autoTarget = max(minBuy, min(maxBuy, cfg?.target ?? maxBuy))
                autoThreshold = max(minBuy, min(maxBuy, cfg?.threshold ?? minBuy))
                savedAutoNotice = nil
            }
        }
        .kitPage()
    }
}
