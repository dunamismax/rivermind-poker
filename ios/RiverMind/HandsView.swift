import RiverMindKit
import SafariServices
import SwiftUI
import UniformTypeIdentifiers

/// “Your hands” (the site's `/hands`, P5D.8, upgraded to Hand History Studio in P15.1):
/// filtered, searchable, bookmarked list of every hand the guest was dealt into, newest
/// first, with personal exports (PokerStars, PHH, JSON) and upgraded Replay.
struct HandsView: View {
    let lobby: LobbyModel
    let table: TableConnection
    @State private var model: HandsModel
    @State private var showingFilters = false
    @State private var showingImport = false
    @Environment(Preferences.self) private var preferences

    init(lobby: LobbyModel, table: TableConnection) {
        self.lobby = lobby
        self.table = table
        _model = State(initialValue: HandsModel(client: lobby.client))
    }

    var body: some View {
        List {
            Section {
                Text("Every hand you were dealt into, newest first. Open one to step through it: your cards, the board, every action and the hands shown at showdown. Folded and mucked hands stay hidden.")
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.mist.text)
                filterBar
            }
            if let stats = model.stats {
                StatsSection(stats: stats)
            }
            if let error = model.error {
                Section {
                    Label(error, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("hands.error")
                }
            }
            Section {
                if model.loaded && model.items.isEmpty && model.error == nil {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(
                            model.filters.isEmpty
                                ? "No hands yet. Sit down at a table and they will appear here."
                                : "No hands match the active filters."
                        )
                        .foregroundStyle(Palette.mist.text)
                        if !model.filters.isEmpty {
                            Button("Clear filters") {
                                Task { await model.clearFilters() }
                            }
                            .buttonStyle(.kit(small: true))
                            .accessibilityIdentifier("hands.emptyClear")
                        }
                    }
                    .accessibilityIdentifier("hands.empty")
                }
                ForEach(model.items) { item in
                    NavigationLink {
                        HandDetailView(lobby: lobby, table: table, model: model, handID: item.handID)
                    } label: {
                        HandRow(item: item, displayInBB: preferences.displayInBB)
                    }
                    .accessibilityIdentifier("hands.row.\(item.handNo)")
                }
                if model.more {
                    Button("Older hands") { Task { await model.load(older: true) } }
                        .disabled(model.loading)
                        .accessibilityIdentifier("hands.more")
                }
                if model.loading && model.items.isEmpty {
                    ProgressView("Loading hands…")
                }
            }
        }
        .scrollContentBackground(.hidden)
        .navigationTitle("Your hands")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button {
                    showingImport = true
                } label: {
                    Label("Paste hand", systemImage: "doc.on.clipboard")
                }
                .accessibilityIdentifier("hands.import.open")

                Button {
                    showingFilters = true
                } label: {
                    let count = model.filters.activeCount
                    Label(
                        count > 0 ? "Filters (\(count))" : "Filters",
                        systemImage: count > 0 ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle"
                    )
                }
                .accessibilityIdentifier("hands.filters.open")
            }
        }
        .sheet(isPresented: $showingFilters) {
            HandFiltersSheet(initial: model.filters) { next in
                Task { await model.applyFilters(next) }
            }
        }
        .sheet(isPresented: $showingImport) {
            ImportHandSheet(client: lobby.client)
        }
        .refreshable { await model.load() }
        .task { if !model.loaded { await model.load() } }
        .kitPage()
        .accessibilityIdentifier("hands")
    }

    private var filterBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                let count = model.filters.activeCount
                Button {
                    showingFilters = true
                } label: {
                    Label(
                        count > 0 ? "Filters (\(count))" : "Filters",
                        systemImage: "slider.horizontal.3"
                    )
                }
                .buttonStyle(.kit(chosen: count > 0, small: true))
                .accessibilityIdentifier("hands.filters.pill")

                let bookmarkedOnly = model.filters.bookmarked == true
                Button {
                    var next = model.filters
                    next.bookmarked = bookmarkedOnly ? nil : true
                    Task { await model.applyFilters(next) }
                } label: {
                    Label("Bookmarked", systemImage: bookmarkedOnly ? "bookmark.fill" : "bookmark")
                }
                .buttonStyle(.kit(chosen: bookmarkedOnly, small: true))
                .accessibilityIdentifier("hands.filter.bookmarked")

                Button {
                    showingImport = true
                } label: {
                    Label("Paste hand", systemImage: "doc.on.clipboard")
                }
                .buttonStyle(.kit(.slate, small: true))
                .accessibilityIdentifier("hands.import.pill")

                if count > 0 {
                    Button("Clear") {
                        Task { await model.clearFilters() }
                    }
                    .buttonStyle(.kit(.slate, small: true))
                    .accessibilityIdentifier("hands.filters.clear")
                }
            }
            .padding(.vertical, 2)
        }
    }
}

/// Filter sheet for `GET /api/hands` (P15.1): format, stakes, seats, result, showdown,
/// position, opponent, bookmarked status, and tag.
struct HandFiltersSheet: View {
    @State private var draft: HandStudioFilters
    let apply: (HandStudioFilters) -> Void
    @Environment(\.dismiss) private var dismiss

    init(initial: HandStudioFilters, apply: @escaping (HandStudioFilters) -> Void) {
        _draft = State(initialValue: initial)
        self.apply = apply
    }

