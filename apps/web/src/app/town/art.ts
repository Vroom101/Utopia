import { Texture } from 'pixi.js';
import type { BuildingKind, TownMap } from './layout.ts';
import type { Point } from '../../replay/purchase-animation.ts';
import archetypes from './BUILDING_ARCHETYPE_REGISTRY.json';

type Pair = [number, number];
const grass = ['#5fb34a', '#68b94f', '#62b04a', '#6ec054', '#5aab47'];
export const project = ({ x, y }: Point): Pair => [Math.round((x - y) * 20), Math.round((x + y) * 10)];
export const shore = '#315e63';

function canvas(width: number, height: number) {
  const surface = document.createElement('canvas');
  surface.width = width;
  surface.height = height;
  return surface;
}

function polygon(ctx: CanvasRenderingContext2D, points: Pair[], color: string) {
  ctx.fillStyle = color;
  ctx.beginPath();
  points.forEach(([x, y], index) => index === 0 ? ctx.moveTo(x, y) : ctx.lineTo(x, y));
  ctx.closePath();
  ctx.fill();
}

function rect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, color: string) {
  ctx.fillStyle = color;
  ctx.fillRect(x, y, w, h);
}

function tint(hex: string, amount: number) {
  const value = Number.parseInt(hex.slice(1), 16);
  return '#' + [16, 8, 0].map((shift) =>
    Math.max(0, Math.min(255, ((value >> shift) & 255) + amount)).toString(16).padStart(2, '0')).join('');
}

function asTexture(surface: HTMLCanvasElement) {
  const texture = Texture.from(surface);
  texture.source.scaleMode = 'linear';
  return texture;
}

// OpenGFX2 (GPL-2.0) sprite subset, see assets/opengfx2/. Builds define __OPENGFX__ as false to use the procedural fallback.
const openGfxEnabled = () => typeof __OPENGFX__ !== 'undefined' && __OPENGFX__;
const isoCityEnabled = () => typeof __ISOCITY__ !== 'undefined' && __ISOCITY__;
export const usingIsoCity = isoCityEnabled;
const kenneyEnabled = () => typeof __KENNEY__ === 'undefined' || __KENNEY__;
interface GfxManifest { terrain: { roads: Record<string, number>; roadColumns: number; grass: number }; trees: unknown[] }
interface OpenGfx { terrain: HTMLImageElement; van: HTMLImageElement; trees: HTMLImageElement | null; manifest: GfxManifest }
let gfx: OpenGfx | null = null;
export const usingOpenGfx = () => gfx !== null;
async function loadImage(name: string) {
  const image = new Image();
  image.decoding = 'async';
  image.src = new URL('../assets/opengfx2/' + name, import.meta.url).href;
  await image.decode();
  return image;
}
/** Loads the OpenGFX2 terrain, road, van and tree sprites. Resolves to null (procedural art) when disabled or unavailable. */
export async function loadOpenGfx(): Promise<OpenGfx | null> {
  if (!openGfxEnabled()) return gfx = null;
  try {
    const manifest = await (await fetch(new URL('../assets/opengfx2/manifest.json', import.meta.url).href)).json() as GfxManifest;
    const [terrain, van, trees] = await Promise.all([loadImage('terrain.png'), loadImage('van.png'),
      manifest.trees.length ? loadImage('trees.png') : Promise.resolve(null)]);
    return gfx = { terrain, van, trees, manifest };
  } catch { return gfx = null; }
}

/** Loads the building sprite atlas (4x4 cells) as display textures: OpenGFX2 when enabled, else the internal atlas preview. */
function atlasUrl(): string | null {
  if (openGfxEnabled()) return new URL('../assets/opengfx2/buildings.png', import.meta.url).href;
  if (isoCityEnabled()) return new URL('../assets/isocity/buildings.png', import.meta.url).href;
  if (kenneyEnabled()) return new URL('../assets/kenney-city/buildings.png', import.meta.url).href;
  // Public procedural builds define __CITY_ATLAS__ as false: no atlas is requested.
  if (typeof __CITY_ATLAS__ !== 'undefined' && !__CITY_ATLAS__) return null;
  return new URL('../assets/city-buildings.png', import.meta.url).href;
}
export async function cityBuildingTextures(): Promise<Texture[]> {
  const url = atlasUrl();
  if (!url) return [];
  const image = new Image();
  image.decoding = 'async';
  image.src = url;
  await image.decode();
  const cellWidth = image.naturalWidth / 4;
  const cellHeight = image.naturalHeight / 4;
  return Array.from({ length: 16 }, (_, index) => {
    const surface = canvas(cellWidth, cellHeight);
    const ctx = surface.getContext('2d')!;
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    const column = index % 4;
    const row = Math.floor(index / 4);
    ctx.drawImage(image, column * cellWidth, row * cellHeight, cellWidth, cellHeight, 0, 0, cellWidth, cellHeight);
    const pixels = ctx.getImageData(0, 0, surface.width, surface.height);
    let left = surface.width, top = surface.height, right = 0, bottom = 0;
    for (let offset = 3; offset < pixels.data.length; offset += 4) {
      if (pixels.data[offset]! < 80) pixels.data[offset] = 0;
      else {
        const pixel = (offset - 3) / 4, x = pixel % surface.width, y = Math.floor(pixel / surface.width);
        left = Math.min(left, x); right = Math.max(right, x); top = Math.min(top, y); bottom = Math.max(bottom, y);
      }
    }
    ctx.putImageData(pixels, 0, 0);
    if (left > right) return asTexture(surface);
    const trimmed = canvas(right - left + 1, bottom - top + 1);
    trimmed.getContext('2d')!.drawImage(surface, left, top, trimmed.width, trimmed.height, 0, 0, trimmed.width, trimmed.height);
    return asTexture(trimmed);
  });
}

