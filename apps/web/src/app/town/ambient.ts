import { Container, Graphics, Sprite, Texture } from 'pixi.js';
import { project } from './art.ts';

/** Decorative city life (freight train, chimney smoke). Nothing here is selectable or bound to replay entities. */

export const reduceMotion = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

export { cubicBezier, easeInOut, easeOut } from './easing.ts';

type Pair = [number, number];
const at = (x: number, y: number): Pair => project({ x, y });

/** An isometric box with its long side on the map x axis: top, south-west (+y) and front (+x) faces. */
function prism(g: Graphics, length: number, depth: number, lift: number, height: number, top: number, side: number, front: number) {
  const corner = (x: number, y: number, z: number): number[] => { const [px, py] = at(x, y); return [px, py - z]; };
  const [l, d] = [length / 2, depth / 2];
  g.poly([...corner(-l, d, lift), ...corner(l, d, lift), ...corner(l, d, lift + height), ...corner(-l, d, lift + height)]).fill(side);
  g.poly([...corner(l, -d, lift), ...corner(l, d, lift), ...corner(l, d, lift + height), ...corner(l, -d, lift + height)]).fill(front);
  g.poly([...corner(-l, -d, lift + height), ...corner(l, -d, lift + height), ...corner(l, d, lift + height), ...corner(-l, d, lift + height)]).fill(top);
}

/**
 * Freight line along the map's north-east edge (y = 0.5). The locomotive pulls RAW ore hoppers and PART containers, a nod
 * to the economy's supply chain; it carries no recorded cargo. Runs on a loop with a pause between passes.
 */
export function createTrain(ground: Graphics, objects: Container, mapWidth: number) {
  const RAIL_Y = 0.5, START = -10, END = mapWidth + 10;
  // Track: ballast, sleepers and two rails.
  ground.moveTo(...at(START, RAIL_Y - 0.28)).lineTo(...at(END, RAIL_Y - 0.28)).lineTo(...at(END, RAIL_Y + 0.28)).lineTo(...at(START, RAIL_Y + 0.28)).closePath().fill(0x8a7f6d);
  for (let x = START; x < END; x += 0.3) ground.moveTo(...at(x, RAIL_Y - 0.22)).lineTo(...at(x, RAIL_Y + 0.22)).stroke({ color: 0x5d4b38, width: 1.4 });
  for (const off of [-0.11, 0.11]) ground.moveTo(...at(START, RAIL_Y + off)).lineTo(...at(END, RAIL_Y + off)).stroke({ color: 0xc9ccd0, width: 0.9 });

  const cars: Container[] = [];
  const build = (draw: (g: Graphics) => void) => { const c = new Container(); const g = new Graphics(); draw(g); c.addChild(g); objects.addChild(c); cars.push(c); return c; };
  build((g) => {                                                                            // locomotive
    prism(g, 1.5, 0.42, 2, 9, 0x2f6b4f, 0x24543e, 0x1c4331);
    prism(g, 0.5, 0.4, 11, 6, 0xf3ead2, 0xd8cfb4, 0xc4ba9e);
    prism(g, 0.12, 0.12, 11, 5, 0x3a3a3a, 0x2a2a2a, 0x222222);
  });
  for (let i = 0; i < 6; i++) build((g) => i % 2 === 0
    ? prism(g, 1.2, 0.4, 2, 6, 0x6b5b4b, 0x5a4a3b, 0x4a3c30)                                  // RAW ore hopper
    : prism(g, 1.2, 0.4, 2, 8, [0xd8933a, 0x5295bc, 0xdf796e][i % 3]!, 0x3f6f8c, 0x34596f)); // PART container
  const SPACING = 1.35, SPEED = 2.2, PAUSE = 7;                                             // tiles, tiles/s, s
  let head = START, wait = 2;
  function place() {
    cars.forEach((car, i) => {
      const [x, y] = at(head - i * SPACING, RAIL_Y);
      car.position.set(x, y); car.zIndex = y + 4;
      car.visible = head - i * SPACING > START + 1 && head - i * SPACING < END - 1;
    });
  }
  place();
  return {
    tick(dt: number) {
      if (reduceMotion) return;
      if (wait > 0) { wait -= dt; return; }
      head += SPEED * dt;
      if (head - cars.length * SPACING > END) { head = START; wait = PAUSE; }
      place();
    },
  };
}

/**
 * Chimney smoke for IsoCity industry sprites. Puffs rise and drift on a linear clock (constant motion), growing and fading.
 * Reduced motion keeps the puffs but removes the drift: they fade in and out in place.
 */
export function createSmoke(objects: Container, texture: Texture) {
  const emitters: Array<{ sprite: Sprite; fx: number; fy: number; clock: number }> = [];
  const puffs: Array<{ sprite: Sprite; age: number; x: number; y: number; z: number }> = [];
  const LIFE = 3.4, EVERY = 0.55, RISE = 26, DRIFT = 12;
  return {
    /** fx/fy: the chimney tip as a fraction of the sprite's drawn bounds. */
    attach(sprite: Sprite, fx: number, fy: number) { emitters.push({ sprite, fx, fy, clock: Math.random() * EVERY }); },
    tick(dt: number) {
      for (const emitter of emitters) {
        const { sprite } = emitter;
        if (!sprite.visible || !sprite.renderable || sprite.alpha < 1) continue;   // nothing from hidden, culled or unfinished plots
        emitter.clock -= dt;
        if (emitter.clock > 0) continue;
        emitter.clock += EVERY;
        const left = sprite.x - sprite.width / 2, top = sprite.y - sprite.height * sprite.anchor.y;
        let puff = puffs.find((p) => p.age >= LIFE);
        if (!puff) {
          const s = new Sprite(texture); s.anchor.set(0.5); objects.addChild(s);
          puff = { sprite: s, age: LIFE, x: 0, y: 0, z: 0 }; puffs.push(puff);
        }
        Object.assign(puff, { age: 0, x: left + sprite.width * emitter.fx, y: top + sprite.height * emitter.fy, z: sprite.zIndex + 1 });
        puff.sprite.visible = true; puff.sprite.zIndex = puff.z;
      }
      for (const puff of puffs) {
        if (puff.age >= LIFE) { puff.sprite.visible = false; continue; }
        puff.age += dt;
        const t = Math.min(1, puff.age / LIFE);
        const moving = reduceMotion ? 0 : t;
        puff.sprite.position.set(puff.x + DRIFT * moving, puff.y - RISE * moving);
        puff.sprite.scale.set(reduceMotion ? 0.7 : 0.45 + 0.85 * t);
        puff.sprite.alpha = 0.7 * Math.min(1, t * 6) * (1 - t);
      }
    },
  };
}

export function puffTexture() {
  const surface = document.createElement('canvas');
  surface.width = surface.height = 24;
  const ctx = surface.getContext('2d')!;
  const gradient = ctx.createRadialGradient(12, 12, 0, 12, 12, 12);
  gradient.addColorStop(0, 'rgba(236,236,232,0.95)'); gradient.addColorStop(0.6, 'rgba(214,214,210,0.55)'); gradient.addColorStop(1, 'rgba(200,200,196,0)');
  ctx.fillStyle = gradient; ctx.fillRect(0, 0, 24, 24);
  return Texture.from(surface);
}
