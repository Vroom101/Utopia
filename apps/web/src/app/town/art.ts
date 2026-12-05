import { Texture } from 'pixi.js';
import type { BuildingKind, TownMap } from './layout.ts';
import type { Point } from '../../replay/purchase-animation.ts';

type Pair = [number, number];
const grass = ['#6f9f5d', '#76a460', '#73a05b', '#7ba662', '#71a463'];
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

/** Loads the original isometric city-builder sprite atlas as downsampled display textures. */
export async function cityBuildingTextures(): Promise<Texture[]> {
  const image = new Image();
  image.decoding = 'async';
  image.src = new URL('../assets/city-buildings.png', import.meta.url).href;
  await image.decode();
  const cellWidth = image.naturalWidth / 4;
  const cellHeight = image.naturalHeight / 4;
  return Array.from({ length: 16 }, (_, index) => {
    const surface = canvas(128, 144);
    const ctx = surface.getContext('2d')!;
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    const column = index % 4;
    const row = Math.floor(index / 4);
    ctx.drawImage(image, column * cellWidth, row * cellHeight, cellWidth, cellHeight, 4, 2, 120, 132);
    const pixels = ctx.getImageData(0, 0, surface.width, surface.height);
    for (let offset = 3; offset < pixels.data.length; offset += 4) {
      if (pixels.data[offset]! < 34) pixels.data[offset] = 0;
    }
    ctx.putImageData(pixels, 0, 0);
    return asTexture(surface);
  });
}

export function cityBuildingIndex(kind: BuildingKind, style: number): number | undefined {
  const variants: Partial<Record<BuildingKind, number[]>> = {
    tower: [0, 1, 4, 5], office: [5, 13, 14, 0], apartment: [3, 2, 7], civic: [8],
    warehouse: [9, 11], factory: [10], fulfilment: [11], store: [6, 12, 13, 14], raw: [10], part: [9],
  };
  const choices = variants[kind];
  return choices?.[Math.abs(style) % choices.length];
}