/** Ambient traffic sprites (CC0/MIT WebCity cars): [variant][direction ne,se,sw,nw]. Empty when the cleared art is off. */
export async function loadCars(): Promise<Texture[][]> {
  if (!kenneyEnabled() || openGfxEnabled()) return [];
  try {
    const image = new Image();
    image.decoding = 'async';
    image.src = new URL('../assets/kenney-city/cars.png', import.meta.url).href;
    await image.decode();
    return Array.from({ length: 4 }, (_, v) => Array.from({ length: 4 }, (_, d) => {
      const surface = canvas(64, 56);
      surface.getContext('2d')!.drawImage(image, d * 64, v * 56, 64, 56, 0, 0, 64, 56);
      return asTexture(surface);
    }));
  } catch { return []; }
}

export function cityBuildingIndex(kind: BuildingKind, style: number): number | undefined {
  const variants: Partial<Record<BuildingKind, number[]>> = archetypes;
  const choices = variants[kind];
  return choices?.[Math.abs(style) % choices.length];
}

export function terrainTexture(map: TownMap) {
  const offsetX = map.height * 20;
  const offsetY = 12;
  const S = gfx ? 2 : 1;
  const surface = canvas((map.width + map.height) * 20 * S, ((map.width + map.height) * 10 + 27) * S);
  const ctx = surface.getContext('2d')!;
  ctx.scale(S, S);
  ctx.imageSmoothingQuality = 'high';
  ctx.translate(offsetX, offsetY);
  const terrain = new Map(map.tiles.map(tile => [tile.x + ',' + tile.y, tile.terrain]));
  for (const tile of map.tiles) {
    const [x, y] = project(tile);
    const point = (dx: number, dy: number): Pair => [x + (dx - dy) * 20, y + (dx + dy) * 10];
    const patch = (left: number, top: number, right: number, bottom: number, shade: string) =>
      polygon(ctx, [point(left, top), point(right, top), point(right, bottom), point(left, bottom)], shade);
    const color = tile.terrain === 'grass' ? '#6fae55' : tile.terrain === 'road' ? '#aeb4af'
      : tile.terrain === 'yard' ? '#949b96' : tile.terrain === 'parking' ? '#687678'
        : tile.terrain === 'plaza' ? '#c6c3b6' : '#b5bab3';
    const g = gfx;
    if (g && (tile.terrain === 'yard' || tile.terrain === 'parking')) {
      ctx.drawImage(g.terrain, 2 * 128, 0, 128, 64, x - 20.3, y - 10.2, 40.6, 20.4);
      continue;
    }
    if (g && tile.terrain !== 'yard' && tile.terrain !== 'parking') {
      // OpenGFX2 ground tile (128x64 cells), then the matching town-road overlay for road tiles.
      const draw = (column: number, row: number) => ctx.drawImage(g.terrain, column * 128, row * 64, 128, 64, x - 20.3, y - 10.2, 40.6, 20.4);
      draw(tile.variant % 7 === 0 ? 1 : 0, 0);
      if (tile.terrain === 'road') {
        const has = (dx: number, dy: number) => terrain.get((tile.x + dx) + ',' + (tile.y + dy)) === 'road';
        const mask = (has(0, -1) ? 1 : 0) | (has(1, 0) ? 2 : 0) | (has(0, 1) ? 4 : 0) | (has(-1, 0) ? 8 : 0);
        const index = g.manifest.terrain.roads[String(mask || 10)];
        if (index !== undefined) draw(index % g.manifest.terrain.roadColumns, 1 + Math.floor(index / g.manifest.terrain.roadColumns));
      }
      continue;
    }
    patch(-0.51, -0.51, 0.51, 0.51, tint(color, tile.variant % 3 - 1));
    if (tile.terrain === 'road') {
      const dirs = [[1,0], [0,1], [-1,0], [0,-1]] as const;
      const connected = dirs.map(([dx,dy]) => terrain.get((tile.x + dx) + ',' + (tile.y + dy)) === 'road');
      patch(-0.36, -0.36, 0.36, 0.36, '#515d65');
      if (connected[0]) patch(0, -0.36, 0.52, 0.36, '#515d65');
      if (connected[1]) patch(-0.36, 0, 0.36, 0.52, '#515d65');
      if (connected[2]) patch(-0.52, -0.36, 0, 0.36, '#515d65');
      if (connected[3]) patch(-0.36, -0.52, 0.36, 0, '#515d65');
      // Paint markings on straight runs, leaving clear junctions.
      if (connected[0] && connected[2] && !connected[1] && !connected[3]) patch(-0.2, -0.018, 0.2, 0.018, '#d7d1b2');
      if (connected[1] && connected[3] && !connected[0] && !connected[2]) patch(-0.018, -0.2, 0.018, 0.2, '#d7d1b2');
      if (connected.filter(Boolean).length > 2 && (tile.x + tile.y) % 3 === 0) for (const s of [-0.22,-0.08,0.06,0.20]) {
        patch(0.27, s, 0.43, s + 0.07, '#e0dfd1');
        patch(s, 0.27, s + 0.07, 0.43, '#e0dfd1');
      }
    } else if (tile.terrain === 'parking') {
      patch(-0.4, -0.4, 0.4, -0.37, '#c7c9ba');
      patch(-0.4, -0.4, -0.37, 0.4, '#c7c9ba');
      patch(0.37, -0.4, 0.4, 0.4, '#c7c9ba');
    } else if (tile.terrain === 'plaza' || tile.terrain === 'pavement') {
      ctx.strokeStyle = '#53615b15'; ctx.lineWidth = 0.5;
      ctx.beginPath(); ctx.moveTo(...point(-0.5,0.5)); ctx.lineTo(...point(0.5,0.5)); ctx.lineTo(...point(0.5,-0.5)); ctx.stroke();
    } else if (tile.terrain === 'grass' && tile.variant % 9 === 0) {
      patch(-0.1, -0.1, 0.1, 0.1, '#879c75');
    }
  }
  // Entrances have explicit paved approaches; the simulation does not use them
  // for customer distance or fulfilment fees.
  for (const lot of map.lots) {
    const half = lot.size / 2;
    const offset = lot.size % 2 === 0 ? 0.5 : 0;
    const x = lot.x - offset, y = lot.y - offset;
    const corners = [{x:x-half,y:y+half},{x:x+half,y:y+half},
      {x:x+half,y:y+half+0.14},{x:x-half,y:y+half+0.14}].map(project);
    polygon(ctx, corners, '#d6d5c9');
  }
  const texture = asTexture(surface);
  return { texture, x: -offsetX, y: -offsetY, scale: 1 / S };
}