    var body: some View {
        NavigationStack {
            Form {
                Section("Format & Result") {
                    Picker("Format", selection: $draft.kind) {
                        Text("All").tag(Optional<HandFormatKind>.none)
                        ForEach(HandFormatKind.allCases, id: \.self) { kind in
                            Text(kind.title).tag(Optional(kind))
                        }
                    }
                    .accessibilityIdentifier("hands.filter.kind")

                    Picker("Result", selection: $draft.result) {
                        Text("All").tag(Optional<HandResultFilter>.none)
                        ForEach(HandResultFilter.allCases, id: \.self) { res in
                            Text(res.title).tag(Optional(res))
                        }
                    }
                    .accessibilityIdentifier("hands.filter.result")

                    Picker("Showdown", selection: $draft.showdown) {
                        Text("Any").tag(Optional<Bool>.none)
                        Text("Reached showdown").tag(Optional(true))
                        Text("No showdown").tag(Optional(false))
                    }
                    .accessibilityIdentifier("hands.filter.showdown")
                }

                Section("Table & Position") {
                    TextField("Stakes (e.g. 50/100 or 100)", text: $draft.stakes)
                        .keyboardType(.numbersAndPunctuation)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("hands.filter.stakes")

                    Picker("Seats", selection: $draft.seats) {
                        Text("Any").tag(Optional<Int>.none)
                        ForEach(2...9, id: \.self) { n in
                            Text("\(n) seats").tag(Optional(n))
                        }
                    }
                    .accessibilityIdentifier("hands.filter.seats")

                    Picker("Position", selection: $draft.position) {
                        Text("Any").tag(Optional<HandPositionFilter>.none)
                        ForEach(HandPositionFilter.allCases, id: \.self) { pos in
                            Text(pos.rawValue).tag(Optional(pos))
                        }
                    }
                    .accessibilityIdentifier("hands.filter.position")

                    TextField("Opponent name", text: $draft.opponent)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("hands.filter.opponent")
                }

                Section("Bookmarks & Tags") {
                    Picker("Bookmarked", selection: $draft.bookmarked) {
                        Text("Any").tag(Optional<Bool>.none)
                        Text("Bookmarked only").tag(Optional(true))
                        Text("Not bookmarked").tag(Optional(false))
                    }
                    .accessibilityIdentifier("hands.filter.bookmarkedPicker")

                    TextField("Tag (e.g. Bluff, Review)", text: $draft.tag)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("hands.filter.tag")

                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(HandStudio.presetTags, id: \.self) { preset in
                                let active = draft.tag.caseInsensitiveCompare(preset) == .orderedSame
                                Button(preset) {
                                    draft.tag = active ? "" : preset
                                }
                                .buttonStyle(.kit(chosen: active, small: true))
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .navigationTitle("Filter hands")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .topBarLeading) {
                    if !draft.isEmpty {
                        Button("Reset") {
                            draft = HandStudioFilters()
                        }
                        .accessibilityIdentifier("hands.filter.reset")
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Apply") {
                        apply(draft)
                        dismiss()
                    }
                    .accessibilityIdentifier("hands.filter.apply")
                }
            }
            .kitPage()
        }
    }
}

/// The guest's stats (P6.2), as the site's panel on `/hands` has them: the five figures from
/// hands at wallet tables, and the note that practice hands do not count.
struct StatsSection: View {
    let stats: StatsResponse

    private let columns = [GridItem(.adaptive(minimum: 96), spacing: 8)]

    var body: some View {
        Section {
            if stats.hands == 0 {
                Text(StatsWords.none)
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.mist.text)
                    .accessibilityIdentifier("hands.stats.none")
            } else {
                LazyVGrid(columns: columns, spacing: 8) {
                    ForEach(StatsWords.lines(stats), id: \.key) { line in
                        VStack(spacing: 4) {
                            Text(line.label)
                                .kitFont(Metrics.textS)
                                .foregroundStyle(Palette.paperShade.text)
                            Text(line.value)
                                .kitFont(Metrics.textL)
                                .foregroundStyle(Palette.paper.color)
                                .lineLimit(1)
                                .minimumScaleFactor(0.6)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 10)
                        .padding(.horizontal, 6)
                        .kitFrame(.inset)
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel("\(line.label), \(line.value)")
                        .accessibilityHint(line.about)
                        .accessibilityIdentifier("hands.stat.\(line.key.rawValue)")
                    }
                }
                .padding(.vertical, 4)
            }
        } header: {
            Text(StatsWords.title)
        } footer: {
            Text(StatsWords.footer(stats))
        }
        .accessibilityIdentifier("hands.stats")
    }
}

/// A listed hand: where and when, bookmark/tags, the guest's cards and what they won or lost.
struct HandRow: View {
    let item: HandStudioSummary
    var displayInBB = false

