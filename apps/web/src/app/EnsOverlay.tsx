import { useEffect, useRef } from 'react';
import type { CameraApi } from './town/Town.tsx';
import { project } from './town/art.ts';
import { seatColors } from './town/layout.ts';
import type { TownMap } from './town/layout.ts';
import type { RetailPosition } from '../replay/retail-position.ts';

/** Labels for genuinely associated ENS names, anchored to the recorded stores and hub that the Agent owns. */
export function EnsOverlay({ map, api, position, names, onPick }: {
  map: TownMap; api: CameraApi | null; position: () => RetailPosition; names: Record<string, string>; onPick?: (seat: string) => void;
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
      const wanted: { id: string; x: number; y: number; text: string; color: string; seat?: string }[] = [];
      el.style.display = cam.scale < 0.55 ? 'none' : '';
      for (const seat of pos.seats) {
        const ens = names[seat.seatId];
        if (!ens) continue;
        for (const o of seat.outlets) {
          if (o.outlet.channel !== 'STORE') continue;
          const site = map.sites.find((s) => s.id === (o.outlet as { siteId: string }).siteId);
          if (site) wanted.push({ id: seat.seatId + '/' + site.id, ...worldXY(site), text: ens, seat: seat.seatId, color: seatColors[Number(seat.seatId)]! });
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
        if (!node) { const button = document.createElement('button'); button.type = 'button'; node = button; node.dataset.id = label.id; node.className = 'ens-label'; el.appendChild(node); }
        node.textContent = label.text;
        if (label.seat) node.dataset.seat = label.seat; else delete node.dataset.seat;
        node.style.borderColor = label.color;
        node.style.transform = `translate(${label.x * cam.scale + cam.x}px, ${(label.y - 58) * cam.scale + cam.y}px) translate(-50%, -100%)`;
      }
      for (const node of [...el.children] as HTMLElement[]) if (!seen.has(node.dataset.id!)) node.remove();
    };
    draw();
    return () => { cancelAnimationFrame(raf); el.replaceChildren(); };
  }, [api, map, position, names]);
  return <div className="ens-overlay" ref={host} onClick={(e) => { const seat = (e.target as HTMLElement).closest<HTMLElement>('[data-seat]')?.dataset.seat; if (seat) onPick?.(seat); }} />;
}
const worldXY = (cell: { x: number; y: number }) => { const [x, y] = project(cell); return { x, y }; };

/** Clickable ENS City Hall label above the decorative civic landmark (parcel 'exchange'); no economic binding. */
export function HallLabel({ api, onOpen }: { api: CameraApi | null; onOpen: () => void }) {
  const node = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!api) return;
    let raf = 0;
    const hall = worldXY({ x: 39, y: 36 });
    const draw = () => {
      raf = requestAnimationFrame(draw);
      const cam = api.camera(), el = node.current;
      if (el) el.style.transform = `translate(${hall.x * cam.scale + cam.x}px, ${(hall.y - 96) * cam.scale + cam.y}px) translate(-50%, -100%)`;
    };
    draw();
    return () => cancelAnimationFrame(raf);
  }, [api]);
  return <button ref={node} type="button" className="hall-label" onClick={onOpen} aria-label="Open ENS City Hall">ENS City Hall · utopia.eth</button>;
}