interface BuildingOptions { kind: BuildingKind | 'home' | 'construction'; style: number; owner?: string }

/** Map pin marking a recorded business: Agent colour, white rim, Seat number (0-5, as in the Agent panels). 2x resolution. */
export function pinTexture(color: string, seat: number) {
  const surface = canvas(48, 66), ctx = surface.getContext('2d')!;
  ctx.scale(2, 2);
  const pin = () => { ctx.beginPath(); ctx.moveTo(12, 31); ctx.bezierCurveTo(9, 25, 2, 19, 2, 12); ctx.arc(12, 12, 10, Math.PI, 0); ctx.bezierCurveTo(22, 19, 15, 25, 12, 31); ctx.closePath(); };
  ctx.shadowColor = 'rgba(10,31,21,0.45)'; ctx.shadowBlur = 3; ctx.shadowOffsetY = 1.5;
  pin(); ctx.fillStyle = '#ffffff'; ctx.fill();
  ctx.shadowColor = 'transparent';
  ctx.save(); ctx.translate(12, 13.5); ctx.scale(0.8, 0.8); ctx.translate(-12, -13.5); pin(); ctx.fillStyle = color; ctx.fill(); ctx.restore();
  ctx.beginPath(); ctx.arc(12, 12, 6.2, 0, Math.PI * 2); ctx.fillStyle = '#ffffff'; ctx.fill();
  ctx.fillStyle = '#173426'; ctx.font = '700 9px system-ui, sans-serif'; ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
  ctx.fillText(String(seat), 12, 12.5);
  return asTexture(surface);
}
export function ownershipTexture(color: string, seat: number) {
  const surface = canvas(28, 16), ctx = surface.getContext('2d')!;
  ctx.fillStyle = '#1e2b34'; ctx.fillRect(0, 0, 28, 16);
  ctx.fillStyle = color; ctx.fillRect(1, 1, 5, 14);
  ctx.fillStyle = '#ffffff'; ctx.font = 'bold 11px system-ui'; ctx.textAlign = 'center';
  ctx.fillText(String(seat + 1), 17, 12);
  return asTexture(surface);
}

