"""Cut the finished (first-row) building sprites out of OpenGFX2 generated 32bpp sprite sheets.
Input sheets are produced by OpenGFX2's own graphics/towns/shapeproc.py (see build_subset.sh).
Transparent blue (0,0,255) is converted to alpha. Each sheet is a grid separated by 1px white lines;
row 0 holds the completed building, lower rows are construction stages (unused)."""
import sys
from PIL import Image
import numpy as np

def cells(path):
    im = Image.open(path).convert('RGBA')
    a = np.array(im)
    white = (a[:, :, 0] == 255) & (a[:, :, 1] == 255) & (a[:, :, 2] == 255) & (a[:, :, 3] == 255)
    cols = [x for x in range(a.shape[1]) if white[8:, x].mean() > 0.95]
    rows = [y for y in range(a.shape[0]) if white[y, :].mean() > 0.95]
    xs = [-1] + cols + [a.shape[1]]
    ys = [-1] + rows + [a.shape[0]]
    # first row only: skip the palette strip rows at the very top (they sit above the first separator row)
    y0, y1 = ys[0] + 1, ys[1]
    out = []
    for i in range(len(xs) - 1):
        x0, x1 = xs[i] + 1, xs[i + 1]
        if x1 - x0 < 40:
            continue
        cell = a[y0:y1, x0:x1].copy()
        cell[:8] = 0 if y0 == 0 else cell[:8]
        key = (cell[:, :, 0] == 0) & (cell[:, :, 1] == 0) & (cell[:, :, 2] == 255)
        cell[key] = 0
        ys_, xs_ = np.nonzero(cell[:, :, 3] > 40)
        if len(ys_) < 50:
            continue
        out.append(Image.fromarray(cell).crop((xs_.min(), ys_.min(), xs_.max() + 1, ys_.max() + 1)))
    return out

if __name__ == '__main__':
    for p in sys.argv[1:]:
        for i, c in enumerate(cells(p)):
            print(p, i, c.size)
