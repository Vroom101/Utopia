#!/usr/bin/env python3
"""Packs a 16-cell building atlas from amilich/isometric-city sprite sheets (red chroma-key background removed).
Usage: build_atlas.py <isometric-city checkout> <output dir>. Provenance: see assets/isocity/NOTICE.md."""
import json, subprocess, sys
from pathlib import Path
from PIL import Image
import numpy as np
from scipy import ndimage

src, out = Path(sys.argv[1]), Path(sys.argv[2])
SHEETS = {'S': 'public/assets/sprites_red_water_new.png', 'D': 'public/assets/sprites_red_water_new_dense.png'}
# (sheet, row, col) per atlas cell; cell index -> roles are defined in src/app/town/art.ts cityBuildingIndex().
CELLS = [('D', 0, 2), ('D', 2, 0), ('S', 3, 1), ('S', 3, 3), ('D', 0, 3), ('D', 2, 1), ('S', 3, 4), ('S', 3, 2),
         ('S', 5, 2), ('S', 4, 1), ('S', 4, 4), ('S', 4, 3), ('S', 4, 0), ('D', 3, 2), ('D', 3, 1), ('S', 0, 4)]
CELL = 400
sheets = {k: Image.open(src / v).convert('RGB') for k, v in SHEETS.items()}

def key_red(im):
    a = np.asarray(im).astype(np.float32)
    r, g, b = a[..., 0], a[..., 1], a[..., 2]
    redness = r - np.maximum(g, b)            # background is strongly red; buildings rarely are
    alpha = np.clip(1.0 - (redness - 35) / 60.0, 0, 1)
    alpha[(r > 170) & (g < 70) & (b < 70)] = 0
    rgba = np.dstack([a, alpha * 255]).astype(np.uint8)
    # despill: pull residual red out of semi-transparent edge pixels
    edge = (alpha > 0) & ((alpha < 1) | (redness > 25))
    rgba[..., 0][edge] = np.minimum(rgba[..., 0][edge], np.maximum(rgba[..., 1][edge], rgba[..., 2][edge]))
    return Image.fromarray(rgba, 'RGBA')

sheet = Image.new('RGBA', (CELL * 4, CELL * 4), (0, 0, 0, 0))
for i, (name, row, col) in enumerate(CELLS):
    img = sheets[name]
    w, h = img.width / 5, img.height / 6
    crop = key_red(img.crop((round(col * w), round(row * h), round((col + 1) * w), round((row + 1) * h))))
    # Drop fragments of neighbouring sprites that bleed into this cell: keep the biggest blob and anything touching its dilation.
    alpha = np.asarray(crop.getchannel('A')) > 24
    labels, n = ndimage.label(ndimage.binary_dilation(alpha, iterations=2))
    if n > 1:
        sizes = ndimage.sum(alpha, labels, range(1, n + 1))
        keep = labels == (int(np.argmax(sizes)) + 1)
        arr = np.asarray(crop).copy(); arr[..., 3][~keep] = 0; crop = Image.fromarray(arr, 'RGBA')
    bb = crop.getchannel('A').point(lambda v: 255 if v > 24 else 0).getbbox()
    crop = crop.crop(bb)
    crop.thumbnail((CELL - 8, CELL - 8), Image.LANCZOS)
    sheet.alpha_composite(crop, ((i % 4) * CELL + (CELL - crop.width) // 2, (i // 4) * CELL + CELL - 4 - crop.height))
out.mkdir(parents=True, exist_ok=True)
sheet.save(out / 'buildings.png', optimize=True)
commit = subprocess.check_output(['git', '-C', str(src), 'rev-parse', 'HEAD'], text=True).strip()
(out / 'manifest.json').write_text(json.dumps({
    'source': 'https://github.com/amilich/isometric-city', 'commit': commit, 'sheets': SHEETS, 'cells': CELLS,
    'licence': 'MIT (repository LICENSE, Copyright 2025 amilich). Per-asset provenance of the illustrations is not documented upstream.'}, indent=2) + '\n')