    private var hand: HandSummary { item.summary }

    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 5) {
                    if item.bookmark != nil {
                        Image(systemName: "bookmark.fill")
                            .font(.system(size: Metrics.textXS))
                            .foregroundStyle(Palette.gold.color)
                            .accessibilityLabel("Bookmarked")
                    }
                    Text(HandWords.title(hand))
                        .foregroundStyle(Palette.paper.color)
                        .lineLimit(2)
                }
                HStack(spacing: 6) {
                    if item.practice { Tag(text: "Practice", colour: Palette.gold, ink: Palette.ink) }
                    if item.tournament { Tag(text: "Tournament", colour: Palette.blueDeep, ink: Palette.blueLight) }
                    Text(HandWords.when(hand.at))
                        .foregroundStyle(Palette.paperShade.text)
                }
                .kitFont(Metrics.textS)
                if let bookmark = item.bookmark, !bookmark.tags.isEmpty {
                    HStack(spacing: 4) {
                        ForEach(Array(bookmark.tags.prefix(3)), id: \.self) { tag in
                            Tag(text: tag, colour: Palette.slate, ink: Palette.goldLight)
                        }
                        if bookmark.tags.count > 3 {
                            Text("+\(bookmark.tags.count - 3)")
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.paperShade.text)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: -CardView.width * 0.36 * 0.5) {
                ForEach(Array(hand.cards.enumerated()), id: \.offset) { CardView($0.element, k: 0.36) }
            }
            .accessibilityHidden(true)
            Text(ChipFormat.signed(hand.net, bigBlind: hand.bigBlind, inBB: displayInBB))
                .foregroundStyle(HandTone.colour(hand.net))
                .frame(minWidth: 60, alignment: .trailing)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Transferable wrapper for native iOS `ShareLink` personal hand exports (P15.1, D-37).
struct PersonalHandExportItem: Transferable, Sendable {
    let filename: String
    let content: String

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .plainText) { item in
            Data(item.content.utf8)
        }
        .suggestedFileName { $0.filename }
    }
}

/// One hand: the upgraded replayer, private study bookmark, personal exports (`ShareLink` + Copy),
/// written history, and for a practice hand a way back to play.
struct HandDetailView: View {
    let lobby: LobbyModel
    let table: TableConnection
    let model: HandsModel
    let handID: String

    @State private var showingBookmarkEditor = false
    @State private var showingExportSheet = false
    @State private var defaultExport: HandExportFile?
    @State private var copyStatus: String?
    @State private var exportError: String?

