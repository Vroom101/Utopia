import { Application, Graphics } from 'pixi.js';
import { useEffect, useRef } from 'react';
import type { Snapshot } from '../replay/index.ts';

// One colour per Seat; placeholder palette until the pixel-art pass.
export const SEAT_COLOURS = [0xe6492d, 0x2d8fe6, 0x3dbf5a, 0xe6b82d, 0x9b59d6, 0x2dc7c0] as const;

const TILE_W = 96;
const TILE_H = 48;

/** Draws a diamond (isometric) tile centred at (cx, cy). */
function tile(g: Graphics, cx: number, cy: number, colour: number, alpha: number): void {
  g.poly([cx, cy - TILE_H / 2, cx + TILE_W / 2, cy, cx, cy + TILE_H / 2, cx - TILE_W / 2, cy]).fill({ color: colour, alpha }).stroke({ width: 1, color: 0x222222 });
}

export function IsoCanvas({ snapshot }: { snapshot: Snapshot }) {
  const host = useRef<HTMLDivElement>(null);
  const app = useRef<Application | null>(null);
  const ready = useRef<Promise<void> | null>(null);

  useEffect(() => {
    const pixi = new Application();
    app.current = pixi;
    ready.current = pixi.init({ width: 640, height: 360, background: 0x1b2a1b, antialias: false }).then(() => {
      host.current?.appendChild(pixi.canvas);
    });
    return () => {
      void ready.current?.then(() => pixi.destroy(true));
    };
  }, []);

  useEffect(() => {
    void ready.current?.then(() => {
      const pixi = app.current;
      if (!pixi) return;
      pixi.stage.removeChildren();
      const g = new Graphics();
      // 3 x 2 grid of Seat plots, bankrupt Seats dimmed.
      snapshot.seats.forEach((seat, i) => {
        const col = i % 3;
        const row = Math.floor(i / 3);
        const cx = 320 + (col - row) * (TILE_W / 2) * 1.6;
        const cy = 110 + (col + row) * (TILE_H / 2) * 1.6;
        tile(g, cx, cy, SEAT_COLOURS[i] ?? 0x888888, seat.status === 'BANKRUPT' ? 0.3 : 1);
      });
      pixi.stage.addChild(g);
    });
  }, [snapshot]);

  return <div ref={host} />;
}
