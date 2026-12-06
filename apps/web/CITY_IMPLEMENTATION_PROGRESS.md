# City implementation progress

## Expandable metropolitan tranche — December 6, 2026

Implemented configurable bounds, deterministic extension parcels and district templates, viewport chunk creation/destruction, shared atlas variants, regional zoom and dynamic minimap bounds. The accepted floating UI is preserved. Default region is 144 × 144; the 72 × 72 economic presentation core keeps its coordinates. Tests and Chrome navigation/seek checks pass at 72, 144, 256 and 512.

The extension registry now selects among twelve decorative families: apartments, townhouses, offices, towers, campuses, civic buildings, hospitals, schools, museums, storefronts, warehouses and industrial/logistics facilities. District density and palette are seeded per parcel, so expansion is varied while repeat visits remain stable.

Each block center now emits a deterministic cluster of a primary building plus side structures and service buildings. Cluster offsets are district-specific: industrial districts use compact production yards, commercial districts use storefront frontage, corporate districts use tower campuses, and residential districts use townhouse/apartment groups.

The latest pass adds mixed-use, skyscraper, rowhouse and university families. Park templates now produce dense deterministic groves with five tree variants and light walking-path markings; residential edges receive sparse landscaped pockets. The browser capture at `screenshots/latest-park-detail.png` shows the park treatment.

Chrome software WebGL measured only 4–5 animation-frame samples per three-second window, with 544–644 ms mean intervals. This is poor interactive performance and is not accepted as a final performance result. At the same expansion camera, 256 and 512 both retained 683 sprites and 36 chunks. Full results are in WORLD_SCALABILITY_REPORT.md and screenshots/world-metrics.json.

The full requested project is **not complete**. Missing work includes full semantic asset manifests, modular buildings, production-facility allocation, production/manufacturing animations, continuous regional roads, richer low-detail views, unrestricted archetype extension, and performance optimization. Existing assets remain visibly repetitive in expanded districts. Current registry files are foundation schemas, not the complete proposed asset system.

## Implemented in the first foundation tranche

- 72 by 72 deterministic visual city, with independently mapped authoritative homes, sites, hub and customers.
- Seven district navigation targets and a civic landmark.
- Streets routed around economic building clearance; spaced decorative lots and park belts.
- District selector and accessible schematic minimap targets.
- Separate city-fit and default district camera modes; closer zoom available.
- Viewport sprite culling and economically mapped catchment boundaries.
- Regression checks for identity preservation, input immutability, mapping round trips, determinism and connected streets.

## Remaining work

- Six final reference buildings and complete modular, licensed asset manifest.
- Production/manufacturing assets bound to actual facility state (current industrial scenery is decorative).
- Actual road-following pedestrian/vehicle navigation, directional animation sheets, collision/occlusion refinement.
- Building-aware inspector expansion, dynamic ownership overlays, analytical page restructuring.
- Camera bounds, live minimap viewport polygon and measured performance report.
- Full replay state/animation regression review and acceptance review of visual quality.

Sponsor status must continue to come from supplied integration evidence. City landmarks are not evidence of Uniswap, ENSv2 or ParticleCS settlement qualification.

## V2 completed visual tranche

- Replaced isolated placement with a measured parcel masterplan and concentrated downtown.
- Scaled source-resolution building frames against lot footprints and corrected ground anchors.
- Replaced excess grass and floating-map edges with city paving, yards and planned landscape.
- Added replay-driven owner plaques and shared-site building presentation.
- Docked desktop HUD, inspector, replay strip and event history; retained responsive stacking.
- Added overlap/occupancy regression tests and native physical-store browser coverage.

See CITY_VISUAL_V2_REPORT.md for measurements and current limitations. Earlier notes about an unfinished modular art library and road-following animation still apply.
