#!/usr/bin/env python3
"""Packs the 16-cell building atlas used by the cleared public build from WebCity's Kenney-derived sprite atlas.
Usage: build_atlas.py <path-to-CuplexUser/simcity checkout> <output dir>. Deterministic; see provenance in manifest.json."""
import json, subprocess, sys
from pathlib import Path
from PIL import Image

KEYS = ['z:2:2:7:r0', 'z:1:2:2:r0', 'z:1:2:1:r0', 'z:1:2:0:r0', 'z:2:2:5:r0', 'z:1:2:0:r0', 'z:3:2:6:r0', 'z:1:1:5:r0',
        'b:7', 'b:13', 'b:8', 'z:1:1:4:r0', 'z:1:2:2:r0', 'b:3', 'b:4', 'b:5']
CELL = 256
src, out = Path(sys.argv[1]), Path(sys.argv[2])
manifest = json.loads((src / 'public/sprites/manifest.json').read_text())
pages = [Image.open(src / 'public' / p.lstrip('/')).convert('RGBA') for p in manifest['images']]
by_key = {}
for e in manifest['entries']:
    by_key.setdefault(e['key'], e)
sheet = Image.new('RGBA', (CELL * 4, CELL * 4), (0, 0, 0, 0))
for i, key in enumerate(KEYS):
    f = by_key[key]['frame']
    im = pages[by_key[key].get('page', 0)].crop((f['x'], f['y'], f['x'] + f['w'], f['y'] + f['h']))
    im = im.crop(im.getbbox())
    im.thumbnail((CELL - 8, CELL - 8), Image.LANCZOS)
    sheet.alpha_composite(im, ((i % 4) * CELL + (CELL - im.width) // 2, (i // 4) * CELL + CELL - 4 - im.height))
out.mkdir(parents=True, exist_ok=True)
sheet.save(out / 'buildings.png', optimize=True)
commit = subprocess.check_output(['git', '-C', str(src), 'rev-parse', 'HEAD'], text=True).strip()
(out / 'manifest.json').write_text(json.dumps({
    'source': 'https://github.com/CuplexUser/SimCity', 'commit': commit, 'sourceCodeLicense': 'MIT (Martin Dahl)',
    'artLicense': 'CC0 1.0 (Kenney City Kits, per upstream CREDITS.md; models re-rendered by the upstream Blender pipeline)',
    'cells': KEYS, 'cellPx': CELL}, indent=2) + '\n')
