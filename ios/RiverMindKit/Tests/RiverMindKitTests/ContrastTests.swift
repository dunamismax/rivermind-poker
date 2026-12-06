import Testing
@testable import RiverMindKit

/// The app's text against what it is written on (P5D.13), measured from the palette as
/// the site's theme.spec.ts measures its own: WCAG 2.2 AA's 4.5:1 for every colour the app
/// writes text in, on every ground it writes it on, and 7:1 for the colours Increase
/// Contrast raises secondary text to. XCUITest's audit reads contrast from screenshots,
/// which a bar's blur and a text's ink shadow confuse, so this is the check of record.
struct ContrastTests {
    /// The system's own grounds the app's lists and sheets put text on, in the dark
    /// appearance the app always takes (Q-12): a grouped list's row, and a row in a sheet.
    static let listRow = RGB(0x1c1c1e)
    static let sheetRow = RGB(0x2c2c2e)

    /// Every colour the app's screens write text in.
    static let text: [(String, RGB)] = [
        ("paper", Palette.paper), ("paper-shade", Palette.paperShade), ("mist", Palette.mist),
        ("haze", Palette.haze), ("gold", Palette.gold), ("gold-light", Palette.goldLight),
        ("green-light", Palette.greenLight), ("red-light", Palette.redLight), ("amber", Palette.amber),
    ]

    /// Where they are written: the page, the kit's panels, the lists and sheets.
    static let grounds: [(String, RGB)] = [
        ("night", Palette.night), ("ink", Palette.ink), ("deep-slate", Palette.deepSlate), ("slate", Palette.slate),
        ("a list's row", listRow), ("a sheet's row", sheetRow),
    ]

    @Test func everyTextColourReadsOnEveryGround() {
        for (textName, colour) in Self.text {
            for (groundName, ground) in Self.grounds {
                let ratio = colour.contrast(with: ground)
                #expect(ratio >= 4.5, "\(textName) on \(groundName) is \(ratio):1")
            }
        }
    }

    /// The table's own words on the felt: names and stacks, the pot, the seats' lines.
    @Test func theTablesTextReadsOnTheFelt() {
        for theme in FeltTheme.allCases {
            for (name, colour) in [
                ("paper", Palette.paper), ("gold-light", Palette.goldLight), ("gold", Palette.gold), ("mist", Palette.mist),
            ] {
                let ratio = colour.contrast(with: theme.felt)
                #expect(ratio >= 4.5, "\(name) on \(theme.title) felt is \(ratio):1")
            }
        }
    }

    /// With Increase Contrast, secondary text is raised to at least 7:1 (AAA) on the page
    /// and the panels, and never drawn darker than without it.
    @Test func increaseContrastRaisesSecondaryText() {
        for colour in [Palette.haze, Palette.mist, Palette.dusk, Palette.paperDeep, Palette.paperShade] {
            let raised = colour.raised
            #expect(raised != colour)
            #expect(raised.luminance > colour.luminance)
            for ground in [Palette.night, Palette.deepSlate, Self.listRow, Self.sheetRow] {
                #expect(raised.contrast(with: ground) >= 7, "\(raised) on \(ground)")
            }
        }
        #expect(Palette.gold.raised == Palette.gold)
    }
}
