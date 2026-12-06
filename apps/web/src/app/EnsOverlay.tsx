import { useEffect, useRef } from 'react';
import type { CameraApi } from './town/Town.tsx';
import { project } from './town/art.ts';
import { seatColors } from './town/layout.ts';
import type { TownMap } from './town/layout.ts';
import type { RetailPosition } from '../replay/retail-position.ts';

/** Labels for genuinely associated ENS names, anchored to the recorded stores and hub that the Agent owns. */
export function EnsOverlay({ map, api, position, names }: {
  map: TownMap; api: CameraApi | null; position: () => RetailPosition; names: Record<string, string>;
}) {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = host.current;
    if (!el || !api) return;
    let raf = 0;
    const draw = () => {
      raf = requestAnimationFrame(draw);
      const cam = api.camera();
      const pos = position();
      const wanted: { id: string; x: number; y: number; text: string; color: string }[] = [];
      for (const seat of pos.seats) {
        const ens = names[seat.seatId];
        if (!ens) continue;
        for (const o of seat.outlets) {
          if (o.outlet.channel !== 'STORE') continue;
          const site = map.sites.find((s) => s.id === (o.outlet as { siteId: string }).siteId);
          if (site) wanted.push({ id: seat.seatId + '/' + site.id, ...worldXY(site), text: ens, color: seatColors[Number(seat.seatId)]! });
        }
      }
      const hubSellers = pos.seats.filter((s) => names[s.seatId] && s.outlets.some((o) => o.outlet.channel === 'ONLINE'));
      if (hubSellers.length) {
        wanted.push({ id: 'hub', ...worldXY(map.hub), color: '#C4A15A',
          text: hubSellers.length > 2 ? `${names[hubSellers[0]!.seatId]} +${hubSellers.length - 1}` : hubSellers.map((s) => names[s.seatId]).join(' · ') });
      }
      const seen = new Set<string>();
      for (const label of wanted) {
        seen.add(label.id);
        let node = el.querySelector<HTMLElement>(`[data-id="${CSS.escape(label.id)}"]`);
        if (!node) { node = document.createElement('span'); node.dataset.id = label.id; node.className = 'ens-label'; el.appendChild(node); }
        node.textContent = label.text;
        node.style.borderColor = label.color;
        node.style.transform = `translate(${label.x * cam.scale + cam.x}px, ${(label.y - 58) * cam.scale + cam.y}px) translate(-50%, -100%)`;
      }
      for (const node of [...el.children] as HTMLElement[]) if (!seen.has(node.dataset.id!)) node.remove();
    };
    draw();
    return () => { cancelAnimationFrame(raf); el.replaceChildren(); };
  }, [api, map, position, names]);
  return <div className="ens-overlay" ref={host} aria-hidden="true" />;
}
const worldXY = (cell: { x: number; y: number }) => { const [x, y] = project(cell); return { x, y }; };