    var body: some View {
        scrollContent
            .navigationTitle(navigationTitleText)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbarItems }
            .sheet(isPresented: $showingBookmarkEditor) { bookmarkSheet }
            .sheet(isPresented: $showingExportSheet) { exportSheet }
            .task(id: handID) { await loadHand() }
            .kitPage()
            .accessibilityIdentifier("hand.detail")
    }

    private var scrollContent: some View {
        ScrollView(.vertical, showsIndicators: true) {
            if let detail = model.open, detail.hand.handID == handID {
                detailContent(detail)
            } else if let error = model.error {
                Label(error, systemImage: "exclamationmark.triangle")
                    .foregroundStyle(Palette.redLight.color)
                    .padding()
            } else {
                ProgressView().padding(40)
            }
        }
    }

    private var bookmarkSheet: some View {
        var deleteAction: (() async throws -> Void)?
        if model.openBookmark != nil {
            deleteAction = { try await model.deleteBookmark(handID: handID) }
        }
        return BookmarkEditorSheet(
            initial: model.openBookmark,
            onSave: { tags, note in
                _ = try await model.saveBookmark(handID: handID, tags: tags, note: note)
            },
            onDelete: deleteAction
        )
    }

    private var exportSheet: some View {
        HandExportSheet(model: model, handID: handID, initialFile: defaultExport)
    }

    private func loadHand() async {
        await model.show(handID)
        defaultExport = try? await model.exportHand(handID, format: .pokerstars)
    }

    private var navigationTitleText: String {
        if let item = model.items.first(where: { $0.handID == handID }) {
            return "Hand #\(item.handNo)"
        }
        if let open = model.open, open.hand.handID == handID {
            return "Hand #\(open.hand.handNo)"
        }
        return "Hand"
    }

    @ViewBuilder private func detailContent(_ detail: HandDetail) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(HandWords.meta(detail.hand))
                .kitFont(Metrics.textS)
                .foregroundStyle(Palette.paperShade.text)
                .accessibilityIdentifier("hand.meta")

            if let copyStatus {
                Label(copyStatus, systemImage: "checkmark.circle.fill")
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.greenLight.color)
                    .accessibilityIdentifier("hand.copyStatus")
            }
            if let exportError {
                Label(exportError, systemImage: "exclamationmark.triangle")
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.redLight.color)
            }

            bookmarkCard
            replaySection(detail)

            if detail.hand.practice == true {
                Button {
                    Task { await lobby.startPractice(on: table) }
                } label: {
                    Text(lobby.busy == .practice(bot: nil) ? "Dealing…" : "Practice again")
                }
                .buttonStyle(.kit(.amber, wide: true))
                .disabled(lobby.busy != nil)
                .accessibilityIdentifier("hand.practiceAgain")
            }

            historySection(detail)
        }
        .padding()
    }

    @ViewBuilder private func replaySection(_ detail: HandDetail) -> some View {
        let seatCount = detail.seats.count
        let lifelikeAvailable = lobby.config?.bots.contains(where: {
            $0.kind == "lifelike" && $0.plays(seats: seatCount)
        }) == true
        let replayHandID = detail.hand.handID
        HandReplayView(
            detail: detail,
            roomy: true,
            client: lobby.client,
            lifelikeAvailable: lifelikeAvailable
        ) { actionIndex, bot in
            await lobby.startPracticeSetupExtended(
                PracticeSetupExtendedRequest(
                    kind: .replay, bot: bot, handID: replayHandID, actionIndex: actionIndex),
                on: table)
        }
        .padding(12)
        .kitFrame(.inset)
    }

    @ViewBuilder private func historySection(_ detail: HandDetail) -> some View {
        Text("Hand history")
            .kitFont(Metrics.textM)
            .foregroundStyle(Palette.goldLight.color)
        Text(detail.text)
            .kitFont(Metrics.textS, design: .monospaced)
            .foregroundStyle(Palette.paper.color)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .kitFrame(.inset)
            .accessibilityIdentifier("hand.history")
    }

    @ToolbarContentBuilder private var toolbarItems: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarTrailing) {
            Button {
                showingBookmarkEditor = true
            } label: {
                Image(systemName: model.openBookmark != nil ? "bookmark.fill" : "bookmark")
            }
            .accessibilityLabel(model.openBookmark != nil ? "Edit bookmark" : "Bookmark hand")
            .accessibilityIdentifier("hand.bookmarkButton")

            Menu {
                ForEach(HandExportFormat.allCases, id: \.self) { format in
                    Button("Copy \(format.label)") {
                        Task { await copyExport(format: format) }
                    }
                    .accessibilityIdentifier("hand.copy.\(format.rawValue)")
                }
            } label: {
                Image(systemName: "doc.on.doc")
            }
            .accessibilityLabel("Copy hand export")
            .accessibilityIdentifier("hand.copyMenu")

            if let exported = defaultExport {
                ShareLink(
                    item: PersonalHandExportItem(filename: exported.filename, content: exported.content),
                    preview: SharePreview(exported.filename)
                ) {
                    Image(systemName: "square.and.arrow.up")
                }
                .accessibilityLabel("Share personal export")
                .accessibilityIdentifier("hand.shareLink")
            } else {
                Button {
                    showingExportSheet = true
                } label: {
                    Image(systemName: "square.and.arrow.up")
                }
                .accessibilityLabel("Export hand")
                .accessibilityIdentifier("hand.exportButton")
            }

            Button {
                showingExportSheet = true
            } label: {
                Image(systemName: "ellipsis.circle")
            }
            .accessibilityLabel("Export formats")
            .accessibilityIdentifier("hand.exportFormats")
        }
    }

    @ViewBuilder private var bookmarkCard: some View {
        if let bookmark = model.openBookmark {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Label("Private study bookmark", systemImage: "bookmark.fill")
                        .kitFont(Metrics.textS)
                        .foregroundStyle(Palette.goldLight.color)
                    Spacer()
                    Button("Edit") { showingBookmarkEditor = true }
                        .buttonStyle(.kit(small: true))
                        .accessibilityIdentifier("hand.bookmarkEdit")
                }
                if !bookmark.tags.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(bookmark.tags, id: \.self) { tag in
                                Tag(text: tag, colour: Palette.slate, ink: Palette.goldLight)
                            }
                        }
                    }
                }
                if !bookmark.note.isEmpty {
                    Text(bookmark.note)
                        .kitFont(Metrics.textS)
                        .foregroundStyle(Palette.paper.color)
                        .accessibilityIdentifier("hand.bookmarkNote")
                }
            }
            .padding(10)
            .kitFrame(.inset)
            .accessibilityIdentifier("hand.bookmarkCard")
        }
    }

    private func copyExport(format: HandExportFormat) async {
        exportError = nil
        do {
            let file = try await model.exportHand(handID, format: format)
            UIPasteboard.general.string = file.content
            copyStatus = "Copied \(format.shortLabel) export"
            try? await Task.sleep(for: .seconds(3))
            if copyStatus == "Copied \(format.shortLabel) export" { copyStatus = nil }
        } catch {
            exportError = error.localizedDescription
        }
    }
}

/// Private study bookmark editor (tags + ≤500-char study note, P15.1).
struct BookmarkEditorSheet: View {
    @State private var tags: [String]
    @State private var customTag = ""
    @State private var note: String
    @State private var saving = false
    @State private var error: String?
    let onSave: ([String], String) async throws -> Void
    let onDelete: (() async throws -> Void)?
    @Environment(\.dismiss) private var dismiss

