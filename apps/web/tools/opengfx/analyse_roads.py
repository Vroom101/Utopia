"""Documents how the road-tile connectivity table in export_atlas.py was measured: for each cell of
infrastructure/256/road_town_overlayalpha.png, sample asphalt-grey pixels at the four edge midpoints (NE=-y, SE=+x, SW=+y, NW=-x)."""
import sys, numpy as np
from PIL import Image
a = np.array(Image.open(sys.argv[1] + '/graphics/infrastructure/256/road_town_overlayalpha.png').convert('RGBA'))
def asphalt(p):
    r, g, b, al = [int(v) for v in p[:4]]
    return al > 200 and max(r, g, b) < 140 and abs(r - g) < 20 and abs(g - b) < 24
for i in range(23):
    c = a[:, 4 + 260 * i:4 + 260 * i + 256]
    ys = np.nonzero((~((c[:, :, 0] == 0) & (c[:, :, 1] == 0) & (c[:, :, 2] == 255)) & ~(c[:, :, :3] == 255).all(2)).sum(1) > 20)[0]
    if not len(ys): continue
    y0, th = ys.min(), ys.max() - ys.min() + 1
    s = ''
    for k, (fx, fy) in {'NE': (.77, .27), 'SE': (.77, .73), 'SW': (.23, .73), 'NW': (.23, .27)}.items():
        cx, cy = int(fx * 256), int(y0 + fy * th)
        s += k + ' ' if sum(asphalt(c[cy + dy, cx + dx]) for dx in range(-6, 7, 3) for dy in range(-4, 5, 2)) >= 10 else '-- '
    print(i, s)
