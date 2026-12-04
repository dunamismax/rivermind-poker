# RiverMind Poker 3D design & asset specification (Phase 11 · D-36)

The art direction, real-world metric dimensions, 2–9 seat anchor coordinates, material palette, asset budgets, and repository organization for RiverMind Poker's optional interactive 3D table mode (`tableMode: '2d' | '3d'`, settled in D-36).

This specification governs all Phase 11 asset production (`P11.1`–`P11.5`) and Phase 12 frontend integration (`P12.1`–`P12.6`). All runtime assets are self-hosted under `web/static/3d/` with zero external CDNs or trackers (Q-6) and GPL-3.0-or-later-compatible licensing recorded in `licenses/`.

---

## 1. Visual direction & lighting mood

**Theme: Moody Private Cardroom.** An intimate, high-craft poker room that directly extends RiverMind's dark 2D design language ([docs/design.md](design.md), `web/src/styles/theme.css`) into physically based 3D without breaking brand continuity.

- **Palette continuity (mapped from `theme.css`):**
  - **Playing felt:** Deep wool baize matching `--color-felt` (`#174237`), darkening toward `--color-felt-dark` (`#12352d`) and `--color-felt-deep` (`#0d2721`) under the rail shadow, with subtle warm sheen (`--color-felt-light` `#1f5646`) directly beneath the overhead pendant pool.
  - **Betting line & table trim:** Brushed antique brass matching `--color-brass` (`#a88d5c`) and `--color-gold` (`#f0bd4f`) accents.
  - **Wood racetrack & pedestal:** Dark smoked walnut / ebony satin lacquer (`#262931` / `#1a1c22` with warm walnut undertones `#2e2119`, roughness `0.28–0.38`).
  - **Padded rail:** Matte pebbled charcoal-black leather (`#14161b`, roughness `0.55–0.65`, subtle stitched seams).
  - **Lounge periphery:** Deep ink-night surround (`#0a0c11` / `#11141b`) with soft architectural wall paneling and a dark floor vignette so the illuminated felt and cards remain the sole focal point.
  - **Cards:** Exact FeltPrep 52-card four-color deck (`#fffdf7` warm white stock, `#19703a` clubs, `#1a58ad` diamonds, `#b4231b` hearts, `#1a1d22` spades) and all 3 lattice backs (`lattice-burgundy`, `lattice-navy`, `lattice-green`).
  - **Chips:** Seven clay casino denominations matching `web/scripts/art/ui.js` (`white`, `red`, `blue`, `green`, `black`, `violet`, `gold`).
- **Lighting mood:**
  - Warm `3000K` overhead pendant light pool centered over the felt, producing crisp specular highlights on lacquered wood, brushed brass cupholders, clay chip edges, and glossy card stock.
  - Soft cool-slate ambient fill (`6500K`, low intensity) from the lounge environment map so dark leather and walnut retain silhouette definition without muddying contrast.
  - Contact shadows grounded via baked high-resolution Ambient Occlusion (AO) on static table geometry + crisp real-time shadow map from the overhead key light for dynamic cards and chip stacks.

---

## 2. Coordinate system & real-world metric scale

- **Units:** `1.0 unit = 1.0 meter` (SI meters) in both Blender and Three.js.
- **Coordinate convention (Three.js / glTF runtime):** Right-handed **Y-up**.
  - `Y = 0.000 m` is the **top plane of the playing felt**. Every card, chip stack, bet, and dealer button rests directly on `Y >= 0.000 m`.
  - `+Z` points toward the hero player (Seat Place `0`, bottom center).
  - `-Z` points across the table toward the top rail / dealer tray.
  - `+X` points to the hero player's right; `-X` points to the hero player's left.
  - Floor plane sits at `Y = -0.760 m` (standard 30-inch / 76 cm table height).
  - Note: Blender uses Z-up natively; glTF 2.0 export (`export_yup=True`, Blender default) maps Blender `(X, Y, Z)` → Three.js `(X, Z, -Y)` automatically. Author in Blender with `+Y` away from hero (`-Y` toward hero) and `Z = 0` at the felt surface so exported glTF matches Three.js axes with zero runtime rotation.