    init(
        initial: HandBookmark?,
        onSave: @escaping ([String], String) async throws -> Void,
        onDelete: (() async throws -> Void)?
    ) {
        _tags = State(initialValue: initial?.tags ?? [])
        _note = State(initialValue: initial?.note ?? "")
        self.onSave = onSave
        self.onDelete = onDelete
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 6)], spacing: 6) {
                        ForEach(HandStudio.presetTags, id: \.self) { preset in
                            let selected = tags.contains { $0.caseInsensitiveCompare(preset) == .orderedSame }
                            Button(preset) {
                                tags = HandStudio.toggleTag(tags, preset)
                            }
                            .buttonStyle(.kit(chosen: selected, small: true, wide: true))
                            .accessibilityIdentifier("bookmark.tag.\(preset)")
                        }
                    }
                    .padding(.vertical, 4)
                    HStack {
                        TextField("Custom tag", text: $customTag)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("bookmark.customTag")
                        Button("Add") {
                            let next = HandStudio.toggleTag(tags, customTag)
                            if next != tags {
                                tags = next
                                customTag = ""
                            }
                        }
                        .disabled(customTag.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || tags.count >= HandStudio.maxTags)
                        .accessibilityIdentifier("bookmark.addTag")
                    }
                    if !tags.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                ForEach(tags, id: \.self) { tag in
                                    Button {
                                        tags = HandStudio.toggleTag(tags, tag)
                                    } label: {
                                        Label(tag, systemImage: "xmark.circle.fill")
                                    }
                                    .buttonStyle(.kit(.slate, small: true))
                                }
                            }
                        }
                    }
                } header: {
                    Text("Tags (\(tags.count)/\(HandStudio.maxTags))")
                }

                Section {
                    TextEditor(text: $note)
                        .frame(minHeight: 110)
                        .onChange(of: note) { _, value in
                            if value.count > HandStudio.maxNoteLength {
                                note = String(value.prefix(HandStudio.maxNoteLength))
                            }
                        }
                        .accessibilityIdentifier("bookmark.note")
                } header: {
                    Text("Private study note")
                } footer: {
                    Text("\(note.count)/\(HandStudio.maxNoteLength) characters. Visible only to you.")
                }

                if let error {
                    Section {
                        Text(error).foregroundStyle(Palette.redLight.color)
                    }
                }

                if let onDelete {
                    Section {
                        Button("Remove bookmark", role: .destructive) {
                            Task {
                                saving = true
                                defer { saving = false }
                                do {
                                    try await onDelete()
                                    dismiss()
                                } catch {
                                    self.error = error.localizedDescription
                                }
                            }
                        }
                        .disabled(saving)
                        .accessibilityIdentifier("bookmark.delete")
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .navigationTitle("Study bookmark")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(saving ? "Saving…" : "Save") {
                        Task {
                            saving = true
                            defer { saving = false }
                            do {
                                try await onSave(tags, note)
                                dismiss()
                            } catch {
                                self.error = error.localizedDescription
                            }
                        }
                    }
                    .disabled(saving)
                    .accessibilityIdentifier("bookmark.save")
                }
            }
            .kitPage()
        }
    }
}

/// Personal export sheet with format picker (PokerStars, PHH, JSON), native `ShareLink`,
/// and one-tap Copy (strictly personal exports, never public URLs per D-37).
struct HandExportSheet: View {
    let model: HandsModel
    let handID: String
    @State private var format: HandExportFormat = .pokerstars
    @State private var file: HandExportFile?
    @State private var loading = false
    @State private var error: String?
    @State private var copied = false
    @Environment(\.dismiss) private var dismiss

    init(model: HandsModel, handID: String, initialFile: HandExportFile?) {
        self.model = model
        self.handID = handID
        _file = State(initialValue: initialFile)
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 12) {
                Picker("Format", selection: $format) {
                    ForEach(HandExportFormat.allCases, id: \.self) { fmt in
                        Text(fmt.shortLabel).tag(fmt)
                    }
                }
                .pickerStyle(.segmented)
                .accessibilityIdentifier("hand.export.format")

                if let file {
                    HStack(spacing: 8) {
                        ShareLink(
                            item: PersonalHandExportItem(filename: file.filename, content: file.content),
                            preview: SharePreview(file.filename)
                        ) {
                            Label("Share \(file.format.shortLabel)", systemImage: "square.and.arrow.up")
                        }
                        .buttonStyle(.kit(.amber, wide: true))
                        .accessibilityIdentifier("hand.export.share")

                        Button(copied ? "Copied" : "Copy") {
                            UIPasteboard.general.string = file.content
                            copied = true
                        }
                        .buttonStyle(.kit(wide: true))
                        .accessibilityIdentifier("hand.export.copy")
                    }

                    ScrollView(.vertical, showsIndicators: true) {
                        Text(file.content)
                            .kitFont(Metrics.textXS, design: .monospaced)
                            .foregroundStyle(Palette.paper.color)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .padding(10)
                    .kitFrame(.inset)
                } else if let error {
                    Text(error).foregroundStyle(Palette.redLight.color)
                } else {
                    ProgressView("Preparing export…")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                Text("Personal export only. Folded and mucked opponent cards stay hidden.")
                    .kitFont(Metrics.textXS)
                    .foregroundStyle(Palette.mist.text)
            }
            .padding()
            .navigationTitle("Export hand")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task(id: format) {
                copied = false
                if file?.format == format { return }
                loading = true
                error = nil
                file = nil
                defer { loading = false }
                do {
                    file = try await model.exportHand(handID, format: format)
                } catch {
                    self.error = error.localizedDescription
                }
            }
            .kitPage()
        }
    }
}

// MARK: - The bots

/// The bots (the site's `/bots`, D-7): every bot labelled, and each trained bot's published
/// evaluation of the strategy the site serves, linking the full report.
struct BotsView: View {
    let config: ConfigResponse
    let server: Server
    @State private var reading: URL?

