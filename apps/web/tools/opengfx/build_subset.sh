#!/usr/bin/env bash
# Rebuild assets/opengfx2 from the pinned OpenGFX2 commit. Needs: git, curl, python3 with pillow numpy scikit-image blend-modes tqdm.
set -euo pipefail
COMMIT=e51dbe9556ca028356a01fb1848c34671daf91ae
DEST=${1:-$HOME/opengfx2}
GIT_LFS_SKIP_SMUDGE=1 git clone https://github.com/OpenTTD/OpenGFX2 "$DEST"
git -C "$DEST" checkout "$COMMIT"
cd "$DEST/graphics"
# PNGs are Git LFS objects: fetch only what the subset needs.
grep -rl "git-lfs" towns industries trees vehicles infrastructure terrain/256 --include=*.png | \
  xargs -P 12 -I{} sh -c 'curl -sSf -o "{}.tmp" "https://media.githubusercontent.com/media/OpenTTD/OpenGFX2/'$COMMIT'/graphics/{}" && mv "{}.tmp" "{}"'
python3 - <<'PY'
import os, sys
sys.path.insert(0, '.')
from towns.shapeproc import buildings_shapeproc
from towns.baseshapeproc import buildings_baseshapeproc
from trees.shapeproc import tree_shapeproc
base = os.getcwd()
for kind in ('towns', 'industries'):
    p = os.path.join(base, kind, 'temperate', '256')
    buildings_shapeproc(4, 'temperate', False, p)
    buildings_baseshapeproc(4, 'temperate', False, p)
tree_shapeproc(os.path.join(base, 'trees', '256'), 4, False)
PY
cd - >/dev/null
python3 "$(dirname "$0")/export_atlas.py" "$DEST" "$(dirname "$0")/../../assets/opengfx2"
