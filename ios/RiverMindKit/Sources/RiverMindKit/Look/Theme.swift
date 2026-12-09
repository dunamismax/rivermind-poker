import SwiftUI

// Clean-2D visual themes (P13.2, D-41): four felt palettes and 2-color vs 4-color
// card faces, all staying strictly inside the single clean 2D look (D-18, D-36) and
// meeting WCAG 2.2 AA contrast (4.5:1) against the table's text colours.

/// The table felt's palette (P13.2): Classic Emerald is the default and matches
/// `Tokens.swift`'s `Palette.felt*` values byte for byte.
public enum FeltTheme: String, CaseIterable, Sendable, Hashable, Codable {
    case emerald
    case navy
    case slate
    case burgundy

    public var title: String {
        switch self {
        case .emerald: "Classic Emerald"
        case .navy: "Midnight Navy"
        case .slate: "Slate Charcoal"
        case .burgundy: "Cardroom Burgundy"
        }
    }

    public var feltLight: RGB {
        switch self {
        case .emerald: Palette.feltLight
        case .navy: RGB(0x1f4166)
        case .slate: RGB(0x343c4a)
        case .burgundy: RGB(0x5b2231)
        }
    }

    public var felt: RGB {
        switch self {
        case .emerald: Palette.felt
        case .navy: RGB(0x16314f)
        case .slate: RGB(0x262c37)
        case .burgundy: RGB(0x451925)
        }
    }

    public var feltDark: RGB {
        switch self {
        case .emerald: Palette.feltDark
        case .navy: RGB(0x0f233a)
        case .slate: RGB(0x1b2029)
        case .burgundy: RGB(0x311019)
        }
    }

    public var rail: RGB { Palette.woodDark }
}

/// Card face suit colours (P13.2): classic 2-color (black spades/clubs, red hearts/diamonds)
/// or 4-color (green clubs, blue diamonds).
public enum DeckColors: String, CaseIterable, Sendable, Hashable, Codable {
    case twoColor = "two-color"
    case fourColor = "four-color"

    public var title: String {
        switch self {
        case .twoColor: "Two-colour"
        case .fourColor: "Four-colour"
        }
    }

    public func mapped(_ rgb: RGB) -> RGB {
        guard self == .twoColor else { return rgb }
        if rgb == Palette.suitClubs { return Palette.suitSpades }
        if rgb == Palette.suitDiamonds { return Palette.suitHearts }
        return rgb
    }
}

extension Art {
    /// Recolours club and diamond suit shapes for 2-color deck mode; `.fourColor` returns `self`.
    public func recolored(for deckColors: DeckColors) -> Art {
        guard deckColors == .twoColor else { return self }
        let remapped = shapes.map { shape -> ArtShape in
            let fill = shape.fill.map { Paint(deckColors.mapped($0.rgb), opacity: $0.opacity) }
            let stroke = shape.stroke.map { pen in
                Pen(
                    Paint(deckColors.mapped(pen.paint.rgb), opacity: pen.paint.opacity),
                    width: pen.width, cap: pen.cap, join: pen.join, dash: pen.dash)
            }
            return ArtShape(shape.geometry, transform: shape.transform, fill: fill, stroke: stroke)
        }
        return Art(width: width, height: height, shapes: remapped)
    }
}

extension EnvironmentValues {
    /// The felt palette for `TableFelt` (defaults to Classic Emerald for snapshot parity).
    @Entry public var feltTheme: FeltTheme = .emerald
    /// Card suit colour mode for `CardView` (defaults to `.fourColor` so generated kit snapshots match;
    /// the app injects `Preferences.deckColors`, whose default is `.twoColor`).
    @Entry public var deckColors: DeckColors = .fourColor
}