    var body: some View {
        List {
            Section {
                Text(ContentWords.botsLead)
                    .foregroundStyle(Palette.paper.color)
            }
            Section("The simple bots") {
                ForEach(ContentWords.simpleBots, id: \.label) { bot in
                    Text("\(Text(bot.label).bold().foregroundStyle(Palette.paper.color)) \(bot.text)")
                        .foregroundStyle(Palette.mist.text)
                }
                if let url = ContentWords.reportURL(ContentWords.easyMediumReportPath) {
                    Button("The Easy & Medium evaluation") { reading = url }
                        .foregroundStyle(Palette.goldLight.color)
                        .accessibilityIdentifier("bots.report.easy_medium")
                }
            }
            ForEach(config.bots.filter { !BotsView.models($0).isEmpty }, id: \.kind) { bot in
                ForEach(BotsView.models(bot), id: \.name) { champion in
                    TrainedBotSection(bot: bot, champion: champion, read: { reading = $0 })
                }
            }
            Section("RiverMind Lifelike") {
                ForEach(ContentWords.lifelikeAbout, id: \.self) { paragraph in
                    Text(paragraph).foregroundStyle(Palette.mist.text)
                }
                if let url = ContentWords.reportURL(ContentWords.lifelikeReportPath) {
                    Button("The full Lifelike report") { reading = url }
                        .foregroundStyle(Palette.goldLight.color)
                        .accessibilityIdentifier("bots.report.lifelike")
                }
            }
            Section {
                Button("Every model put to the gate") {
                    reading = ContentWords.reportURL("docs/models.md")
                }
                .accessibilityIdentifier("bots.registry")
                Link("The bots on the site", destination: server.url("/bots"))
            } footer: {
                Text("The site's page also shows how each model played before rounding, and the SHA-256 of the files the server checks before it plays.")
            }
        }
        .scrollContentBackground(.hidden)
        .kitFont(Metrics.textS)
        .navigationTitle("The bots")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(item: $reading) { url in
            SafariView(url: url).ignoresSafeArea()
        }
        .kitPage()
        .accessibilityIdentifier("bots")
    }

    /// A trained bot's models: one for each format it plays, or its one model.
    static func models(_ bot: BotOption) -> [BotChampion] {
        bot.champions ?? bot.champion.map { [$0] } ?? []
    }
}

struct TrainedBotSection: View {
    let bot: BotOption
    let champion: BotChampion
    let read: (URL) -> Void

    /// The table size the model was measured at: its largest.
    private var seats: Int { champion.seats?.max() ?? bot.seats?.max() ?? 2 }

    private var sizes: String {
        let sizes = champion.seats ?? bot.seats ?? []
        guard let low = sizes.min(), let high = sizes.max() else { return "" }
        return low == high ? "\(low) seats" : "\(low) to \(high) seats"
    }

    var body: some View {
        Section {
            Text(
                "A trained bot. The model it plays is \(Text(champion.name).foregroundStyle(Palette.greenLight.color)), trained for \(ConfigResponse.chips(champion.iterations)) iterations and promoted on \(champion.promoted)."
            )
            .foregroundStyle(Palette.mist.text)
            Text(ContentWords.measuredText(seats: seats))
                .foregroundStyle(Palette.mist.text)
            VStack(spacing: 6) {
                HStack {
                    Text("Against, at \(Int(champion.stackBB.rounded())) bb").frame(maxWidth: .infinity, alignment: .leading)
                    Text("Won per 100").frame(width: 84, alignment: .trailing)
                    Text("95% interval").frame(width: 112, alignment: .trailing)
                }
                .foregroundStyle(Palette.goldLight.color)
                ForEach(champion.results, id: \.opponent) { row in
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 1) {
                            Text(row.label.prefix(1).uppercased() + row.label.dropFirst())
                                .foregroundStyle(Palette.paper.color)
                            Text("\(ConfigResponse.chips(row.hands)) hands").foregroundStyle(Palette.haze.text)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Text(Faces.winRate(row.bbPer100)).frame(width: 84, alignment: .trailing)
                        Text(interval(row)).frame(width: 112, alignment: .trailing)
                    }
                    .foregroundStyle(Palette.paper.color)
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("bots.result.\(bot.kind).\(row.opponent)")
                }
            }
            .padding(.vertical, 4)
            if let report = champion.report, let url = ContentWords.reportURL(report) {
                Button("The full report") { read(url) }
                    .foregroundStyle(Palette.goldLight.color)
                    .accessibilityIdentifier("bots.report.\(bot.kind).\(champion.name)")
            }
            if bot.kind == "hard", seats == 2 {
                Text(ContentWords.hardAdaptationAbout)
                    .foregroundStyle(Palette.mist.text)
                if let url = ContentWords.reportURL(ContentWords.hardAdaptationReportPath) {
                    Button("The safe session-adaptation report") { read(url) }
                        .foregroundStyle(Palette.goldLight.color)
                        .accessibilityIdentifier("bots.report.hard_adaptation")
                }
            }
            DisclosureGroup("What these numbers do not say") {
                ForEach(ContentWords.botCaveats, id: \.self) { Text($0).foregroundStyle(Palette.mist.text) }
            }
        } header: {
            Text("\(bot.label), \(sizes)")
        } footer: {
            Text("The strategy this site serves, as measured. The full report has every input, so anyone can rerun it and get the same numbers.")
        }
        .accessibilityIdentifier("bots.trained.\(bot.kind).\(champion.name)")
    }

    private func interval(_ row: BotResult) -> String {
        guard row.ci95.count == 2 else { return "" }
        return "\(Faces.winRate(row.ci95[0])) to \(Faces.winRate(row.ci95[1]))"
    }
}

