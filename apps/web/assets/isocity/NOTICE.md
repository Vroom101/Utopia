# IsoCity building illustrations (opt-in build only)

`buildings.png` is a 16-cell atlas packed by `tools/isocity/build_atlas.py` from the sprite sheets of
[amilich/isometric-city](https://github.com/amilich/isometric-city) (commit in `manifest.json`), with the red chroma-key background removed.

* Licence evidence: the repository `LICENSE` is MIT, Copyright 2025 amilich (`LICENSE-isometric-city-MIT.txt`).
* **NOT_VERIFIED:** upstream does not document the provenance of the illustrations (they appear to be generated artwork). The MIT repository
  licence is the only file-level evidence. Owner approval is required before this art ships publicly.
* It is therefore **excluded from the default public payload**; build with `pnpm build:public:isocity` and `ISOCITY=1 pnpm deploy:prepare`.