export function buildingCanvas({ kind, style, owner }: BuildingOptions) {
  const surface = canvas(76, 76);
  const ctx = surface.getContext('2d')!;
  const base = (x: number, y: number, z: number): Pair => [38 + Math.round((x - y) * 20), 61 + Math.round((x + y) * 10 - z)];
  const poly = (points: [number, number, number][], color: string) =>
    polygon(ctx, points.map(([x, y, z]) => base(x, y, z)), color);
  const floor = (w: number, d: number, z: number, color: string) =>
    poly([[-w, -d, z], [w, -d, z], [w, d, z], [-w, d, z]], color);

  function box(x1: number, y1: number, x2: number, y2: number, low: number, high: number, color: string) {
    poly([[x2, y1, high], [x2, y2, high], [x2, y2, low], [x2, y1, low]], tint(color, -21));
    poly([[x1, y2, high], [x2, y2, high], [x2, y2, low], [x1, y2, low]], color);
    poly([[x1, y1, high], [x2, y1, high], [x2, y2, high], [x1, y2, high]], tint(color, 19));
  }
  function front(x1: number, x2: number, y: number, bottom: number, top: number, color: string) {
    poly([[x1, y, top], [x2, y, top], [x2, y, bottom], [x1, y, bottom]], color);
  }
  function side(x: number, y1: number, y2: number, bottom: number, top: number, color: string) {
    poly([[x, y1, top], [x, y2, top], [x, y2, bottom], [x, y1, bottom]], color);
  }
  function window(x: number, width: number, y: number, bottom: number, top: number, large = false) {
    front(x - 0.04, x + width + 0.04, y, bottom - 1, top + 1, '#f1dcae');
    front(x, x + width, y, bottom, top, large ? '#274b50' : '#365b60');
    front(x, x + width * 0.32, y, bottom + 1, top, large ? '#79a7a1' : '#a9bbb0');
    if (large) front(x + width * 0.55, x + width * 0.68, y, bottom, top, '#efcb87');
  }
  function pitchedRoof(w: number, d: number, low: number, high: number, color: string, ridge: 'x' | 'y') {
    if (ridge === 'x') {
      poly([[-w, -d, low], [w, -d, low], [w, 0, high], [-w, 0, high]], tint(color, 14));
      poly([[-w, 0, high], [w, 0, high], [w, d, low], [-w, d, low]], color);
      poly([[w, -d, low], [w, 0, high], [w, d, low]], tint(color, -36));
      for (const band of [0.22, 0.47, 0.71]) {
        const z = high + (low - high) * band;
        front(-w, w, d * band, z - 1, z, tint(color, -15));
      }
    } else {
      poly([[-w, -d, low], [0, -d, high], [0, d, high], [-w, d, low]], tint(color, 18));
      poly([[0, -d, high], [w, -d, low], [w, d, low], [0, d, high]], tint(color, -9));
      poly([[-w, d, low], [0, d, high], [w, d, low]], color);
    }
  }

  floor(0.48, 0.47, 0, kind === 'home' ? '#a2ad75' : '#a7a38a');
  poly([[-0.30, -0.32, 0], [0.50, -0.32, 0], [0.51, 0.47, 0], [-0.24, 0.47, 0]], '#7e8c68');
  if (kind === 'construction') {
    floor(0.41, 0.40, 1, '#947d51');
    box(-0.29, -0.26, 0.31, 0.29, 1, 3, '#979684');
    for (const x of [-0.35, 0, 0.35]) box(x, 0.30, x + 0.047, 0.35, 2, 20, '#bb893e');
    front(-0.37, 0.40, 0.34, 8, 10, '#e2b752');
    front(-0.37, 0.40, 0.34, 17, 19, '#e2b752');
    box(-0.26, -0.21, -0.08, -0.05, 3, 8, '#bc9657');
    box(0.16, -0.08, 0.34, 0.09, 3, 10, '#a56c47');
    return surface;
  }

  if (kind === 'tower' || kind === 'office' || kind === 'apartment' || kind === 'civic' || kind === 'townhouse' || kind === 'hospital' || kind === 'school' || kind === 'museum' || kind === 'campus') {
    const palette = ['#91a9aa', '#b5b09b', '#90a8a4', '#c39c79', '#9b9eab', '#81a59a', '#d0ba8c', '#8797aa'];
    const wall = palette[style % palette.length]!;
    const civic = kind === 'civic' || kind === 'hospital' || kind === 'school' || kind === 'museum';
    const highRise = kind === 'office' || kind === 'tower' || kind === 'campus';
    const height = civic ? 32 + style % 3 * 3 : kind === 'townhouse' ? 20 + style % 4 * 2 : highRise ? [42, 52, 46, 57, 49, 39, 54, 44][style % 8]! : 29 + style % 5 * 3;
    const wide = civic ? 0.42 : kind === 'townhouse' ? 0.38 : 0.34 + style % 3 * 0.025;
    const depth = civic ? 0.39 : 0.32 + style % 2 * 0.025;
    const glass = kind === 'office' || kind === 'campus' || kind === 'tower' && style % 3 === 0;
    box(-wide, -depth, wide, depth, 0, height, glass ? '#66878a' : wall);
    for (let z = 5; z < height - 3; z += kind === 'apartment' ? 6 : 7) {
      if (kind === 'apartment' || kind === 'townhouse') {
        for (const x of [-0.25, -0.05, 0.15]) {
          window(x, 0.10, depth, z, z + 3);
          if ((z / 6 + style) % 2 === 0) front(x - 0.015, x + 0.115, depth + 0.018, z - 1, z, '#807f73');
        }
      } else {
        for (const x of [-0.25, -0.05, 0.15]) {
          if (glass) {
            front(x - 0.01, x + 0.105, depth + 0.012, z, z + 4, style % 2 ? '#9fc2bb' : '#b6c8bc');
            front(x + 0.04, x + 0.055, depth + 0.02, z, z + 4, '#637f82');
          } else window(x, 0.10, depth, z, z + 3);
        }
      }
      side(wide, -depth + 0.06, depth - 0.08, z, z + 3, '#5b7c7e');
      if ((kind === 'tower' || kind === 'campus') && style % 4 === 1) front(-wide, wide, depth + 0.016, z - 1, z, '#e3d6b2');
    }
    if (civic) {
      box(-0.34, -0.30, 0.34, 0.32, height, height + 3, tint(wall, -13));
      for (const x of [-0.26, -0.09, 0.08, 0.25]) front(x, x + 0.045, depth + 0.025, 2, height - 2, '#e4d9b9');
      box(-0.14, -0.12, 0.14, 0.12, height + 3, height + 10, '#b7aa8d');
    } else {
      const roof = kind === 'office' || kind === 'campus' ? '#657b76' : '#788776';
      box(-wide - 0.035, -depth - 0.03, wide + 0.035, depth + 0.03, height, height + 2, roof);
      if (style % 3 === 0) box(-0.13, -0.12, 0.12, 0.10, height + 2, height + 8, tint(wall, 13));
      if (style % 4 === 2) {
        box(-0.018, -0.018, 0.018, 0.018, height + 2, height + 15, '#5d6660');
        box(-0.19, -0.015, 0.19, 0.015, height + 11, height + 12, '#5d6660');
      }
    }
    return surface;
  }
  if (kind === 'home') {
    const walls = ['#e2c79b', '#e6d4a5', '#e3d5b4', '#caa98e', '#dfd6aa'];
    const roofs = ['#a95641', '#b97542', '#57746e', '#60788a', '#986c57', '#b7584b'];
    const width = 0.28 + (style % 3) * 0.027;
    const depth = 0.29;
    const height = 13 + style % 4 * 2;
    box(-width, -depth, width, depth, 0, height, walls[style % walls.length]!);
    front(-width, width, depth, 0, 3, '#9c967e');
    window(-width + 0.05, 0.16, depth, 6, 11);
    front(0.01, 0.16, depth, 0, 9, '#5f6856');
    front(0.02, 0.048, depth, 1, 8, '#8b9a7a');
    side(width, -0.16, 0.01, 6, 11, '#466368');
    pitchedRoof(width + 0.057, depth + 0.055, height, height + 8, roofs[style % roofs.length]!, style % 2 ? 'x' : 'y');
    if (style % 3 === 0) box(0.03, -0.12, 0.13, -0.02, height + 3, height + 12, '#b68465');
    if (style % 3 !== 1) {
      const [x, y] = base(-width, 0.41, 1);
      rect(ctx, x - 2, y - 4, 5, 4, '#456b4d');
      rect(ctx, x - 1, y - 4, 2, 1, '#dc9873');
    }
    return surface;
  }

  const color = owner ?? '#6d8a7c';
  if (kind === 'store') {
    const height = [25, 20, 19, 24, 27, 21][style % 6]!;
    const brick = ['#d5bb83', '#c6c6a7', '#d1c795', '#d59a82', '#bda8a1', '#e4cba1'][style % 6]!;
    box(-0.39, -0.34, 0.39, 0.37, 0, height, brick);
    side(0.39, -0.26, -0.04, 7, 15, '#4b6466');
    side(0.39, 0.04, 0.24, 6, 13, '#526b6b');
    if (style === 1 || style === 2 || style === 5) {
      pitchedRoof(0.43, 0.42, height, height + (style === 2 ? 11 : 7), tint(color, -21), style === 1 ? 'x' : 'y');
    } else {
      box(-0.43, -0.39, 0.43, 0.41, height - 2, height + 2, tint(color, -11));
      box(-0.30, -0.29, 0.31, 0.28, height + 1, height + 3, tint(brick, -17));
      if (style === 4) box(0.08, -0.17, 0.25, 0.05, height + 3, height + 7, '#a6a19b');
    }
    front(-0.36, 0.36, 0.37, 11, 17, tint(color, -24));
    front(-0.31, 0.31, 0.37, 13, 16, color);
    for (const mark of [-0.22, -0.11, 0, 0.11, 0.22]) front(mark, mark + 0.034, 0.37, 13, 15, '#f3e3b6');
    window(-0.31, 0.25, 0.37, 3, 10, true);
    window(0.10, 0.19, 0.37, 3, 10, true);
    front(-0.02, 0.076, 0.37, 0, 10, '#3d5250');
    if (style !== 0 && style !== 4) {
      for (let stripe = 0; stripe < 8; stripe++) {
        const x = -0.40 + stripe / 10;
        poly([[x, 0.36, 12], [x + 0.1, 0.36, 12], [x + 0.1, 0.51, 8], [x, 0.51, 8]],
          stripe % 2 ? '#f0ddad' : color);
      }
    } else {
      const [x, y] = base(0.37, 0.49, 1);
      rect(ctx, x - 2, y - 6, 4, 5, color);
      rect(ctx, x - 1, y - 5, 2, 1, '#f4dfab');
    }
    return surface;
  }
  if (kind === 'factory') {
    box(-0.40, -0.42, 0.37, 0.40, 0, 17, '#bd8e6e');
    for (const left of [-0.39, -0.13, 0.13]) {
      poly([[left, -0.42, 17], [left + 0.24, -0.42, 25], [left + 0.24, 0.41, 25], [left, 0.41, 17]], '#91978a');
      poly([[left, 0.41, 17], [left + 0.24, 0.41, 17], [left + 0.24, 0.41, 25]], tint(color, -8));
      window(left + 0.039, 0.15, 0.41, 7, 13);
    }
    for (const x of [0.17, -0.13]) {
      box(x, -0.38, x + 0.13, -0.25, 22, x > 0 ? 37 : 31, '#b37c60');
      const cap = x > 0 ? 37 : 31;
      box(x - 0.02, -0.40, x + 0.15, -0.23, cap - 3, cap, '#71665a');
    }
    front(-0.41, 0.37, 0.41, 2, 4, color);
    return surface;
  }


  if (kind === 'raw') {
    // RAW facility: open ore pit with stockpiles, a conveyor and a tall storage silo.
    floor(0.47, 0.46, 1, '#8c7a58');
    poly([[-0.34, -0.30, 1], [0.12, -0.30, 1], [0.12, 0.34, 1], [-0.34, 0.34, 1]], '#6f5f45');
    box(-0.32, 0.02, -0.08, 0.30, 1, 8, '#9d8a68');
    box(-0.25, 0.08, -0.12, 0.22, 8, 12, '#b3a07b');
    box(-0.30, -0.26, -0.14, -0.08, 1, 6, '#7b6c52');
    poly([[-0.1, -0.05, 9], [0.24, -0.2, 27], [0.24, -0.08, 27], [-0.1, 0.07, 9]], '#4f564f');
    poly([[-0.1, 0.07, 9], [0.24, -0.08, 27], [0.24, -0.08, 25], [-0.1, 0.07, 7]], '#6d746a');
    box(0.18, -0.36, 0.44, -0.10, 1, 30, '#cfc9b4');
    box(0.16, -0.38, 0.46, -0.08, 30, 34, tint(color, -12));
    for (const band of [8, 15, 22]) front(0.18, 0.44, -0.10, band, band + 1, '#a29d8a');
    front(-0.05, 0.40, 0.40, 3, 7, color);
    front(0.28, 0.36, 0.40, 0, 3, '#4f5c53');
    return surface;
  }
  if (kind === 'part') {
    // PART facility: sawtooth-roofed workshop with a gantry crane and a gear sign.
    box(-0.40, -0.38, 0.40, 0.38, 0, 12, '#d0c7ab');
    for (const left of [-0.40, -0.14, 0.12]) {
      poly([[left, -0.38, 12], [left, 0.38, 12], [left + 0.26, 0.38, 12], [left + 0.26, -0.38, 12]], '#9a9686');
      poly([[left, -0.38, 12], [left + 0.04, -0.38, 21], [left + 0.04, 0.38, 21], [left, 0.38, 12]], tint(color, 8));
      poly([[left + 0.04, 0.38, 21], [left + 0.26, 0.38, 12], [left, 0.38, 12]], tint(color, -18));
    }
    front(-0.34, 0.34, 0.38, 5, 10, '#375258');
    front(-0.30, -0.06, 0.38, 6, 9, '#8db4ae');
    front(0.02, 0.30, 0.38, 6, 9, '#8db4ae');
    box(0.30, -0.32, 0.34, -0.28, 12, 30, '#6d675c');
    box(-0.02, -0.33, 0.36, -0.29, 28, 31, '#6d675c');
    front(-0.38, 0.38, 0.40, 1, 3, color);
    const [gx, gy] = base(0.0, 0.40, 12);
    rect(ctx, gx - 4, gy - 3, 9, 3, '#f4e4b0');
    rect(ctx, gx - 1, gy - 6, 3, 9, '#f4e4b0');
    rect(ctx, gx - 2, gy - 2, 5, 1, color);
    return surface;
  }

  if (kind === 'parking') {
    floor(0.46, 0.44, 1, '#5d696b');
    for (const lane of [-0.30, -0.10, 0.10, 0.30]) {
      front(lane, lane + 0.025, 0.43, 2, 3, '#e8d9a7');
      front(lane, lane + 0.025, -0.43, 2, 3, '#e8d9a7');
    }
    box(-0.12, -0.16, 0.12, 0.16, 1, 8, '#71827e');
    box(-0.16, -0.19, 0.16, 0.19, 8, 10, '#8fa69d');
    for (const x of [-0.08, 0.03]) box(x, 0.20, x + 0.06, 0.27, 1, 4, '#c9d1ba');
    return surface;
  }

  const fulfilment = kind === 'fulfilment';
  const high = fulfilment ? 19 : 15;
  const siding = fulfilment ? '#ced3bd' : '#b7a98c';
  box(-0.42, -0.39, 0.42, 0.38, 0, high, siding);
  if (fulfilment) {
    box(-0.45, -0.42, 0.45, 0.42, high - 2, high + 1, tint(color, -11));
    box(-0.27, -0.21, 0.14, 0.13, high + 1, high + 3, '#708387');
    side(0.42, -0.30, 0.26, 8, 12, '#63828a');
  } else {
    pitchedRoof(0.45, 0.42, high, high + 8, tint(color, -17), 'x');
    for (const y of [-0.28, -0.08, 0.12]) side(0.42, y, y + 0.12, 7, 11, '#647474');
  }
  for (const x of [-0.34, 0.09]) {
    front(x, x + 0.25, 0.38, 1, 11, '#536862');
    for (const band of [3, 5, 7, 9]) front(x + 0.02, x + 0.23, 0.38, band, band + 1, '#889289');
  }
  front(-0.42, 0.42, 0.38, high - 4, high - 1, color);
  if (fulfilment) front(-0.02, 0.04, 0.38, high - 4, high - 1, '#f6dfad');
  return surface;
}

