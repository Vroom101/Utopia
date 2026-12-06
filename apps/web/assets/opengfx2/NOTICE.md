# OpenGFX2 artwork notice

The sprites in this directory (`buildings.png`, `terrain.png`, `trees.png`, `van.png`) are derived from
**OpenGFX2 High Def** (OpenTTD project), <https://github.com/OpenTTD/OpenGFX2>, pinned at commit
`e51dbe9556ca028356a01fb1848c34671daf91ae`, licensed under the **GNU General Public License, version 2**
(`LICENSE-GPL-2.0.txt`). Authors and contributors: `CREDITS.md`. No proprietary Transport Tycoon Deluxe asset is used.

Modifications (all scripted, see `apps/web/tools/opengfx/`): sprites were generated with OpenGFX2's own
`graphics/towns/shapeproc.py`, `baseshapeproc.py` and `trees/shapeproc.py`, cut out of their sheets, the blue
transparency key converted to alpha, resampled (Lanczos) and packed into the renderer's atlas layout.
Selected sources: towns/temperate (shopsandoffices, flats, 2x1_hotel, theatreandcinema, churches),
industries/temperate (factory, bank, coalmine), terrain (temperate groundtiles, concretetiles),
infrastructure road_town overlay, vehicles road_lorries_firstgeneration, trees temperate.
Corresponding source: the pinned upstream commit above plus the scripts in `apps/web/tools/opengfx/`.

## Licence-compatibility status (owner decision required)

OpenGFX2 is GPL-2.0. Utopia's repository currently carries **no licence file**. Shipping the sprites as separate
data files with this notice is intended as aggregation, but whether the combined public deployment satisfies the
GPL (and the hackathon's submission terms) has **not** been legally established. Until the owner confirms it,
`pnpm build:public:procedural` produces the original procedural-art build, and `dist` can be rebuilt with it.
