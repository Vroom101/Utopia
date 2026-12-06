#!/usr/bin/env python3
"""Export a small, cohesive subset of OpenGFX2 (High Def, 32bpp, 256px tiles) into Utopia's renderer atlases.

Usage: export_atlas.py <opengfx2 checkout root> <output dir>
Prerequisite: run tools/opengfx/build_subset.sh first (generates the building/tree sheets with OpenGFX2's own scripts).
Sprites are cut out unmodified (blue key -> alpha) and only resampled (Lanczos); no sprite is redrawn."""
import json, sys
from pathlib import Path
import numpy as np
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from extract_cells import cells

root, out = Path(sys.argv[1]) / 'graphics', Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)

def key_rgba(im):
    a = np.array(im.convert('RGBA'))
    k = ((a[:, :, 0] == 0) & (a[:, :, 1] == 0) & (a[:, :, 2] == 255)) | (a[:, :, :3] == 255).all(2)
    a[k] = 0
    return Image.fromarray(a)

def scaled(im, f):
    return im.resize((max(1, round(im.width * f)), max(1, round(im.height * f))), Image.LANCZOS)

# ---- buildings: 16 slots in the renderer's existing 4x4 atlas order (art.ts cityBuildingIndex) ----
T = 'towns/temperate/256/pygen/%s_32bpp.png'
I = 'industries/temperate/256/pygen/%s_32bpp.png'
slots = [  # (sheet, cell, role)
    (T % 'shopsandoffices', 5, 'glass skyscraper'), (T % 'shopsandoffices', 3, 'white tower'),
    (T % 'flats', 2, 'apartment block'), (T % 'flats', 1, 'apartment'),
    (T % 'shopsandoffices', 0, 'brick tower'), (T % '2x1_hotel', 0, 'hotel tower'),
    (T % 'shopsandoffices', 4, 'shop'), (T % 'flats', 0, 'apartment'),
    (I % 'bank', 0, 'civic exchange'), (I % 'coalmine', 3, 'warehouse'),
    (I % 'factory', 0, 'factory'), (I % 'coalmine', 4, 'logistics'),
    (T % 'shopsandoffices', 2, 'commercial'), (T % 'shopsandoffices', 1, 'commercial'),
    (T % 'theatreandcinema', 0, 'office'), (T % 'churches', 0, 'chapel'),
]
S, CW, CH = 0.75, 384, 320
atlas = Image.new('RGBA', (CW * 4, CH * 4), (0, 0, 0, 0))
meta = []
for i, (sheet, n, role) in enumerate(slots):
    sprite = scaled(cells(str(root / sheet))[n], S)
    assert sprite.width <= CW and sprite.height <= CH, (sheet, n, sprite.size)
    atlas.alpha_composite(sprite, ((i % 4) * CW + (CW - sprite.width) // 2, (i // 4) * CH + CH - sprite.height))
    meta.append({'slot': i, 'source': sheet.replace('/pygen', ''), 'cell': n, 'role': role})
atlas.save(out / 'buildings.png', optimize=True)

# ---- terrain: grass + town road tiles, scale 0.5 (128x64 per tile) ----
def tile(path, i):
    return key_rgba(Image.open(root / path).crop((4 + 260 * i, 4, 4 + 260 * i + 256, 4 + 128)))
TS = 0.5
def lighten(im, f=1.28):
    a = np.array(im).astype(float); a[:, :, :3] = np.minimum(255, a[:, :, :3] * f); return Image.fromarray(a.astype('uint8'))

grass = [tile('terrain/256/temperate_groundtiles_32bpp.png', 0), tile('terrain/256/temperate_groundtiles_rough_32bpp.png', 0),
         lighten(tile('terrain/256/general_concretetiles_32bpp.png', 0), 1.0)]  # index 2 = concrete (plazas, yards, pavements)
# connectivity measured from the sprites: NE=-y, SE=+x, SW=+y, NW=-x (derived by tools/opengfx/analyse_roads.py)
roads = {  # cell -> mask bits N=1(-y) E=2(+x) S=4(+y) W=8(-x)
    0: 2 | 8, 1: 1 | 4, 2: 15, 3: 1 | 2 | 8, 4: 1 | 4 | 8, 5: 2 | 4 | 8, 6: 1 | 2 | 4,
    7: 4 | 8, 8: 1 | 8, 9: 1 | 2, 10: 2 | 4, 11: 4, 12: 8, 13: 1, 14: 2,
}
terrain = Image.new('RGBA', (128 * 8, 64 * 3), (0, 0, 0, 0))
for i, g in enumerate(grass):
    terrain.alpha_composite(scaled(g, TS), (128 * i, 0))
road_tiles = {}
for k, (cell, mask) in enumerate(roads.items()):
    t = scaled(tile('infrastructure/256/road_town_overlayalpha.png', cell), TS)
    terrain.alpha_composite(t, (128 * (k % 8), 64 * (1 + k // 8)))
    road_tiles[mask] = k
terrain.save(out / 'terrain.png', optimize=True)

# ---- delivery van (closed lorry, 3/4 view) ----
lor = Image.open(root / 'vehicles/256/road_lorries_firstgeneration_32bpp.png').convert('RGBA')
a = np.array(lor)
white = (a[:, :, :3] == 255).all(2)
cols = [x for x in range(a.shape[1]) if white[:, x].mean() > 0.9]
rows = [y for y in range(a.shape[0]) if white[y, :].mean() > 0.9]
def seg(v, n):
    edges = [-1] + v + [n]
    return [(edges[i] + 1, edges[i + 1]) for i in range(len(edges) - 1) if edges[i + 1] - edges[i] > 20]
cs, rs = seg(cols, a.shape[1]), seg(rows, a.shape[0])
x0, x1 = cs[1]; y0, y1 = rs[1]
van = key_rgba(lor.crop((x0, y0, x1, y1)))
bb = van.getbbox(); van = scaled(van.crop(bb), 0.5)
van.save(out / 'van.png', optimize=True)

trees = []
tree_png = root / 'trees/256/pygen/temperate_32bpp.png'
if tree_png.exists():
    sheet_im = Image.open(tree_png).convert('RGBA')
    picks = []
    for col in (2, 3, 4, 5):  # mature broadleaf growth stages of the first row (180px cells, 4px grid offset)
        c = key_rgba(sheet_im.crop((4 + 184 * col, 4, 4 + 184 * col + 180, 4 + 320)))
        picks.append(scaled(c.crop(c.getbbox()), 0.4))
    sheet = Image.new('RGBA', (96 * len(picks), 150), (0, 0, 0, 0))
    for i, c in enumerate(picks):
        c.thumbnail((96, 150))
        sheet.alpha_composite(c, (96 * i + (96 - c.width) // 2, 150 - c.height))
    sheet.save(out / 'trees.png', optimize=True); trees = [{'i': i} for i in range(len(picks))]

(out / 'manifest.json').write_text(json.dumps({
    'upstream': 'https://github.com/OpenTTD/OpenGFX2', 'commit': 'e51dbe9556ca028356a01fb1848c34671daf91ae', 'license': 'GPL-2.0',
    'buildings': {'cell': [CW, CH], 'scale': S, 'slots': meta},
    'terrain': {'tile': [128, 64], 'grass': len(grass), 'roads': {str(m): k for m, k in road_tiles.items()}, 'roadColumns': 8},
    'van': {'size': list(van.size)}, 'trees': trees,
}, indent=1))
print('exported', [p.name for p in out.iterdir()])
