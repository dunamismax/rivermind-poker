import Foundation
import Observation

// Private per-opponent player notes & 6 color tags (P14.2, Q-4).
// Strictly private to their author: persisted in PostgreSQL via `/api/notes` for signed-in
// accounts and in `UserDefaults` for guests (automatically bulk-claimed via
// `POST /api/notes/import` on Google sign-in without overwriting newer server notes).

/// One of the 6 color tags supported by `/api/notes` (`PLAYER_NOTE_TAGS` in `schema.ts`).
public enum PlayerNoteTag: String, CaseIterable, Codable, Sendable, Hashable, Identifiable {
    case tag
    case lag
    case nit
    case station
    case maniac
    case friend

    public var id: String { rawValue }

    /// Short pill/button label.
    public var label: String {
        switch self {
        case .tag: "TAG"
        case .lag: "LAG"
        case .nit: "Nit"
        case .station: "Station"
        case .maniac: "Maniac"
        case .friend: "Friend"
        }
    }

    /// Descriptive label for accessibility and editor subtitles.
    public var detail: String {
        switch self {
        case .tag: "Tight-aggressive"
        case .lag: "Loose-aggressive"
        case .nit: "Tight-passive"
        case .station: "Calling station"
        case .maniac: "Hyper-aggressive"
        case .friend: "Friend / regular"
        }
    }

    /// Primary dot/ring colour from the generated palette tokens.
    public var color: RGB {
        switch self {
        case .tag: Palette.green
        case .lag: Palette.amber
        case .nit: Palette.blue
        case .station: Palette.violetLight
        case .maniac: Palette.red
        case .friend: Palette.gold
        }
    }

    /// High-contrast ink colour for tag badges on dark surfaces.
    public var ink: RGB {
        switch self {
        case .tag: Palette.greenLight
        case .lag: Palette.amber
        case .nit: Palette.blueLight
        case .station: Palette.violetLight
        case .maniac: Palette.redLight
        case .friend: Palette.goldLight
        }
    }

    /// Deep background fill for compact pills.
    public var deepColor: RGB {
        switch self {
        case .tag: Palette.greenDeep
        case .lag: Palette.amberDeep
        case .nit: Palette.blueDeep
        case .station: Palette.violetDeep
        case .maniac: Palette.redDeep
        case .friend: Palette.deepSlate
        }
    }
}

/// One private note returned by `/api/notes` or stored locally for a guest.
public struct PlayerNoteItem: Codable, Sendable, Hashable, Identifiable {
    public var ref: String
    public var tag: PlayerNoteTag?
    public var note: String
    /// Seconds since the epoch.
    public var updatedAt: Double

    public var id: String { ref }

    public init(ref: String, tag: PlayerNoteTag?, note: String, updatedAt: Double) {
        self.ref = PlayerNotesStore.normalizeRef(ref)
        self.tag = tag
        self.note = note
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case ref
        case tag
        case note
        case updatedAt = "updated_at"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ref = PlayerNotesStore.normalizeRef(try c.decode(String.self, forKey: .ref))
        tag = try c.decodeIfPresent(PlayerNoteTag.self, forKey: .tag)
        note = try c.decodeIfPresent(String.self, forKey: .note) ?? ""
        updatedAt = try c.decodeIfPresent(Double.self, forKey: .updatedAt) ?? 0
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(ref, forKey: .ref)
        if let tag { try c.encode(tag, forKey: .tag) } else { try c.encodeNil(forKey: .tag) }
        try c.encode(note, forKey: .note)
        try c.encode(updatedAt, forKey: .updatedAt)
    }
}

/// One entry in `POST /api/notes/import`.
public struct PlayerNoteImportEntry: Codable, Sendable, Hashable {
    public var ref: String
    public var tag: PlayerNoteTag?
    public var note: String

    public init(ref: String, tag: PlayerNoteTag?, note: String) {
        self.ref = PlayerNotesStore.normalizeRef(ref)
        self.tag = tag
        self.note = note
    }

    enum CodingKeys: String, CodingKey {
        case ref
        case tag
        case note
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(ref, forKey: .ref)
        if let tag { try c.encode(tag, forKey: .tag) } else { try c.encodeNil(forKey: .tag) }
        try c.encode(note, forKey: .note)
    }
}

struct PlayerNotesListResponse: Codable, Sendable {
    var notes: [PlayerNoteItem]
}