### Hero asset metric dimensions

| Asset | Dimensions (meters) | Key physical details |
| --- | --- | --- |
| **Poker Table (overall)** | `2.440 × 0.815 × 1.220` (L × H × W) | Stadium/oval footprint (`2:1`), straight section `1.220 m`, end-cap radius `0.610 m`. Floor at `Y = -0.760`, felt at `Y = 0.000`, rail crown at `Y = +0.055`. |
| **Padded Leather Rail** | Width `0.120`, height `+0.055` | Rounded bolster profile around outer perimeter; inner rail edge at `2.200 × 0.980`. |
| **Wood Racetrack** | Width `0.075`, height `+0.006` | Flush satin walnut collar between rail and felt (`2.200 × 0.980` outer, `2.050 × 0.830` inner). Houses 9 recessed brushed brass cupholders (`Ø 0.082 × 0.065` deep). |
| **Playing Felt** | `2.050 × 0.830` oval | Flat at `Y = 0.000` with subtle `0.003` wide brass-gold betting line inset `0.150` from felt edge (`1.750 × 0.530` inner betting oval). |
| **Table Pedestal** | Twin columns, `Y = -0.760` to `-0.045` | Sculpted walnut/ebony columns centered at `X = ±0.620, Z = 0.000`, with brushed brass base rings and footrest rail. |
| **Playing Card** | `0.0660 × 0.00032 × 0.0883` (W × T × H) | Exact `71 : 95` aspect ratio matching FeltPrep SVGs (within 2.5 mm of standard poker size), corner radius `0.0032`, beveled rim, `4 × 6` quad grid for smooth TSL corner-lift & deal-arc flex. |
| **Clay Casino Chip** | `Ø 0.0390 × 0.0033` (D × H) | Standard 39 mm clay chip (`r = 0.0195`), recessed center inlay (`r = 0.0125`, depth `0.0002`), 8 molded edge spots matching `ui.js` tiers. |
| **Dealer Button** | `Ø 0.0520 × 0.0065` (D × H) | Warm ivory acrylic (`#eceff4`) with engraved dark ink `"D"` (`#0a0c11`) and thin brushed brass rim. |
| **Card Shoe / Discard Tray** | `0.210 × 0.078 × 0.095` | Smoked acrylic & dark walnut tray anchored at `(0.000, 0.000, -0.355)` on the top dealer side. |
| **Overhead Pendant Lamp** | `1.560 × 0.280 × 0.340` | Three-shade brass & matte ebony cardroom fixture suspended at `Y = +1.350` above felt (`2.110` above floor). |
| **Lounge Backdrop** | `9.0 × 3.2 × 7.0` room shell | Low-poly dark architectural paneling, subtle molding, and dark rug floor vignette (`Y = -0.760`) so no camera angle sees void. |

---

## 3. Seat anchor coordinates (2 to 9 seats)

Seat indexing matches `web/src/lib/nl/layout.ts` (`placeOf(seat, anchor, count)`):
- **Place `0`** is always the local viewer (hero) at the bottom center (`X = 0.000, Z = +0.610`), facing `-Z` (`yaw = 0`).
- **Places `1 .. count - 1`** proceed **clockwise** around the table (left → top → right → bottom-right).

Each seat anchor is defined along the stadium rail perimeter (`a_straight = 0.610 m`, `r_rail = 0.610 m` outer, `r_felt = 0.415 m` inner felt edge):
- **`railPos (x, z)`**: Outer rail center for seat nameplate, avatar anchor, and 3D spatial audio `PannerNode` (`Y = +0.08 m` for audio, `+0.10 m` for nameplate).
- **`cardsPos (x, z)`**: Hole card rest center on the felt (`Y = 0.0002 m`), inset `0.19 m` inward from the rail edge.
- **`stackPos (x, z)`**: Player chip stack center (`Y = 0.000 m`), offset `0.13 m` to the seat's right (clockwise) of `cardsPos`.
- **`betPos (x, z)`**: Active street bet chip cluster (`Y = 0.000 m`), inset `0.33 m` inward from the rail edge (inside the betting line, clear of the center board).
- **`yaw` (radians)**: Rotation around `Y` so local `-Z` points toward the center of the table `(0, 0, 0)`.