// MARK: - Fairness

/// Rules and fair dealing (the site's `/fairness`, D-8): how the cards are dealt and kept
/// private, how bots play, and the table rules, which are the page's own words.
struct FairnessView: View {
    let lobby: LobbyModel
    let table: TableConnection

    var body: some View {
        List {
            Section {
                Text("RiverMind Poker deals no-limit Texas hold’em for play chips only: chips can never be bought, sold or cashed out, and have no value. This explains how every hand is dealt and how the tables run.")
                    .foregroundStyle(Palette.paper.color)
            }
            Section("How the cards are dealt") {
                bullet("Every hand uses a full 52-card deck, shuffled from scratch on the server before the hand. The shuffle draws on the operating system’s cryptographic random number generator, the same source used for passwords and keys, so no one can predict or influence the order of the cards.")
                bullet("Cards come off the top of the deck in order, as a dealer deals them: two hole cards to each player, starting left of the button, and a burn card before the flop, the turn and the river.")
                bullet("The server deals and keeps the deck. This app is sent your own cards and the board, never anyone else’s hole cards or the cards still in the deck, as a browser at the same table is. Cards are revealed only when a hand is shown at showdown.")
                bullet("Hands that are folded or mucked stay hidden from everyone, including in hand histories.")
            }
            Section("Bots play by the same rules") {
                ForEach(ContentWords.botRules, id: \.self) { bullet($0) }
            }
            Section("Check any hand you played") {
                Text("Every finished hand is stored. Your hands lists the hands you were dealt into, with your cards, the board, every action and every hand shown at showdown, so you can check how each one played out.")
                    .foregroundStyle(Palette.mist.text)
                NavigationLink("Your hands") { HandsView(lobby: lobby, table: table) }
                    .accessibilityIdentifier("fairness.hands")
            }
            Section("Table rules") {
                ForEach(ContentWords.tableRules, id: \.term) { rule in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(rule.term).foregroundStyle(Palette.paper.color)
                        Text(rule.text).foregroundStyle(Palette.mist.text)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            Section("Playing fair") {
                Text(ContentWords.conduct).foregroundStyle(Palette.mist.text)
            }
            Section {
                Link("Rules and fair dealing on the site", destination: lobby.server.url("/fairness"))
            }
        }
        .scrollContentBackground(.hidden)
        .kitFont(Metrics.textS)
        .navigationTitle("Rules and fair dealing")
        .navigationBarTitleDisplayMode(.inline)
        .kitPage()
        .accessibilityIdentifier("fairness")
    }

    private func bullet(_ text: String) -> some View {
        Text(text).foregroundStyle(Palette.mist.text)
    }
}

// MARK: - Reading a page

/// A page opened to read without leaving the app: Safari's own view, which shares nothing
/// with the app (no cookies, no script of ours).
struct SafariView: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> SFSafariViewController {
        SFSafariViewController(url: url)
    }

    func updateUIViewController(_ controller: SFSafariViewController, context: Context) {}
}

extension URL: @retroactive Identifiable {
    public var id: String { absoluteString }
}

// MARK: - Ephemeral External Hand Import (P15.3, Q-18)

/// Ephemeral PokerStars / PHH hand history import sheet (`POST /api/practice/import-hand`, Q-18):
/// parses in memory only (never persisted to history, stats, or training data), renders a native
/// `HandReplayView`, and runs on-demand `feltprep-engine` postflop solves on extracted study spots.
struct ImportHandSheet: View {
    let client: APIClient
    @State private var rawText = ""
    @State private var imported: EphemeralImportedHand?
    @State private var loading = false
    @State private var solvingSpot: Int?
    @State private var error: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Paste a PokerStars or PHH hand history to replay and study postflop spots with feltprep-engine. Parsed strictly in memory — never saved to hand history, stats, or bot training data.")
                        .kitFont(Metrics.textS)
                        .foregroundStyle(Palette.mist.text)
                        .accessibilityIdentifier("import.notice")

                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text("Hand history text")
                                .kitFont(Metrics.textS, weight: .bold)
                                .foregroundStyle(Palette.goldLight.color)
                            Spacer()
                            Button("Paste clipboard") {
                                if let pasted = UIPasteboard.general.string {
                                    rawText = pasted
                                }
                            }
                            .buttonStyle(.kit(.slate, small: true))
                            .accessibilityIdentifier("import.pasteClipboard")
                            if !rawText.isEmpty {
                                Button("Clear") {
                                    rawText = ""
                                    imported = nil
                                    error = nil
                                }
                                .buttonStyle(.kit(.slate, small: true))
                                .accessibilityIdentifier("import.clear")
                            }
                        }

                        TextEditor(text: $rawText)
                            .font(.system(size: Metrics.textXS, design: .monospaced))
                            .frame(minHeight: 120, maxHeight: 180)
                            .scrollContentBackground(.hidden)
                            .padding(8)
                            .background(Palette.ink.color, in: .rect(cornerRadius: 6))
                            .overlay(
                                RoundedRectangle(cornerRadius: 6)
                                    .strokeBorder(Palette.dusk.color, lineWidth: 1)
                            )
                            .foregroundStyle(Palette.paper.color)
                            .accessibilityLabel("Hand history text")
                            .accessibilityIdentifier("import.editor")