struct SavePlayerNoteRequest: Encodable, Sendable {
    var tag: PlayerNoteTag?
    var note: String

    enum CodingKeys: String, CodingKey {
        case tag
        case note
    }

    func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        if let tag { try c.encode(tag, forKey: .tag) } else { try c.encodeNil(forKey: .tag) }
        try c.encode(note, forKey: .note)
    }
}

struct ImportPlayerNotesRequest: Encodable, Sendable {
    var notes: [PlayerNoteImportEntry]
    var overwrite: Bool
}

extension APIClient {
    /// `GET /api/notes`: all private notes authored by the current player (P14.2).
    public func playerNotes() async throws -> [PlayerNoteItem] {
        let response: PlayerNotesListResponse = try await send("GET", "/api/notes")
        return response.notes
    }

    /// `PUT /api/notes/{ref}`: save or update a private note & color tag (P14.2).
    public func savePlayerNote(ref: String, tag: PlayerNoteTag?, note: String) async throws -> PlayerNoteItem {
        try await send(
            "PUT", "/api/notes/\(Self.segment(PlayerNotesStore.normalizeRef(ref)))",
            body: SavePlayerNoteRequest(tag: tag, note: note))
    }

    /// `DELETE /api/notes/{ref}`: remove a private note & color tag (P14.2).
    public func deletePlayerNote(ref: String) async throws {
        let _: Empty? = try await send("DELETE", "/api/notes/\(Self.segment(PlayerNotesStore.normalizeRef(ref)))")
    }

    /// `POST /api/notes/import`: bulk-claim local guest notes after sign-in (P14.2).
    public func importPlayerNotes(
        _ notes: [PlayerNoteImportEntry], overwrite: Bool = false
    ) async throws -> [PlayerNoteItem] {
        let response: PlayerNotesListResponse = try await send(
            "POST", "/api/notes/import",
            body: ImportPlayerNotesRequest(notes: notes, overwrite: overwrite))
        return response.notes
    }
}

/// Manages private opponent notes & 6 color tags across tables, seat menus, and hand replays.
///
/// - Signed-in accounts sync directly with `/api/notes` (`GET`/`PUT`/`DELETE` + `POST /api/notes/import`).
/// - Anonymous guests persist locally in `UserDefaults` scoped per server; signing in bulk-imports
///   those local notes without overwriting newer server notes.
/// - Also remembers observed `name -> ref` mappings locally so `HandReplayView` can render color-tag
///   indicators even for archived hands whose `HandSeat` carries the player's name without a `ref`.
@MainActor
@Observable
public final class PlayerNotesStore {
    /// Maximum private note length in Unicode code points, matching `MAX_NOTE_LENGTH` in `notes.ts`.
    public nonisolated static let maxNoteLength = 500
    /// Maximum entries per `POST /api/notes/import` request (`MAX_NOTE_IMPORT` in `notes.ts`).
    public nonisolated static let maxImportBatch = 500

    public private(set) var notesByRef: [String: PlayerNoteItem] = [:]
    public private(set) var signedIn = false
    public private(set) var busy = false
    public private(set) var error: String?

    private let client: APIClient
    private let defaults: UserDefaults
    private let notesKey: String
    private let namesKey: String
    private let now: @Sendable () -> Double
    private var nameToRef: [String: String] = [:]

    public init(
        client: APIClient,
        defaults: UserDefaults = .standard,
        now: @escaping @Sendable () -> Double = { Date().timeIntervalSince1970 }
    ) {
        self.client = client
        self.defaults = defaults
        self.now = now
        let scope = client.server.origin.absoluteString
        self.notesKey = "rivermind.playerNotes.v1.\(scope)"
        self.namesKey = "rivermind.playerNoteNames.v1.\(scope)"
        self.nameToRef = Self.readNameMap(from: defaults, key: namesKey)
        let local = Self.readLocalNotes(from: defaults, key: notesKey)
        self.notesByRef = Dictionary(uniqueKeysWithValues: local.map { ($0.ref, $0) })
    }

    // MARK: - Helpers