export function terrainTexture(map: TownMap) {
  const offsetX = map.height * 20;
  const offsetY = 12;
  const surface = canvas((map.width + map.height) * 20, (map.width + map.height) * 10 + 27);
  const ctx = surface.getContext('2d')!;
  ctx.translate(offsetX, offsetY);
  const tiles = [...map.tiles].sort((a, b) => a.x + a.y - b.x - b.y);
  const terrain = new Map(tiles.map((tile) => [tile.x + ',' + tile.y, tile.terrain]));
  const directions = [[1, 0], [0, 1], [-1, 0], [0, -1]] as const;
  for (const tile of tiles) {
    const [x, y] = project(tile);
    const tileShape: Pair[] = [[x - 20, y], [x, y - 10], [x + 20, y], [x, y + 10]];
    const color = tile.terrain === 'water' ? shore : tile.terrain === 'field' ? '#aa9d58' : grass[tile.variant % grass.length]!;
    polygon(ctx, tileShape, color);
    if (tile.terrain === 'water') {
      rect(ctx, x - 7 + tile.variant % 8, y - 1, 5 + tile.variant % 6, 1, '#4b7777');
      if (tile.variant % 2) rect(ctx, x - 12, y + 3, 5, 1, '#3d6b6e');
      continue;
    }
    const east = terrain.get((tile.x + 1) + ',' + tile.y);
    const south = terrain.get(tile.x + ',' + (tile.y + 1));
    if (!east || east === 'water') {
      polygon(ctx, [[x + 20, y], [x, y + 10], [x, y + 15], [x + 20, y + 5]], '#857a4d');
      polygon(ctx, [[x + 20, y], [x, y + 10], [x, y + 12], [x + 20, y + 2]], '#b5ad72');
    }
    if (!south || south === 'water') {
      polygon(ctx, [[x - 20, y], [x, y + 10], [x, y + 15], [x - 20, y + 5]], '#626c45');
      polygon(ctx, [[x - 20, y], [x, y + 10], [x, y + 12], [x - 20, y + 2]], '#9c9d60');
    }

    if (tile.terrain === 'road' || tile.terrain === 'rail') {
      const point = (dx: number, dy: number): Pair => [
        x + Math.round((dx - dy) * 20), y + Math.round((dx + dy) * 10),
      ];
      const patch = (left: number, top: number, right: number, bottom: number, shade: string) =>
        polygon(ctx, [point(left, top), point(right, top), point(right, bottom), point(left, bottom)], shade);
      if (tile.terrain === 'rail') {
        patch(-0.51, -0.26, 0.51, 0.26, '#8c8c74');
        for (const x of [-0.42, -0.21, 0, 0.21, 0.42]) patch(x, -0.25, x + 0.045, 0.25, '#655747');
        patch(-0.51, -0.16, 0.51, -0.11, '#c1c4ae');
        patch(-0.51, 0.11, 0.51, 0.16, '#c1c4ae');
        continue;
      }
      patch(-0.47, -0.47, 0.47, 0.47, '#a5a58c');
      patch(-0.33, -0.33, 0.33, 0.33, '#646e66');
      const connected = directions.map(([dx, dy]) => terrain.get((tile.x + dx) + ',' + (tile.y + dy)) === 'road');
      if (connected[0]) patch(0, -0.33, 0.52, 0.33, '#626d66');
      if (connected[1]) patch(-0.33, 0, 0.33, 0.52, '#626d66');
      if (connected[2]) patch(-0.52, -0.33, 0, 0.33, '#626d66');
      if (connected[3]) patch(-0.33, -0.52, 0.33, 0, '#626d66');
      if (connected[0] && connected[2] && !connected[1]) patch(-0.14, -0.028, 0.13, 0.028, '#c7bb8b');
      if (connected[1] && connected[3] && !connected[0]) patch(-0.028, -0.14, 0.028, 0.13, '#c7bb8b');
      if (connected.every(Boolean)) {
        for (const gap of [-0.15, 0, 0.15]) {
          patch(0.30, gap, 0.43, gap + 0.05, '#d4c99e');
          patch(gap, 0.30, gap + 0.05, 0.43, '#d4c99e');
        }
      }
      if (connected[0] || connected[2]) {
        for (const start of [-0.30, -0.04, 0.22]) patch(start, -0.012, start + 0.12, 0.012, '#c8c09a');
      }
      if (connected[1] || connected[3]) {
        for (const start of [-0.30, -0.04, 0.22]) patch(-0.012, start, 0.012, start + 0.12, '#c8c09a');
      }
      continue;
    }
    for (let index = 0; index < 9; index++) {
      const dx = ((tile.variant * (index + 3) + 17 * index) % 28) - 14;
      const dy = ((tile.variant * 3 + 7 * index) % 13) - 6;
      if (Math.abs(dx) + Math.abs(dy) * 2 >= 18) continue;
      rect(ctx, x + dx, y + dy, index % 3 + 1, 1, tint(color, index % 2 ? 12 : -11));
    }
    if (tile.terrain === 'field') {
      for (const line of [-8, -4, 0, 4, 8]) {
        polygon(ctx, [[x + line - 6, y + 3], [x + line + 6, y - 3], [x + line + 7, y - 2], [x + line - 5, y + 4]], '#827c45');
      }
    }
    if (tile.terrain === 'park' && !tile.tree) {
      rect(ctx, x - 5, y + 1, 7, 1, '#d6bb79');
      rect(ctx, x - 2, y, 3, 1, '#f1a784');
      rect(ctx, x + 4, y - 2, 2, 1, '#dccd83');
    }
  }
  return { texture: asTexture(surface), x: -offsetX, y: -offsetY };
}

interface BuildingOptions { kind: BuildingKind | 'home' | 'construction'; style: number; owner?: string }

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

  if (kind === 'tower' || kind === 'office' || kind === 'apartment' || kind === 'civic') {
    const palette = ['#91a9aa', '#b5b09b', '#90a8a4', '#c39c79', '#9b9eab', '#81a59a', '#d0ba8c', '#8797aa'];
    const wall = palette[style % palette.length]!;
    const highRise = kind === 'office' || kind === 'tower';
    const height = kind === 'civic' ? 32 : highRise ? [42, 52, 46, 57, 49, 39, 54, 44][style % 8]! : 29 + style % 5 * 3;
    const wide = kind === 'civic' ? 0.42 : 0.34 + style % 3 * 0.025;
    const depth = kind === 'civic' ? 0.39 : 0.32 + style % 2 * 0.025;
    const glass = kind === 'office' || kind === 'tower' && style % 3 === 0;
    box(-wide, -depth, wide, depth, 0, height, glass ? '#66878a' : wall);
    for (let z = 5; z < height - 3; z += kind === 'apartment' ? 6 : 7) {
      if (kind === 'apartment') {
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
      if (kind === 'tower' && style % 4 === 1) front(-wide, wide, depth + 0.016, z - 1, z, '#e3d6b2');
    }
    if (kind === 'civic') {
      box(-0.34, -0.30, 0.34, 0.32, height, height + 3, tint(wall, -13));
      for (const x of [-0.26, -0.09, 0.08, 0.25]) front(x, x + 0.045, depth + 0.025, 2, height - 2, '#e4d9b9');
      box(-0.14, -0.12, 0.14, 0.12, height + 3, height + 10, '#b7aa8d');
    } else {
      const roof = kind === 'office' ? '#657b76' : '#788776';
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