### Canonical 9-seat ring anchors (Three.js meters, `Y = 0` at felt)

All seat counts (`2` to `9`) map cleanly to subsets of well-spaced perimeter positions (with `Place 0` fixed at `(0.000, +0.550)` inner rail center):

| Place (9-max) | Position | `railPos (x, z)` | `cardsPos (x, z)` | `betPos (x, z)` | `yaw (deg)` |
| --- | --- | --- | --- | --- | ---: |
| `0` | Bottom center (Hero) | `(0.000, +0.550)` | `(0.000, +0.355)` | `(0.000, +0.215)` | `0°` |
| `1` | Bottom-left | `(-0.620, +0.520)` | `(-0.540, +0.335)` | `(-0.420, +0.205)` | `-22°` |
| `2` | Far-left | `(-1.140, +0.080)` | `(-0.915, +0.065)` | `(-0.735, +0.045)` | `-86°` |
| `3` | Top-left | `(-0.880, -0.450)` | `(-0.730, -0.310)` | `(-0.560, -0.195)` | `-138°` |
| `4` | Top center-left | `(-0.320, -0.550)` | `(-0.295, -0.355)` | `(-0.240, -0.215)` | `-168°` |
| `5` | Top center-right | `(+0.320, -0.550)` | `(+0.295, -0.355)` | `(+0.240, -0.215)` | `+168°` |
| `6` | Top-right | `(+0.880, -0.450)` | `(+0.730, -0.310)` | `(+0.560, -0.195)` | `+138°` |
| `7` | Far-right | `(+1.140, +0.080)` | `(+0.915, +0.065)` | `(+0.735, +0.045)` | `+86°` |
| `8` | Bottom-right | `(+0.620, +0.520)` | `(+0.540, +0.335)` | `(+0.420, +0.205)` | `+22°` |

### Seat count mappings (`2` to `9`)

- **2 seats (Heads-Up):** Place `0` `(0.000, +0.550)`, Place `1` `(0.000, -0.550)` (directly across).
- **3 seats:** `0`, top-left `(-0.880, -0.420)`, top-right `(+0.880, -0.420)`.
- **4 seats:** `0`, far-left `(-1.140, 0.000)`, top-center `(0.000, -0.550)`, far-right `(+1.140, 0.000)`.
- **5 seats:** `0`, mid-left `(-1.080, +0.220)`, top-left `(-0.560, -0.530)`, top-right `(+0.560, -0.530)`, mid-right `(+1.080, +0.220)`.
- **6 seats (6-max):** `0`, lower-left `(-1.020, +0.290)`, upper-left `(-0.920, -0.380)`, top-center `(0.000, -0.550)`, upper-right `(+0.920, -0.380)`, lower-right `(+1.020, +0.290)`.
- **7 seats:** `0`, bottom-left `(-0.780, +0.470)`, far-left `(-1.140, -0.060)`, top-center-left `(-0.420, -0.550)`, top-center-right `(+0.420, -0.550)`, far-right `(+1.140, -0.060)`, bottom-right `(+0.780, +0.470)`.
- **8 seats:** `0`, bottom-left `(-0.680, +0.510)`, far-left `(-1.140, 0.000)`, top-left `(-0.740, -0.490)`, top-center `(0.000, -0.550)`, top-right `(+0.740, -0.490)`, far-right `(+1.140, 0.000)`, bottom-right `(+0.680, +0.510)`.
- **9 seats (9-max):** Canonical 9-seat table above.

### Center board & pot anchors (`Y = 0` at felt)

- **Community board (5 cards):** Centered at `Z = -0.025 m`, `X ∈ {-0.168, -0.084, 0.000, +0.084, +0.168}` (`0.084 m` pitch, leaving `0.018 m` clean breathing room between `0.066 m` cards).
- **Main pot cluster:** Centered at `(0.000, 0.000, -0.145)` (between community board and dealer tray); side pots offset at `X = ±0.160, Z = -0.145`.

