# City visual overhaul V2

## Implementation

The existing React/PixiJS renderer, replay adapters and 72 x 72 visual extent remain in use. Authoritative P20 geometry is unchanged: 12 x 12 cells, 24 homes, four neighbourhoods, 12 shared commercial sites, 96 customers and six Seats. These values are supported by docs/normative/B02_TOWN_GEOMETRY.md and B04_P20_RULESET_SPEC.md. No Engine, Ruleset, verifier, contract, settlement or frozen schema file is part of this change.

`src/app/town/masterplan.ts` now owns a parcel plan. It reserves all economic anchors first, routes the main and secondary streets around their lots, reserves public parks and service yards, then subdivides remaining blocks into 3-, 4- and 5-tile lots. This replaces the former four-tile scattering pattern. All scenery is explicitly non-economic. Taller towers are restricted to the central belt; lower shops follow neighbourhood avenues. Production buildings occupy the western industrial belt and warehouses/loading buildings the eastern logistics belt. There is one larger civic exchange parcel. Economic facilities are not inferred from decorative factories.

`layout.ts` retains the previous visualPoint/economicPoint mappings exactly. Several agents may use one commercial site. The scene renders one shared structure and individual numbered owner plaques rather than overlapping complete store buildings. Construction, activation, suspension and closure styling come from actual replay listing/merchant state. Empty sites stay empty at genesis. Online owner plaques are attached to the original shared hub. Badges identify Seat 1-6 visually; internal Seat IDs remain 0-5. Decorative commercial frontages never get fabricated ownership.

## Measured land use

Run from apps/web:

    node scripts/measure-city.mjs
    node scripts/measure-city.mjs ../../fixtures/viewer/genuine_coverage_G01/replay-0.json

The denominator is all 5,184 visual tiles. Categories are exclusive. Lots include associated building grounds and the 12 reserved commercial plots. Access includes street cross-sections, sidewalks and pedestrian approaches. Open spaces include service yards, parking and paved courtyards. Landscaping is deliberately reserved parks and edge planting.

| Category | Design guide | Genuine replay | Native coverage G01 |
|---|---:|---:|---:|
| Building lots and grounds | 45% | 44.9% (2,327 tiles) | 43.8% (2,272 tiles) |
| Streets and public access | 25% | 29.4% (1,524 tiles) | 29.8% (1,543 tiles) |
| Landscaped areas | 15% | 14.9% (772 tiles) | 14.5% (751 tiles) |
| Yards, parking, other open space | 15% | 10.8% (561 tiles) | 11.9% (618 tiles) |

Access is above the suggested target because existing economic anchors require clearance and connecting approaches. Open spaces are correspondingly below the guide. The targets are composition guidance, not economic parameters. Categories are not changed merely to report a target percentage.

Declared building ground footprints at genesis occupy 33.6% for the genuine replay and 32.9% for coverage G01, excluding empty commercial plots. This is derived from render footprint dimensions; it is not an opaque-pixel measurement and does not count tall facades as extra land. The two plans contain 178 and 168 total parcels, respectively, of which exactly 37 are economic locations (24 homes, 12 sites, shared hub). Decorative buildings do not increase customer counts, commercial capacity or production.

## Scale and rendering

- Atlas frames are trimmed independently from their existing source cells at source resolution, preserving each building's aspect ratio instead of stretching every frame into the same 128 x 144 box.
- Building width follows the declared ground footprint. Ground anchor is at the centre of the projected lot rather than the bottom sprite tip. Even-sized lots use an explicit half-cell centre correction.
- Shops remain lower than apartments, and towers form a concentrated skyline. Road curbs and sidewalks share each road tile's cross-section.
- Pedestrians and delivery vehicles use explicit display dimensions; changing an animation direction preserves their scale.
- Paved parcels, deliberate courtyards, parking markings, connected asphalt and planted paths replace meaningless grass. There is no raised dirt edge or surrounding artificial water moat.
- Sprite culling, texture reuse and static terrain caching remain. No FPS or GPU memory claim has been made.

The existing atlas is retained and has not been independently relicensed. This tranche imports no new third-party assets. Its finite set of architectural variants remains a limitation; this is not a claim that a complete bespoke art library is finished.

## UI

`src/app/styles/city-workspace.css` scopes the arena treatment. Desktop uses a fixed header, a dedicated city viewport, a docked right inspector, a bottom replay strip and an aligned event feed. The map is no longer obscured by large floating financial panels. Map tools, minimap, district navigation and ownership toggle remain inside the viewport. Registration/discovery retain their own existing styling. Narrow screens stack the viewport and management controls without horizontal overflow.

## Evidence and limitations

Use native historical replays, not generated financial outcomes. The ordinary genuine replay has online outlets but no physical stores; coverage G01 supplies physical-store construction and activation evidence. A city building is not proof of sponsor integration, on-chain settlement or native policy execution. Existing qualification labels continue to apply.

Purchase animation routes remain presentation traces; this tranche does not add a transport economy or guarantee street-following paths. Dense static scenery does not claim actual production activity. A complete modular asset manifest, directional vehicle library and independent atlas provenance audit remain future artwork work.

## Validation

- TypeScript typecheck and production build passed.
- All 30 frontend tests passed, including added parcel overlap, full land-use accounting, downtown tower placement and native coverage location checks.
- Browser validation and screenshots are produced by `node scripts/city-smoke.mjs` against the local static preview. That check exercises real coverage replay loading, camera fit, district selection, owner visibility, backward seeking to genesis, turn stepping, desktop dock separation and mobile overflow.
- Screenshots: screenshots/city-v2-overview.png, city-v2-downtown.png, city-v2-residential.png, city-v2-active.png, city-v2-mobile.png.

Final Chrome result: PASS at 1440 x 1000 and 390 x 844. The mobile document width was 390px with no overflow. Captures are of native coverage G01, with active store badges at Turn 2. The sample is historical native evidence, with no claim of contract-backed settlement.

To view locally, run the build and static preparation scripts, serve apps/web/dist on 127.0.0.1:8000, then choose Open replay / report and load fixtures/viewer/genuine_coverage_G01/replay-0.json. The optional verifier_output.json from the same directory can also be loaded. To reproduce screenshots, run scripts/city-smoke.mjs from apps/web while the preview server is running.

## Floating HUD restored

Per the subsequent design correction, the docked desktop UI described above has been replaced with the previous floating layout from app.css. The city fills the viewport behind the floating inspector, event feed, resource HUD and playback controls. V2 city geometry, buildings, ground treatment and ownership presentation remain unchanged. The current screenshots use the city-floating prefix. The browser check now asserts a full-width city with absolute-positioned inspector and playback controls, instead of asserting a docked sidebar.