export const buildingTexture = (options: BuildingOptions) => asTexture(buildingCanvas(options));

export function treeTexture(variant: number) {
  if (gfx?.trees) {
    const count = gfx.manifest.trees.length, cell = gfx.trees.naturalWidth / count;
    const sprite = canvas(cell, gfx.trees.naturalHeight);
    sprite.getContext('2d')!.drawImage(gfx.trees, (variant % count) * cell, 0, cell, gfx.trees.naturalHeight, 0, 0, cell, gfx.trees.naturalHeight);
    return asTexture(sprite);
  }
  const surface = canvas(34, 44);
  const ctx = surface.getContext('2d')!;
  const colors = ['#4a7848', '#4b8158', '#648b4b', '#537048', '#7d9250'];
  const leaf = colors[variant % colors.length]!;
  polygon(ctx, [[7, 36], [21, 32], [29, 35], [19, 41]], '#5a8452');
  rect(ctx, 15, 24, 4, 15, '#786445');
  rect(ctx, 15, 24, 2, 15, '#9b8154');
  if (variant % 4 === 0) {
    for (const height of [26, 19, 12]) {
      polygon(ctx, [[17, height - 11], [29 - (26 - height) / 2, height + 5], [17, height + 8], [5 + (26 - height) / 2, height + 5]], leaf);
      polygon(ctx, [[17, height - 11], [17, height + 5], [7 + (26 - height) / 2, height + 3]], tint(leaf, 20));
    }
  } else {
    polygon(ctx, [[4, 21], [8, 13], [14, 13], [15, 7], [24, 9], [29, 15], [28, 25], [32, 29], [24, 34], [13, 34], [6, 29]], tint(leaf, -12));
    polygon(ctx, [[4, 20], [10, 13], [15, 13], [17, 8], [24, 9], [27, 15], [25, 23], [18, 27], [8, 26]], leaf);
    rect(ctx, 11, 16, 6, 2, tint(leaf, 26));
    rect(ctx, 7, 21, 5, 2, tint(leaf, 17));
    rect(ctx, 20, 12, 4, 2, tint(leaf, 13));
  }
  return asTexture(surface);
}

