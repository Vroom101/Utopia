// Geometry for the minimap. World coordinates are the renderer's own 40x20 dimetric projection
// (x = (tx - ty) * 20, y = (tx + ty) * 10); this module never changes that projection.
export interface Pt { x: number; y: number }
export interface Rect { x: number; y: number; w: number; h: number }
export interface Layout { scale: number; offsetX: number; offsetY: number; minX: number; minY: number; maxX: number; maxY: number }

export function worldExtent(tilesW: number, tilesH: number) {
  return { minX: -tilesH * 20, maxX: tilesW * 20, minY: 0, maxY: (tilesW + tilesH) * 10 };
}

export function minimapLayout(tilesW: number, tilesH: number, box: { w: number; h: number }, pad = 3): Layout {
  const e = worldExtent(tilesW, tilesH);
  const scale = Math.min((box.w - 2 * pad) / (e.maxX - e.minX), (box.h - 2 * pad) / (e.maxY - e.minY));
  return { ...e, scale,
    offsetX: (box.w - (e.maxX - e.minX) * scale) / 2 - e.minX * scale,
    offsetY: (box.h - (e.maxY - e.minY) * scale) / 2 - e.minY * scale };
}
export const toMinimap = (l: Layout, p: Pt): Pt => ({ x: p.x * l.scale + l.offsetX, y: p.y * l.scale + l.offsetY });
/** Inverse of toMinimap, clamped to the world so a click outside the diamond still lands inside the map. */
export function fromMinimap(l: Layout, p: Pt): Pt {
  const x = (p.x - l.offsetX) / l.scale; const y = (p.y - l.offsetY) / l.scale;
  return { x: Math.max(l.minX, Math.min(l.maxX, x)), y: Math.max(l.minY, Math.min(l.maxY, y)) };
}
/** Visible area of the camera (world.position = x,y; world.scale = scale) drawn in minimap pixels. */
export function viewportRect(l: Layout, cam: { x: number; y: number; scale: number }, view: { w: number; h: number }): Rect {
  const a = toMinimap(l, { x: -cam.x / cam.scale, y: -cam.y / cam.scale });
  const b = toMinimap(l, { x: (view.w - cam.x) / cam.scale, y: (view.h - cam.y) / cam.scale });
  return { x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y };
}
export const cameraCenteredOn = (world: Pt, scale: number, view: { w: number; h: number }): Pt =>
  ({ x: view.w / 2 - world.x * scale, y: view.h / 2 - world.y * scale });
