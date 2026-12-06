// Public deployment bundle: the city-buildings.png atlas has unconfirmed redistribution rights, so this build
// never references it and the renderer uses its original procedural building art instead.
import { build } from 'esbuild';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
await build({
  entryPoints: [resolve(root, 'src/app/main.tsx')], bundle: true, outfile: resolve(root, 'out/app.js'), format: 'esm',
  // Default public build: CC0 Kenney building sprites (assets/kenney-city) on procedural terrain. OPENGFX=1 rebuilds the preserved
  // OpenGFX2 checkpoint (GPL-2.0, licence compatibility unresolved, see assets/opengfx2/NOTICE.md); KENNEY=0 OPENGFX=0 is the all-procedural fallback.
  define: { __CITY_ATLAS__: 'false', __OPENGFX__: process.env.OPENGFX === '1' ? 'true' : 'false', __KENNEY__: process.env.KENNEY === '0' ? 'false' : 'true', __ISOCITY__: process.env.ISOCITY === '1' ? 'true' : 'false' }, minifySyntax: true,
});