export function personTexture(outfit: number, pose: number) {
  const surface = canvas(13, 17);
  const ctx = surface.getContext('2d')!;
  const shirts = ['#f2c55f', '#e88765', '#e3ddad', '#6fa7bd', '#b188ae', '#f0a26b', '#6fa888'];
  const skin = ['#f0bb89', '#c99673', '#956750', '#e1a272'][outfit % 4]!;
  rect(ctx, 2, 14, 9, 2, '#4e694d');
  rect(ctx, 4, 8, 5, 4, shirts[outfit % shirts.length]!);
  rect(ctx, 3, 9, 1, 3, skin);
  rect(ctx, 9, 8 + (pose === 2 ? 2 : 0), 1, 3, skin);
  rect(ctx, 4, 3, 5, 5, skin);
  rect(ctx, 4, 2, 5, 2, outfit % 3 === 0 ? '#c99158' : '#514a3f');
  rect(ctx, 8, 5, 2, 1, skin);
  rect(ctx, pose === 1 ? 3 : 4, 12, 2, 3, '#354c49');
  rect(ctx, pose === 2 ? 8 : 7, 12, 2, pose === 1 ? 2 : 3, '#354c49');
  return asTexture(surface);
}

export function vanTexture(owner: string) {
  if (gfx) {
    const sprite = canvas(gfx.van.naturalWidth, gfx.van.naturalHeight);
    const c = sprite.getContext('2d')!;
    c.drawImage(gfx.van, 0, 0);
    c.globalCompositeOperation = 'source-atop';
    c.globalAlpha = 0.42; c.fillStyle = owner; c.fillRect(0, 0, sprite.width, sprite.height);
    return asTexture(sprite);
  }
  const surface = canvas(42, 28);
  const ctx = surface.getContext('2d')!;
  polygon(ctx, [[3, 17], [27, 11], [41, 20], [17, 26]], '#4c5a50');
  rect(ctx, 11, 16, 5, 7, '#263a3d');
  rect(ctx, 29, 15, 5, 7, '#263a3d');
  polygon(ctx, [[5, 10], [24, 3], [35, 8], [16, 16]], '#f4e4bb');
  polygon(ctx, [[5, 10], [16, 16], [16, 21], [5, 16]], '#bdb395');
  polygon(ctx, [[16, 16], [35, 8], [40, 13], [40, 17], [16, 22]], tint(owner, -10));
  polygon(ctx, [[17, 11], [27, 7], [32, 10], [22, 14]], '#557782');
  polygon(ctx, [[30, 9], [34, 8], [38, 13], [32, 15]], '#3f5d68');
  polygon(ctx, [[17, 16], [28, 12], [28, 14], [17, 18]], owner);
  rect(ctx, 36, 16, 3, 2, '#fce7a5');
  rect(ctx, 14, 19, 2, 2, '#d68064');
  return asTexture(surface);
}



