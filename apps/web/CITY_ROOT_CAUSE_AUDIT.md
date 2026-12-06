# City visual root-cause audit — Phase A

## Findings

The metropolitan core and expansion do not use the same quality path.

The core is planned by `masterplan.ts`: authoritative homes, sites and the online hub are assigned to complete lots, roads are routed around their footprints, and `terrainTexture()` paints the lot foundation, pavement and entrances as one coherent ground layer. Core buildings use the 1261 × 1247 RGBA atlas (`assets/city-buildings.png`). Its four-by-four frames are approximately 315 × 312 source pixels before trimming, so roof edges, windows, setbacks and shadows survive the isometric scaling.

The expansion previously used `world.ts` to test individual tile coordinates against a global road lattice, then created one `buildingTexture()` object for each accepted coordinate. `buildingCanvas()` is a 76 × 76 procedural canvas. The scene later enlarges that small canvas with `sizeBuilding()`. This explains the miniature, simplified appearance: the expansion was low-resolution procedural art placed after roads, while the core was high-resolution atlas art composed as complete lots.

The old expansion pipeline also had no architectural block object. Road cells and parcel cells were independent, so roads occupied too much visible area, empty rectangles had no foundation or frontage, and neighboring buildings did not share a courtyard, sidewalk, entrance or service plan. Density values were applied to individual candidates rather than to a district block template.

## Phase A correction

The residential expansion template now uses deterministic block centers, cluster offsets and a protected central park. A residential block contains a primary apartment/townhouse/mixed-use building plus side buildings; the center park is a real supplied 1774 × 887 RGBA isometric asset with a fountain, paths, trees, garden beds and pond. Park tiles are generated as a grove with five tree variants and path markings. The rest of the expandable chunk architecture remains intact.

This is an incremental quality correction, not a claim that every district is complete. Commercial, industrial, logistics, corporate and civic districts still need to be rebuilt against the same complete-block standard in later phases.

## Acceptance evidence

- `npm run typecheck` passes.
- `npm run build` passes.
- Seven world/layout tests pass.
- Browser captures were made at core and residential park zoom levels: `screenshots/latest-park.png` and `screenshots/latest-park-detail.png`.
- The supplied park asset is preserved at `assets/fountain-park.png` with its original 1774 × 887 dimensions.