---

## 4. Camera presets (look-dev & runtime reference)

All presets target a `38°–45°` vertical FOV to avoid wide-angle distortion on cards and chips:

| Preset | Position `(x, y, z)` | LookAt `(x, y, z)` | FOV | Purpose |
| --- | --- | --- | ---: | --- |
| **Hero Default** | `(0.00, 1.18, 1.48)` | `(0.00, 0.00, -0.06)` | `40°` | Everyday gameplay across 2–9 seats; hero cards readable at bottom foreground. |
| **Wide 9-Max** | `(0.00, 1.38, 1.72)` | `(0.00, 0.00, -0.04)` | `42°` | Full-ring framing ensuring all 9 seats and bets stay clearly in frame. |
| **Showdown / Runout** | `(0.22, 0.56, 0.88)` | `(0.00, 0.02, -0.04)` | `36°` | Dramatic low-angle sweep during all-in runouts and river reveals. |
| **Card Peek** | `(0.00, 0.72, 0.96)` | `(0.00, 0.03, 0.30)` | `38°` | Subtle focus shift when hovering/holding hero hole cards. |

---

## 5. Budgets & compression targets

- **Total initial 3D payload (lazy-loaded only when `tableMode === '3d'`):** `<= 6.5 MB` compressed across all models, KTX2 textures, environment map, and foley audio (`0 bytes` downloaded in 2D mode).
- **Triangle budgets:**
  - Hero poker table (rail, racetrack, felt, cupholders, pedestal): `<= 22,000` triangles.
  - Supporting props (dealer button, card shoe/tray, pendant lamp, lounge room): `<= 10,000` triangles combined.
  - Master clay chip (instanced): `<= 640` triangles.
  - Master beveled playing card (instanced, `4×6` grid): `<= 320` triangles.
- **Texture & KTX2 encoding (`P11.5`):**
  - Normal maps & packed ORM (R = AO, G = Roughness, B = Metallic): **KTX2 UASTC** (`--uastc --zstd 18`), `1024²`–`2048²`.
  - Base color maps & FeltPrep card atlases: **KTX2 ETC1S** (or lossless/UASTC for card face atlas if text/pip edges show any ringing), power-of-two `2048 × 2048` (or `2048 × 1024`).
  - Geometry compression: `KHR_mesh_quantization` + `EXT_meshopt_compression` via `gltf-transform`.
- **Draw calls (9-max full table):** `<= 35` draw calls total (all 52 cards via `InstancedMesh`, all chips across 7 tiers via `InstancedMesh`).
- **Audio foley (`web/static/3d/audio/`):**
  - Mono `48 kHz` `.opus` / `.ogg` (mono is required for Web Audio `PannerNode` 3D spatialization), peak-normalized to `-1.0 dBFS`, trimmed cleanly with zero leading silence, total audio pack `<= 350 KB`.

---

## 6. Repository asset hierarchy

Source authoring files are strictly separated from compressed web runtime assets:

```text
assets-3d/                       Tracked source authoring files (never shipped to browsers)
  README.md                      Authoring workflow, Blender export settings & rebuild steps
  blender/                       Source .blend scenes (table, chips, card, props, lounge)
  raw/                           Uncompressed source textures, baked maps & WAV foley masters
  renders/                       Blender look-dev reference renders (Hero, 9-max, Showdown)

web/static/3d/                   Compressed runtime assets served by the web client (lazy-loaded)
  manifest.json                  Canonical tracked manifest (paths, metrics, budgets, licenses)
  models/                        Optimized .glb models (Meshopt + KTX2)
  textures/                      KTX2 FeltPrep card atlases & tileable PBR micro-detail maps
  env/                           Self-hosted cardroom HDRI / PMREM environment map
  audio/                         Normalized mono .opus / .ogg spatial foley cues
```

All generated runtime assets are tracked in `web/static/3d/manifest.json` and audited in `P11.5` before Phase 12 begins.