/** Decorative hero-page ground: extends the grass beyond the Match map with a river, a bridge on an extended road and trees.
 *  Purely visual; it never touches map geometry, entities or simulation state. */
export function heroGroundTexture(map: TownMap, ext = 52) {
  const W = map.width, H = map.height;
  const offsetX = (H + ext) * 20, offsetY = ext * 20 + 14;
  const surface = canvas((W + H + 2 * ext) * 20, (W + H + 2 * ext) * 10 + 60);
  const ctx = surface.getContext('2d')!;
  ctx.translate(offsetX, offsetY);
  ctx.imageSmoothingQuality = 'high';
  let seed = 90210;
  const rand = () => (seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296;
  const g = gfx;
  const inMap = (x: number, y: number) => x >= 0 && y >= 0 && x < W && y < H;
  const riverX = (y: number) => W + 9 + 5 * Math.sin(y * 0.11) + 2.6 * Math.sin(y * 0.29 + 1);
  const roadRow = (() => {
    const edge = map.tiles.filter((t) => t.terrain === 'road' && t.x === W - 1).map((t) => t.y);
    return edge.length ? edge.reduce((a, b) => Math.abs(b - H / 2) < Math.abs(a - H / 2) ? b : a) : Math.round(H / 2);
  })();
  const kind = (x: number, y: number): 'water' | 'bank' | 'land' => {
    const d = Math.abs(x - riverX(y));
    return d < 2 ? 'water' : d < 2.9 ? 'bank' : 'land';
  };
  const at = (x: number, y: number): Pair => [(x - y) * 20, (x + y) * 10];
  const diamond = (x: number, y: number, scale: number, color: string) => {
    const [cx, cy] = at(x, y);
    polygon(ctx, [[cx, cy - 10 * scale], [cx + 20 * scale, cy], [cx, cy + 10 * scale], [cx - 20 * scale, cy]], color);
  };
  const tiles: Pair[] = [];
  for (let y = -ext; y < H + ext; y++) for (let x = -ext; x < W + ext; x++) if (!inMap(x, y)) tiles.push([x, y]);
  tiles.sort((a, b) => a[0] + a[1] - (b[0] + b[1]));
  for (const [x, y] of tiles) {
    const [cx, cy] = at(x, y);
    const variant = (x * 29 + y * 41 + x * y * 7) % 101;
    if (g) ctx.drawImage(g.terrain, (variant % 9 === 0 ? 1 : 0) * 128, 0, 128, 64, cx - 20.4, cy - 10.2, 40.8, 20.4);
    else diamond(x, y, 1.02, grass[variant % grass.length]!);
  }
  // soft rolling light and shade across the meadows
  ctx.save();
  const outer: Pair[] = [at(-ext, -ext), at(W + ext, -ext), at(W + ext, H + ext), at(-ext, H + ext)];
  ctx.beginPath(); outer.forEach(([x, y], i) => i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)); ctx.closePath(); ctx.clip();
  for (let i = 0; i < 90; i++) {
    const [px, py] = at(-ext + rand() * (W + 2 * ext), -ext + rand() * (H + 2 * ext));
    const r = 140 + rand() * 420, light = i % 2 === 0;
    const gradient = ctx.createRadialGradient(px, py, 0, px, py, r);
    gradient.addColorStop(0, light ? 'rgba(190,230,110,0.2)' : 'rgba(18,60,28,0.2)');
    gradient.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = gradient; ctx.fillRect(px - r, py - r, r * 2, r * 2);
  }
  ctx.restore();
  // River: smooth banks traced along the centre line instead of stepped tiles, so it matches the illustrated building art.
  const band = (half: number) => {
    const left: Pair[] = [], right: Pair[] = [];
    for (let y = -ext; y <= H + ext; y += 0.25) { left.push(at(riverX(y) - half, y)); right.push(at(riverX(y) + half, y)); }
    ctx.beginPath(); [...left, ...right.reverse()].forEach(([px, py], i) => i ? ctx.lineTo(px, py) : ctx.moveTo(px, py)); ctx.closePath();
  };
  ctx.save();
  ctx.beginPath(); outer.forEach(([x, y], i) => i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)); ctx.closePath(); ctx.clip();
  band(3.1); ctx.fillStyle = '#4f8f43'; ctx.fill();            // lush reeds along the banks
  band(2.55); ctx.fillStyle = '#c9b98a'; ctx.fill();           // sandy shore
  band(2.15); ctx.fillStyle = '#3f86ad'; ctx.fill();           // deep water edge
  band(1.6);
  const [wx0, wy0] = at(riverX(0) - 1.6, 0), [wx1, wy1] = at(riverX(0) + 1.6, 0);
  const water = ctx.createLinearGradient(wx0, wy0, wx1, wy1);
  water.addColorStop(0, '#5aa7cf'); water.addColorStop(0.5, '#79c0e0'); water.addColorStop(1, '#4f9bc4');
  ctx.fillStyle = water; ctx.fill();
  ctx.strokeStyle = '#ffffff'; ctx.lineWidth = 1.4; ctx.lineCap = 'round';
  for (let y = -ext + 1; y < H + ext; y += 2.3) {        // gentle current ripples
    const offset = Math.round(y * 7) % 3 - 1;
    const [ax, ay] = at(riverX(y) + offset * 0.5, y), [bx, by] = at(riverX(y + 0.8) + offset * 0.5, y + 0.8);
    ctx.globalAlpha = 0.3 + (Math.round(y * 13) % 5) / 14;
    ctx.beginPath(); ctx.moveTo(ax, ay); ctx.lineTo(bx, by); ctx.stroke();
  }
  ctx.restore();
  // extended road and bridge on the map's own road row
  for (let x = W; x < W + ext; x++) {
    const water = kind(x, roadRow) !== 'land';
    const [cx, cy] = at(x, roadRow);
    if (water) {
      diamond(x, roadRow, 1.0, '#8d8a80');
      ctx.strokeStyle = '#4d4a42'; ctx.lineWidth = 1.6;
      ctx.beginPath(); ctx.moveTo(cx, cy - 10); ctx.lineTo(cx + 20, cy); ctx.moveTo(cx, cy + 10); ctx.lineTo(cx - 20, cy); ctx.stroke();
      ctx.strokeStyle = '#d9d2bd'; ctx.lineWidth = 1;
      ctx.beginPath(); ctx.moveTo(cx - 20, cy - 3); ctx.lineTo(cx, cy - 13); ctx.lineTo(cx + 20, cy - 3); ctx.stroke();
    } else if (g) {
      ctx.drawImage(g.terrain, (g.manifest.terrain.roads['10']! % g.manifest.terrain.roadColumns) * 128,
        (1 + Math.floor(g.manifest.terrain.roads['10']! / g.manifest.terrain.roadColumns)) * 64, 128, 64, cx - 20.4, cy - 10.2, 40.8, 20.4);
    } else diamond(x, roadRow, 0.8, '#5a666d');
  }
  // forests: clustered trees, plus scattered singles
  const trees: Array<[number, number, number]> = [];
  const free = (x: number, y: number) => !inMap(x, y) && kind(x, y) === 'land' && !(Math.abs(y - roadRow) < 1.2 && x >= W);
  const clusters = Array.from({ length: 26 }, () => [-ext + rand() * (W + 2 * ext), -ext + rand() * (H + 2 * ext), 3 + rand() * 5] as const);
  for (const [cx0, cy0, radius] of clusters) for (let i = 0; i < 38; i++) {
    const a = rand() * 6.283, d = Math.sqrt(rand()) * radius;
    const x = cx0 + Math.cos(a) * d, y = cy0 + Math.sin(a) * d;
    if (free(Math.round(x), Math.round(y))) trees.push([x, y, Math.floor(rand() * 4)]);
  }
  for (let i = 0; i < 260; i++) {
    const x = -ext + rand() * (W + 2 * ext), y = -ext + rand() * (H + 2 * ext);
    if (free(Math.round(x), Math.round(y))) trees.push([x, y, Math.floor(rand() * 4)]);
  }
  trees.sort((a, b) => a[0] + a[1] - (b[0] + b[1]));
  for (const [x, y, variant] of trees) {
    const [px, py] = at(x, y);
    ctx.fillStyle = 'rgba(10,40,20,0.22)';
    ctx.beginPath(); ctx.ellipse(px + 3, py + 1, 9, 4, 0, 0, 6.283); ctx.fill();
    if (g?.trees) {
      const count = g.manifest.trees.length, cell = g.trees.naturalWidth / count, h = g.trees.naturalHeight;
      const scale = 0.55 + (variant % 3) * 0.12;
      ctx.drawImage(g.trees, (variant % count) * cell, 0, cell, h, px - cell * scale / 2, py - h * scale + 2, cell * scale, h * scale);
    } else {
      polygon(ctx, [[px, py - 30], [px + 11, py - 3], [px - 11, py - 3]], tint('#3f7a3e', (variant % 3) * 10 - 10));
      rect(ctx, px - 1.5, py - 4, 3, 5, '#6b5334');
    }
  }
  return { texture: asTexture(surface), x: -offsetX, y: -offsetY };
}
