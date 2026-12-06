// Public deployment bundle: the city-buildings.png atlas has unconfirmed redistribution rights, so this build
// never references it and the renderer uses its original procedural building art instead.
import { build } from 'esbuild';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
await build({
  entryPoints: [resolve(root, 'src/app/main.tsx')], bundle: true, outfile: resolve(root, 'out/app.js'), format: 'esm',
  // OpenGFX2 sprites (GPL-2.0, see assets/opengfx2/NOTICE.md) are on by default; OPENGFX=0 builds the procedural fallback.
  define: { __CITY_ATLAS__: 'false', __OPENGFX__: process.env.OPENGFX === '0' ? 'false' : 'true' }, minifySyntax: true,
});
