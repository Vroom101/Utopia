# Expandable world architecture

`src/app/town/world.ts` owns visual configuration, seeded generation, visibility queries and district definitions. `buildMap` retains the economic mappings and the core plan; it never allocates a dense extended tile grid. `scene.ts` loads 16 × 16 chunks near the inverse-projected viewport, destroys distant graphics and sprites, and shares atlas textures. Coordinates and parcel IDs do not depend on world dimensions or chunk size.

Use `?world=72`, `?world=144`, `?world=256`, or `?world=512` to exercise configured worlds. Default is 144. Reset frames the original core; Fit town frames configured bounds. At very low zoom extended detail becomes terrain-only. The core still uses its existing fixed terrain texture and resident sprites. Converting that retained core to chunks, object pooling, asynchronous chunk scheduling, more detailed overview LOD and texture eviction remain work to do. This implementation does not establish unlimited-world performance.
