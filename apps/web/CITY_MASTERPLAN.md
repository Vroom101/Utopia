# City masterplan

## Scope and authority

Public product: Utopia. The presentation city is 72 by 72 tiles. P20 economics remain 12 by 12 cells, four neighbourhoods, 24 homes, 12 shared commercial sites and 96 customers across six Seats. Sources: docs/normative/B02_TOWN_GEOMETRY.md and B04_P20_RULESET_SPEC.md. Several Seats may occupy the same commercial site: do not collapse their businesses into one economic identity.

## Existing implementation inventory

React 18 and TypeScript; PixiJS dependency ^8.23.0. Town.tsx owns renderer lifecycle; scene.ts owns camera, objects, selection and purchase rendering; art.ts generates procedural textures and loads 16 frames from assets/city-buildings.png. layout.ts owns presentation placement. RetailViewer owns playback, historical position, selection and inspector tabs. ReplayPlayer and retail-position reconstruct historical economic state. Identity/admission and evidence panels remain available.

Existing assets: city-buildings.png, utopia-valley-bg.png and valley-hero-bg.jpg. The city atlas has no independently audited per-frame provenance manifest. Treat it as existing interim artwork pending provenance review. Procedural artwork is in art.ts. No new third-party artwork was imported in this tranche.

## Layout architecture

Four residential quadrants surround a reserved centre belt: industrial to the west, civic exchange plaza in the centre, logistics to the east. Residential economic anchors retain their quadrant relationships. The existing authoritative online hub stays associated with its original economic coordinates; decorative logistics buildings do not replace it or imply extra online outlets.

The continuous visualPoint mapping spaces economic cells three visual tiles apart and inserts a larger gap between rows/columns five and six. Its inverse is economicPoint. Mapping affects presentation only; distance, eligibility and fulfilment remain economic calculations. Decorative lots are placed on a four-tile cadence with clearance from roads and economic anchors. Their styles and positions are deterministic.

Street paths use breadth-first routing around reserved economic footprints. Each path joins the perimeter network. Decorative lots are allocated afterwards. Roads are visual infrastructure and do not change Manhattan travel calculations. Existing purchase routes are presentation traces of replay evidence; they are not yet road-following pedestrian navigation.

## Camera and navigation

Default view prioritizes a readable portion of the city. Fit city (R) shows the full extent. District selector and schematic minimap focus seven districts. Mouse/touch pan, pinch, wheel zoom and keyboard navigation remain supported. Rendering skips sprites outside the viewport without changing their economic state. Minimap displays district targets, homes and commercial sites; a live camera footprint remains to be implemented.

## Art production plan

Establish six approved reference assets first: apartment, physical shop, RAW facility, manufacturing plant, fulfilment warehouse and exchange. Use consistent 2:1 projection, natural materials, roof details, recessed windows, entrances, footprint metadata, one light direction and restrained shadows. Validate at street and overview zoom. Follow with interchangeable facades, roofs, equipment and landscaping; then add directional vehicle/NPC animations and packed texture atlases. Every approved asset needs provenance, selection bounds, ground and entrance anchors, footprint and supported economic entity classification.

Do not call the current atlas final realistic artwork. The current tranche is a functional city foundation, not completion of the full art library.

## V2 overhaul (supersedes the initial scattering layout)

The current implementation uses masterplan.ts for reserved economic parcels, boulevard routing, block subdivision, downtown skyline, commercial avenues, public parks and industrial/service yards. The former four-tile scenery cadence described above is no longer used. See CITY_VISUAL_V2_REPORT.md for current scale rules, measured land-use composition, preserved economic mappings and validation. Current screenshots are the city-v2 files; foundation screenshots are historical.