                        Button {
                            Task { await parseHand(solveSpot: nil) }
                        } label: {
                            Label(
                                loading && solvingSpot == nil ? "Parsing…" : "Parse & study hand",
                                systemImage: "wand.and.stars"
                            )
                        }
                        .buttonStyle(.kit(.amber, small: true, wide: true))
                        .disabled(loading || rawText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .accessibilityIdentifier("import.parse")
                    }

                    if let error {
                        Label(error, systemImage: "exclamationmark.triangle")
                            .kitFont(Metrics.textS)
                            .foregroundStyle(Palette.redLight.color)
                            .accessibilityIdentifier("import.error")
                    }

                    if let result = imported {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 6) {
                                Tag(text: "Ephemeral", colour: Palette.gold, ink: Palette.ink)
                                Tag(text: result.parsed.format.uppercased(), colour: Palette.blueDeep, ink: Palette.blueLight)
                                Text("\(result.parsed.playerCount) players · \(result.parsed.potType.replacingOccurrences(of: "_", with: " "))")
                                    .kitFont(Metrics.textXS)
                                    .foregroundStyle(Palette.paperShade.text)
                                Spacer()
                            }

                            Text(result.notice)
                                .kitFont(Metrics.textXS)
                                .foregroundStyle(Palette.haze.text)

                            if !result.parsed.warnings.isEmpty {
                                VStack(alignment: .leading, spacing: 2) {
                                    ForEach(result.parsed.warnings, id: \.self) { warning in
                                        Text("• \(warning)")
                                            .kitFont(Metrics.textXS)
                                            .foregroundStyle(Palette.gold.color)
                                    }
                                }
                            }

                            if let detail = CoachSolverWords.syntheticHandDetail(from: result.parsed, rawText: rawText) {
                                VStack(alignment: .leading, spacing: 6) {
                                    Text("Ephemeral replay")
                                        .kitFont(Metrics.textS, weight: .bold)
                                        .foregroundStyle(Palette.goldLight.color)
                                    HandReplayView(detail: detail, roomy: false)
                                        .padding(10)
                                        .kitFrame(.inset)
                                }
                                .accessibilityIdentifier("import.replay")
                            }

                            if !result.spots.isEmpty {
                                VStack(alignment: .leading, spacing: 8) {
                                    Text("Postflop study spots (\(result.spots.count))")
                                        .kitFont(Metrics.textS, weight: .bold)
                                        .foregroundStyle(Palette.goldLight.color)
                                    ForEach(Array(result.spots.enumerated()), id: \.offset) { idx, spot in
                                        VStack(alignment: .leading, spacing: 6) {
                                            HStack(spacing: 6) {
                                                Tag(text: spot.street.capitalized, colour: Palette.ink, ink: Palette.goldLight)
                                                Text(spot.board)
                                                    .font(.system(size: Metrics.textS, weight: .semibold, design: .monospaced))
                                                    .foregroundStyle(Palette.paper.color)
                                                Spacer()
                                                if let potBB = spot.startingPotBB {
                                                    Text("Pot \(CoachCardView.formatDecimal(potBB)) BB")
                                                        .kitFont(Metrics.textXS)
                                                        .foregroundStyle(Palette.paperShade.text)
                                                }
                                            }
                                            Text(spot.streetSummary)
                                                .kitFont(Metrics.textXS)
                                                .foregroundStyle(Palette.mist.text)
                                            if spot.solvableHeadsUp {
                                                Button {
                                                    Task { await parseHand(solveSpot: idx) }
                                                } label: {
                                                    Label(
                                                        solvingSpot == idx ? "Solving…" : result.solvedSpotIndex == idx ? "Re-solve spot" : "Solve with feltprep-engine",
                                                        systemImage: "cpu"
                                                    )
                                                }
                                                .buttonStyle(.kit(result.solvedSpotIndex == idx ? .slate : .blue, small: true, wide: true))
                                                .disabled(loading)
                                                .accessibilityIdentifier("import.spot.solve.\(idx)")
                                            } else if let reason = spot.unsolvableReason {
                                                Text(reason)
                                                    .kitFont(Metrics.textXS)
                                                    .foregroundStyle(Palette.haze.text)
                                            }
                                        }
                                        .padding(10)
                                        .kitFrame(.inset)
                                        .accessibilityIdentifier("import.spot.\(idx)")
                                    }
                                }
                            } else {
                                Text("No postflop study spots were found in this hand.")
                                    .kitFont(Metrics.textS)
                                    .foregroundStyle(Palette.paperShade.text)
                            }

                            if let solved = result.solvedSpot {
                                CoachSolverSection(solver: solved)
                            }
                        }
                        .accessibilityIdentifier("import.result")
                    }
                }
                .padding()
            }
            .navigationTitle("Paste hand")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("import.done")
                }
            }
            .kitPage()
        }
        .accessibilityIdentifier("import.sheet")
    }

    private func parseHand(solveSpot: Int?) async {
        loading = true
        solvingSpot = solveSpot
        error = nil
        defer {
            loading = false
            solvingSpot = nil
        }
        do {
            imported = try await client.importPracticeHand(text: rawText, solveSpot: solveSpot)
        } catch {
            self.error = error.localizedDescription
        }
    }
}
