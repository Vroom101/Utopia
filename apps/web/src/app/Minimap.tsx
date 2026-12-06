import { useEffect, useMemo, useRef } from 'react';
import type { CameraApi } from './town/Town.tsx';
import type { TownMap } from './town/layout.ts';
import { seatColors } from './town/layout.ts';
import { project } from './town/art.ts';
import { fromMinimap, minimapLayout, toMinimap, viewportRect } from './model/minimap.ts';
import type { RetailPosition } from '../replay/retail-position.ts';

const BOX = { w: 184, h: 104 };
const TERRAIN: Record<string, string> = { water: '#3d7f8c', grass: '#8fb572', road: '#6c7168', field: '#c3b36b', park: '#6fa05a', rail: '#7b6a56' };

/** Compact minimap: static terrain, recorded sites/hub coloured by owner, and the live camera viewport. Click or drag to navigate. */
export function Minimap({ map, api, position }: { map: TownMap; api: CameraApi | null; position: () => RetailPosition }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const layout = useMemo(() => minimapLayout(map.width, map.height, BOX), [map]);
  const base = useMemo(() => {
    const layer = document.createElement('canvas');
    layer.width = BOX.w; layer.height = BOX.h;
    const g = layer.getContext('2d')!;
    for (const tile of map.tiles) {
      const [x, y] = project(tile);
      const p = toMinimap(layout, { x, y });
      g.fillStyle = TERRAIN[tile.terrain] ?? '#8fb572';
      g.fillRect(p.x - 2, p.y - 1, 4, 2.4);
    }
    return layer;
  }, [map, layout]);

  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const g = el.getContext('2d')!;
    let raf = 0;
    let lastKey = '';
    const draw = () => {
      raf = requestAnimationFrame(draw);
      if (document.hidden) return;
      const pos = position();
      const cam = api?.camera();
      const key = cam ? [cam.x, cam.y, cam.scale, cam.w, cam.h].map(Math.round).join() + '|' + pos.events.length : 'x';
      if (key === lastKey) return;
      lastKey = key;
      g.clearRect(0, 0, BOX.w, BOX.h);
      g.drawImage(base, 0, 0);
      const dot = (cell: { x: number; y: number }, color: string, r: number) => {
        const [x, y] = project(cell);
        const p = toMinimap(layout, { x, y });
        g.fillStyle = color; g.strokeStyle = '#173426'; g.lineWidth = 1;
        g.beginPath(); g.arc(p.x, p.y, r, 0, 6.3); g.fill(); g.stroke();
      };
      for (const site of map.sites) {
        const owner = pos.seats.find((s) => s.outlets.some((o) => o.outlet.channel === 'STORE' && o.outlet.siteId === site.id));
        dot(site, owner ? seatColors[Number(owner.seatId)]! : '#e7dfca', owner ? 3 : 2);
      }
      dot(map.hub, '#C4A15A', 3.2);
      if (cam) {
        const r = viewportRect(layout, cam, { w: cam.w, h: cam.h });
        g.strokeStyle = '#fff'; g.lineWidth = 2; g.strokeRect(r.x, r.y, r.w, r.h);
        g.strokeStyle = '#173426'; g.lineWidth = 1; g.strokeRect(r.x - 1, r.y - 1, r.w + 2, r.h + 2);
      }
    };
    draw();
    return () => cancelAnimationFrame(raf);
  }, [api, base, layout, map, position]);

  function navigate(event: React.PointerEvent<HTMLCanvasElement>) {
    if (!api || (event.type === 'pointermove' && event.buttons === 0)) return;
    const box = event.currentTarget.getBoundingClientRect();
    const px = { x: (event.clientX - box.left) * BOX.w / box.width, y: (event.clientY - box.top) * BOX.h / box.height };
    api.centerOn(fromMinimap(layout, px));
  }
  return <div className="minimap" role="group" aria-label="Minimap">
    <canvas ref={canvas} width={BOX.w} height={BOX.h} aria-label="Minimap — click or drag to move the camera"
      onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); navigate(e); }} onPointerMove={navigate} />
  </div>;
}
