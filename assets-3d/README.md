# RiverMind Poker 3D Source Assets (Phase 11 · D-36)

Authoring files for the optional 3D poker table mode. Nothing in this directory is served directly to browsers — compressed runtime assets are exported and optimized into `web/static/3d/` and indexed in `web/static/3d/manifest.json`.

See [docs/design-3d.md](../docs/design-3d.md) for the art direction, real-world metric dimensions, 2–9 seat anchor coordinates, and compression budgets.

## Layout

- `blender/` — Master `.blend` scenes (`poker-table.blend`, `cardroom-lookdev.blend`, `clay-chip.blend`, `playing-card.blend`).
- `raw/` — Uncompressed staging `.glb` exports (`*-raw.glb`), authoring textures (`textures/`), 32-bit float HDRI master (`env/cardroom.exr`), and 48 kHz mono 16-bit PCM WAV foley masters (`audio/`).
- `renders/` — Reference look-dev renders (Hero Default, Wide 9-Max, Showdown/Runout, cards/chips, HDRI/PBR previews, and compressed GLB verification).
- `tools/` — Pinned offline Node compression toolchain (`@gltf-transform/*`, `meshoptimizer`, `ktx2-encoder`, `pngjs`); strictly offline and never bundled into browser code.

## Blender export conventions

- Units: Metric (`1.0 unit = 1.0 m`).
- Tabletop felt sits on Blender `Z = 0.000 m`, with Hero Seat `0` at `-Y` (`Y = -0.550 m`) so glTF 2.0 export (`+Y Up`) lands Hero at `+Z` (`Z = +0.550 m`) and felt at `Y = 0.000 m`.
- Export uncompressed staging `.glb` files into `assets-3d/raw/*-raw.glb` before running the compression pipeline.

## Rebuild commands

From the repository root:

```sh
# 1. Repack FeltPrep 52-card face & 3-back 3D texture atlases (requires rsvg-convert)
node web/scripts/art/atlas-3d.js

# 2. Regenerate, peak-normalize (-1.0 dBFS, mono 48 kHz), and encode all 10 foley cues (requires sox & ffmpeg)
node web/scripts/art/audio-3d.js

# 3. Compress all 5 raw GLBs (Meshopt + quantization) & 9 PNG textures (KTX2 UASTC/ETC1S) and audit manifest.json
(cd assets-3d/tools && npm ci)
node web/scripts/art/compress-3d.js
```