    public nonisolated static func normalizeRef(_ value: String) -> String {
        value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    public nonisolated static func isValidRef(_ value: String) -> Bool {
        let normalized = normalizeRef(value)
        guard normalized.count == 16 else { return false }
        return normalized.unicodeScalars.allSatisfy {
            ($0 >= "0" && $0 <= "9") || ($0 >= "a" && $0 <= "f")
        }
    }

    /// Clamps `text` to `maxNoteLength` Unicode scalar values (matching JS `[...note].length`).
    public nonisolated static func clampNote(_ text: String) -> String {
        if text.unicodeScalars.count <= maxNoteLength { return text }
        return String(String.UnicodeScalarView(text.unicodeScalars.prefix(maxNoteLength)))
    }

    /// Unicode scalar count matching the server's `[...note].length` check.
    public nonisolated static func noteLength(_ text: String) -> Int {
        text.unicodeScalars.count
    }

    /// Whether `name` looks like a custom account username rather than a guest handle.
    /// Guest handles always contain spaces (e.g. `"Keen Marten 47"`); usernames are 3–20
    /// letters, digits and underscores starting with a letter (`accounts.ts`).
    public nonisolated static func isAccountUsername(_ name: String) -> Bool {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 3, trimmed.count <= 20, !trimmed.contains(" ") else { return false }
        let scalars = Array(trimmed.unicodeScalars)
        guard let first = scalars.first,
              (first >= "a" && first <= "z") || (first >= "A" && first <= "Z")
        else { return false }
        return scalars.allSatisfy {
            ($0 >= "a" && $0 <= "z") || ($0 >= "A" && $0 <= "Z") || ($0 >= "0" && $0 <= "9") || $0 == "_"
        }
    }

    // MARK: - Lookup & observation

    public func note(forRef ref: String?) -> PlayerNoteItem? {
        guard let ref else { return nil }
        let key = Self.normalizeRef(ref)
        guard !key.isEmpty else { return nil }
        return notesByRef[key]
    }

    /// Look up a note by `ref` when known, falling back to the remembered `name -> ref` index
    /// (used by `HandReplayView` when replaying archived hands).
    public func note(forRef ref: String?, name: String?) -> PlayerNoteItem? {
        if let direct = note(forRef: ref) { return direct }
        guard let name else { return nil }
        let normalizedName = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !normalizedName.isEmpty, let rememberedRef = nameToRef[normalizedName] else { return nil }
        return notesByRef[rememberedRef]
    }

    public func remember(name: String, ref: String) {
        let cleanRef = Self.normalizeRef(ref)
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard Self.isValidRef(cleanRef), !cleanName.isEmpty else { return }
        if nameToRef[cleanName] != cleanRef {
            nameToRef[cleanName] = cleanRef
            Self.writeNameMap(nameToRef, to: defaults, key: namesKey)
        }
    }

    /// Record human seats' `name -> ref` pairs from a live `TableView`.
    public func remember(seats: [SeatInfo?]) {
        var changed = false
        for seat in seats {
            guard let seat, seat.kind == .human, let ref = seat.ref else { continue }
            let cleanRef = Self.normalizeRef(ref)
            let cleanName = seat.name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard Self.isValidRef(cleanRef), !cleanName.isEmpty else { continue }
            if nameToRef[cleanName] != cleanRef {
                nameToRef[cleanName] = cleanRef
                changed = true
            }
        }
        if changed {
            Self.writeNameMap(nameToRef, to: defaults, key: namesKey)
        }
    }

    /// Record friends' `name -> ref` pairs.
    public func remember(friends: [FriendEntry]) {
        var changed = false
        for friend in friends {
            let cleanRef = Self.normalizeRef(friend.ref)
            let cleanName = friend.name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard Self.isValidRef(cleanRef), !cleanName.isEmpty else { continue }
            if nameToRef[cleanName] != cleanRef {
                nameToRef[cleanName] = cleanRef
                changed = true
            }
        }
        if changed {
            Self.writeNameMap(nameToRef, to: defaults, key: namesKey)
        }
    }

    // MARK: - Sync & CRUD

    /// Sync notes with the server for a signed-in account (bulk-importing any local guest notes
    /// first without overwriting newer server notes), or load local `UserDefaults` notes for a guest.
    public func sync(signedIn: Bool) async {
        self.signedIn = signedIn
        error = nil
        guard signedIn else {
            let local = Self.readLocalNotes(from: defaults, key: notesKey)
            notesByRef = Dictionary(uniqueKeysWithValues: local.map { ($0.ref, $0) })
            return
        }
        busy = true
        defer { busy = false }
        do {
            let local = Self.readLocalNotes(from: defaults, key: notesKey)
            let nonEmpty = local.filter { $0.tag != nil || !$0.note.isEmpty }
            let serverNotes: [PlayerNoteItem]
            if !nonEmpty.isEmpty {
                var latest: [PlayerNoteItem] = []
                var offset = 0
                while offset < nonEmpty.count {
                    let end = min(offset + Self.maxImportBatch, nonEmpty.count)
                    let batch = nonEmpty[offset..<end].map {
                        PlayerNoteImportEntry(ref: $0.ref, tag: $0.tag, note: Self.clampNote($0.note))
                    }
                    latest = try await client.importPlayerNotes(batch, overwrite: false)
                    offset = end
                }
                serverNotes = latest
                defaults.removeObject(forKey: notesKey)
            } else {
                serverNotes = try await client.playerNotes()
            }
            notesByRef = Dictionary(uniqueKeysWithValues: serverNotes.map { ($0.ref, $0) })
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Save or update a private note & tag for `ref`. When both `tag` is nil and `note` is empty,
    /// deletes the entry. Returns `true` on success.
    @discardableResult
    public func save(ref: String, name: String? = nil, tag: PlayerNoteTag?, note: String) async -> Bool {
        let cleanRef = Self.normalizeRef(ref)
        guard Self.isValidRef(cleanRef) else {
            error = "Invalid player reference."
            return false
        }
        if let name { remember(name: name, ref: cleanRef) }
        let clamped = Self.clampNote(note)
        let isEmpty = tag == nil && clamped.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        error = nil

        if !signedIn {
            if isEmpty {
                notesByRef.removeValue(forKey: cleanRef)
            } else {
                notesByRef[cleanRef] = PlayerNoteItem(
                    ref: cleanRef, tag: tag, note: clamped, updatedAt: now())
            }
            persistLocalNotes()
            return true
        }

        busy = true
        defer { busy = false }
        do {
            if isEmpty {
                try await client.deletePlayerNote(ref: cleanRef)
                notesByRef.removeValue(forKey: cleanRef)
            } else {
                let saved = try await client.savePlayerNote(ref: cleanRef, tag: tag, note: clamped)
                if saved.tag == nil && saved.note.isEmpty {
                    notesByRef.removeValue(forKey: cleanRef)
                } else {
                    notesByRef[cleanRef] = saved
                }
            }
            return true
        } catch is CancellationError {
            return false
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }

    /// Remove any private note & tag for `ref`.
    @discardableResult
    public func delete(ref: String) async -> Bool {
        await save(ref: ref, name: nil, tag: nil, note: "")
    }

    /// Clear all local guest notes and remembered names (called on guest/account deletion).
    public func clearLocal() {
        notesByRef = [:]
        nameToRef = [:]
        error = nil
        defaults.removeObject(forKey: notesKey)
        defaults.removeObject(forKey: namesKey)
    }

    /// Reset in-memory account notes after signing out to a fresh guest.
    public func resetForSignOut() {
        signedIn = false
        notesByRef = [:]
        nameToRef = [:]
        error = nil
        defaults.removeObject(forKey: namesKey)
        let local = Self.readLocalNotes(from: defaults, key: notesKey)
        notesByRef = Dictionary(uniqueKeysWithValues: local.map { ($0.ref, $0) })
    }

    // MARK: - Persistence

    private func persistLocalNotes() {
        let items = Array(notesByRef.values).sorted { $0.updatedAt > $1.updatedAt }
        if items.isEmpty {
            defaults.removeObject(forKey: notesKey)
        } else if let data = try? JSONEncoder().encode(items) {
            defaults.set(data, forKey: notesKey)
        }
    }

    private static func readLocalNotes(from defaults: UserDefaults, key: String) -> [PlayerNoteItem] {
        guard let data = defaults.data(forKey: key),
              let items = try? JSONDecoder().decode([PlayerNoteItem].self, from: data)
        else { return [] }
        return items
    }

    private static func readNameMap(from defaults: UserDefaults, key: String) -> [String: String] {
        (defaults.dictionary(forKey: key) as? [String: String]) ?? [:]
    }

    private static func writeNameMap(_ map: [String: String], to defaults: UserDefaults, key: String) {
        if map.isEmpty {
            defaults.removeObject(forKey: key)
        } else {
            defaults.set(map, forKey: key)
        }
    }
}
