import { Application, Container, Graphics, Sprite, Texture } from 'pixi.js';
import type { PurchaseFrame, Point } from '../../replay/purchase-animation.ts';
import type { RetailPosition } from '../../replay/retail-position.ts';
import { economicPoint, seatColors, storeKey, visualPoint } from './layout.ts';
import type { TownMap } from './layout.ts';
import { facilityPlotStates, FACILITY_ROLES as ROLES } from './facility-plots.ts';
import type { FacilityRole as Role, PlotState } from './facility-plots.ts';
import { createSmoke, createTrain, easeInOut, easeOut, puffTexture, reduceMotion } from './ambient.ts';
import { usingIsoCity, loadCars, heroGroundTexture, usingOpenGfx, loadOpenGfx, buildingTexture, cityBuildingIndex, cityBuildingTextures, ownershipTexture, personTexture, project, terrainTexture, treeTexture, vanTexture } from './art.ts';

const TINTS = [0xffd9c7, 0xc9e8ff, 0xfff0b8, 0xd6f0c2, 0xffc7d9, 0xe0d2ff, 0xffe0b0, 0xbff0e6, 0xffffff, 0xf4d3a8];
export type Selection = { kind: 'store' | 'npc' | 'site' | 'hub' | 'hall'; id: string };
export interface SceneFrame {
  state: RetailPosition; animation: PurchaseFrame | null; selected: Selection | null; catchmentRadius: number | null; customersVisible: boolean;
  ownershipVisible?: boolean; selectedSeat?: string;
}
type Renderable = { sprite: Sprite; x: number; y: number; width: number; height: number; selection?: Selection };

function positionOnRoute(route: readonly Point[], progress: number): { point: Point; facingLeft: boolean } {
  const distance = (a: Point, b: Point) => Math.hypot(b.x - a.x, b.y - a.y);
  const lengths = route.slice(1).map((point, index) => distance(route[index]!, point));
  let remaining = lengths.reduce((sum, value) => sum + value, 0) * progress;
  for (let index = 0; index < lengths.length; index++) {
    const length = lengths[index]!;
    if (remaining <= length || index === lengths.length - 1) {
      const a = route[index]!;
      const b = route[index + 1]!;
      const fraction = length ? Math.max(0, Math.min(1, remaining / length)) : 1;
      return {
        point: { x: a.x + (b.x - a.x) * fraction, y: a.y + (b.y - a.y) * fraction },
        facingLeft: project(b)[0] < project(a)[0],
      };
    }
    remaining -= length;
  }
  return { point: route[0]!, facingLeft: false };
}

function drawRoute(graphic: Graphics, route: readonly Point[], color: number) {
  const points = route.map(project);
  points.forEach(([x, y], index) => {
    if (index === 0) graphic.moveTo(x, y);
    else graphic.lineTo(x, y);
  });
  graphic.stroke({ width: 4, color: 0x364d43, alpha: 0.69 });
  for (let index = 1; index < points.length; index++) {
    const [x, y] = points[index - 1]!;
    const [endX, endY] = points[index]!;
    const length = Math.hypot(endX - x, endY - y);
    for (let step = 0; step < length; step += 7) {
      const t = step / length;
      graphic.rect(Math.round(x + (endX - x) * t) - 1, Math.round(y + (endY - y) * t) - 1, 3, 2);
    }
  }
  graphic.fill({ color, alpha: 0.95 });
  const [endX, endY] = points.at(-1)!;
  graphic.circle(endX, endY, 6).stroke({ width: 2, color });
}

const diamond = (center: Point, radius: number) => [
  { x: center.x + radius, y: center.y }, { x: center.x, y: center.y + radius },
  { x: center.x - radius, y: center.y }, { x: center.x, y: center.y - radius },
].flatMap((point) => project(visualPoint(point)));

export async function initScene(
  host: HTMLElement,
  map: TownMap,
  current: () => SceneFrame,
  onSelect: (selection: Selection | null) => void,
  onZoom: (zoom: number) => void,
  signal: AbortSignal,
  options: { hero?: boolean } = {},
) {
  const app = new Application();
  await app.init({ width: 1, height: 1, antialias: true, backgroundAlpha: 0, preference: 'webgl', powerPreference: 'low-power' });
  if (signal.aborted) {
    app.destroy({ removeView: true });
    return;
  }
  await loadOpenGfx();
  const cityArt = await cityBuildingTextures().catch(() => []);
  if (signal.aborted) {
    for (const texture of cityArt) texture.destroy(true);
    app.destroy({ removeView: true });
    return;
  }
  const surface = app.canvas;
  surface.setAttribute('aria-hidden', 'true');
  host.append(surface);
  const world = new Container();
  const ground = new Container();
  const objects = new Container({ sortableChildren: true });
  const marks = new Graphics();
  const overlay = new Graphics();
  const routes = new Graphics();
  app.stage.addChild(world);
  world.addChild(ground, overlay, routes, objects, marks);
  const textures = new Map<string, Texture>();
  const layers: Renderable[] = [];
  const people = new Map<string, Renderable>();
  const companies = new Map<string, Renderable>();
  const sites = new Map<string, Renderable>();
  cityArt.forEach((entry, index) => textures.set('city-art:' + index, entry));
  const terrain = terrainTexture(map);
  textures.set('terrain', terrain.texture);
  if (options.hero) {
    const surround = heroGroundTexture(map);
    textures.set('hero-ground', surround.texture);
    const sprite = new Sprite(surround.texture);
    sprite.position.set(surround.x, surround.y);
    ground.addChild(sprite);
  }
  const floor = new Sprite(terrain.texture);
  floor.position.set(terrain.x, terrain.y);
  floor.scale.set(terrain.scale);
  ground.addChild(floor);

  function texture(key: string, create: () => Texture) {
    const cached = textures.get(key);
    if (cached) return cached;
    const created = create();
    textures.set(key, created);
    return created;
  }
  function place(item: Renderable, point: Point, behind = 0) {
    const [x, y] = project(point);
    item.x = x;
    item.y = y;
    item.sprite.position.set(x, y);
    item.sprite.zIndex = y + behind;
  }
  function add(spriteTexture: Texture, point: Point, height = 76, width = 76, anchorY = 61 / 76, selection?: Selection, resizeTexture = false) {
    const sprite = new Sprite(spriteTexture);
    if (resizeTexture) { sprite.width = width; sprite.height = height; }
    sprite.anchor.set(0.5, anchorY);
    const item = { x: 0, y: 0, width, height, sprite, selection };
    place(item, point);
    objects.addChild(sprite);
    layers.push(item);
    return item;
  }
  function buildingArt(kind: Parameters<typeof cityBuildingIndex>[0], style: number) {
    const index = cityBuildingIndex(kind, style);
    return (index === undefined ? undefined : cityArt[index]) ?? texture(kind + ':' + style, () => buildingTexture({ kind, style }));
  }
  function sizeBuilding(item: Renderable, art: Texture, size: number) {
    // OpenGFX2 sprites keep their native scale (256px = one tile) so a one-tile building is not blown up to fill a large lot.
    const native = usingOpenGfx() && cityArt.length ? Math.max(1, art.width / 192 * 76 * 1.7) : Infinity;
    const width = Math.min(size * 40 * 0.94, native);
    let height = width * art.height / art.width;
    let drawWidth = width;
    // Tall towers keep a believable height instead of being stretched across a large lot.
    if (!usingOpenGfx() && cityArt.length && height > size * 62) { height = size * 62; drawWidth = height * art.width / art.height; }
    item.sprite.texture = art;
    item.sprite.width = drawWidth; item.sprite.height = height;
    // Put the centre of the ground diamond on the parcel anchor, not its tip.
    item.sprite.anchor.set(0.5, Math.max(0.45, 1 - size * 10 / height));
    item.width = drawWidth; item.height = height;
  }
  function addBuilding(kind: Parameters<typeof cityBuildingIndex>[0], style: number, point: Point, size: number, selection?: Selection) {
    const art = buildingArt(kind, style), item = add(art, point, 76, 76, 0.8, selection);
    sizeBuilding(item, art, size);
    item.sprite.zIndex += size * 10;
    // Cleared CC0 sprites are neutral; a deterministic pastel tint per parcel gives each block its own colour.
    if (!usingOpenGfx() && !usingIsoCity() && cityArt.length && kind !== 'civic') item.sprite.tint = TINTS[(Math.round(point.x * 7 + point.y * 13) % TINTS.length + TINTS.length) % TINTS.length]!;
    else if (kind === 'civic' && !usingIsoCity()) item.sprite.tint = 0xfff1c8;
    return item;
  }
  for (const tile of map.tiles) {
    if (tile.tree && tile.y > 1) add(texture('tree-' + tile.variant % 4, () => treeTexture(tile.variant % 4)), tile, 42, 30, 38 / 44, undefined, true);
  }
  for (const home of map.homes) {
    addBuilding('apartment', home.style, home, 2.7);
  }
  // ENS City Hall forecourt (IsoCity art): towers crowding the capitol give way to lawns and trees so the civic landmark reads
  // at a glance. Decorative only; scenery lots are presentation parcels with no economic binding.
  const HALL = { x: 39, y: 36 };
  const forecourt = (lot: { x: number; y: number; kind: string; id: string }) => usingIsoCity() && lot.id !== 'exchange' &&
    (lot.kind === 'tower' || lot.kind === 'office') && Math.abs(lot.x - HALL.x) <= 6 && Math.abs(lot.y - HALL.y) <= 5;
  const civic = new Graphics();
  // Recorded businesses sit on a ground pad in the owning Agent's colour (redrawn from replay state only).
  const pads = new Graphics();
  ground.addChild(civic, pads);
  const cell = (x: number, y: number, inset: number) => [
    project({ x: x - 0.5 + inset, y: y - 0.5 + inset }), project({ x: x + 0.5 - inset, y: y - 0.5 + inset }),
    project({ x: x + 0.5 - inset, y: y + 0.5 - inset }), project({ x: x - 0.5 + inset, y: y + 0.5 - inset })].flat();
  for (const lot of map.scenery) {
    if (!forecourt(lot)) continue;
    const low = -Math.floor(lot.size / 2);
    for (let dy = 0; dy < lot.size; dy++) for (let dx = 0; dx < lot.size; dx++) {
      const x = lot.x + low + dx, y = lot.y + low + dy;
      civic.poly(cell(x, y, -0.01)).fill(0x72b552);
      if ((x * 7 + y * 13) % 6 === 0) add(texture('tree-' + (x + y) % 4, () => treeTexture((x + y) % 4)), { x, y }, 42, 30, 38 / 44, undefined, true);
    }
  }
  if (usingIsoCity()) {
    // ENS-blue banners flank the capitol steps.
    for (const [dx, dy] of [[3.1, -1.4], [-1.4, 3.1]] as const) {
      const [x, y] = project({ x: HALL.x + dx, y: HALL.y + dy });
      const banner = new Graphics();
      banner.rect(-0.8, -34, 1.6, 34).fill(0xd8d4c6);
      banner.poly([0.8, -34, 13, -30, 0.8, -25]).fill(0x5298ff).stroke({ color: 0x1f4f9a, width: 0.6 });
      banner.position.set(x, y); banner.zIndex = y + 60;
      objects.addChild(banner);
    }
  }
  for (const lot of map.scenery) {
    if (forecourt(lot)) continue;
    const halfCell = lot.size % 2 === 0 ? 0.5 : 0;
    // The civic exchange parcel is decorative; it is selectable only as the ENS City Hall landmark and carries no economic binding.
    addBuilding(lot.kind, lot.style, { x: lot.x - halfCell, y: lot.y - halfCell }, lot.size - 0.2, lot.id === 'exchange' ? { kind: 'hall', id: 'city-hall' } : undefined);
  }
  // Service yards are cut into 3x3 plots. The plots nearest the city centre are facility plots that grow with the recorded
  // FACILITY_BUILT / FACILITY_ACTIVATED totals per role (RAW/PART industry west, logistics east). The replay records no location
  // for a facility, so plots carry no Agent colour or selection: the count is genuine, the position is illustrative.
  const yard = new Set(map.tiles.filter((t) => t.terrain === 'yard' || t.terrain === 'parking').map((t) => t.x + ',' + t.y));
  const used = new Set<string>();
  const blocks: Point[] = [];
  for (let y = 0; y < map.height; y++) for (let x = 0; x < map.width; x++) {
    const block = [0, 1, 2].flatMap((dy) => [0, 1, 2].map((dx) => (x + dx) + ',' + (y + dy)));
    if (!block.every((key) => yard.has(key) && !used.has(key))) continue;
    block.forEach((key) => used.add(key));
    blocks.push({ x: x + 1, y: y + 1 });
  }
  const centre = { x: map.width / 2, y: map.height / 2 };
  blocks.sort((a, b) => Math.hypot(a.x - centre.x, a.y - centre.y) - Math.hypot(b.x - centre.x, b.y - centre.y));
  const PLOTS_PER_ROLE = 4;
  const plots = new Map<Role, Renderable[]>(ROLES.map((role) => [role, []]));
  const roleArt = (role: Role) => usingIsoCity() && cityArt.length
    ? cityArt[role === 'Producer' ? 10 : role === 'Manufacturer' ? 11 : 9]!
    : buildingArt(role === 'Producer' ? 'raw' : role === 'Manufacturer' ? 'factory' : 'warehouse', 0);
  const reserved = new Set<Point>();
  for (const role of ROLES) {
    const west = role !== 'Trader';
    for (const block of blocks.filter((b) => (b.x < centre.x) === west && !reserved.has(b)).slice(0, PLOTS_PER_ROLE)) {
      reserved.add(block);
      const item = add(roleArt(role), block, 76, 76, 0.8);
      sizeBuilding(item, roleArt(role), 2.8);
      item.sprite.zIndex += 28;
      item.sprite.visible = false;
      plots.get(role)!.push(item);
    }
  }
  // Remaining yard plots (IsoCity art only) hold the town's background industry, present from turn 0.
  if (usingIsoCity() && cityArt.length) {
    let n = 0;
    for (const block of blocks) {
      if (reserved.has(block)) continue;
      const choices = block.x < centre.x ? [10, 11, 9] : [9, 14, 11];
      const art = cityArt[choices[n++ % choices.length]!]!;
      const item = add(art, block, 76, 76, 0.8);
      sizeBuilding(item, art, 2.8);
      item.sprite.zIndex += 28;
    }
  }
  const scaffold = texture('scaffold', () => buildingTexture({ kind: 'construction', style: 0 }));
  // Construction animation: a building rises out of its plot when the replay opens it (skipped for reduced motion).
  const rising = new Map<Sprite, { start: number; scaleY: number; alpha: number }>();
  function rise(item: Renderable) {
    rising.set(item.sprite, { start: performance.now(), scaleY: item.sprite.scale.y, alpha: item.sprite.alpha });
  }
  function animateRising() {
    const now = performance.now();
    for (const [sprite, a] of rising) {
      // A building rises from its foundation (strong ease-out, 600ms); reduced motion keeps only the opacity fade.
      const t = Math.min(1, (now - a.start) / (reduceMotion ? 300 : 600)), ease = easeOut(t);
      sprite.scale.y = reduceMotion ? a.scaleY : a.scaleY * (0.3 + 0.7 * ease);
      sprite.alpha = a.alpha * (reduceMotion ? t : Math.min(1, t * 3));
      if (t >= 1) { sprite.scale.y = a.scaleY; sprite.alpha = a.alpha; rising.delete(sprite); }
    }
  }
  const plotState = new Map<Renderable, PlotState>();
  function growFacilities(state: RetailPosition, animate: boolean) {
    const states = facilityPlotStates(state.seats, PLOTS_PER_ROLE);
    for (const role of ROLES) {
      plots.get(role)!.forEach((item, index) => {
        const next = states[role][index]!;
        if (plotState.get(item) === next) return;
        plotState.set(item, next);
        item.sprite.visible = next !== 'empty';
        if (next === 'empty') return;
        rising.delete(item.sprite);
        // IsoCity: a facility under construction is a pale outline of the building it will become.
        const ghost = next === 'pending' && usingIsoCity() && cityArt.length > 0;
        sizeBuilding(item, next === 'active' || ghost ? roleArt(role) : scaffold, 2.8);
        item.sprite.tint = ghost ? 0xb8c4c8 : 0xffffff;
        item.sprite.alpha = ghost ? 0.5 : 1;
        if (animate) rise(item);
      });
    }
    host.dataset.facilityPlots = ROLES.map((role) => role + ':' + plots.get(role)!.filter((p) => plotState.get(p) === 'active').length).join(',');
  }
  const siteMarker = new Graphics();
  for (const site of map.sites) {
    siteMarker.clear().poly([-48, 0, 0, -24, 48, 0, 0, 24]).fill(0xaaa18a).stroke({ color: 0xdfc48d, width: 1.5 });
    const marker = texture('site-marker', () => app.renderer.generateTexture({ target: siteMarker, resolution: 1 }));
    sites.set(site.id, add(marker, site, 48, 96, 0.5, { kind: 'site', id: site.id }));
    seatColors.forEach((color, seat) => {
      const id = storeKey(String(seat), site.id);
      const plaque = texture('owner:' + seat, () => ownershipTexture(color, seat));
      const store = add(plaque, site, 16, 28, 0.5, { kind: 'store', id });
      store.sprite.visible = false;
      companies.set(id, store);
    });
  }
  siteMarker.destroy();
  const hub = addBuilding('fulfilment', 1, map.hub, 2.7, { kind: 'hub', id: 'ONLINE' });
  const onlineOwners = seatColors.map((color, seat) => {
    const item = add(texture('owner:' + seat, () => ownershipTexture(color, seat)), map.hub, 16, 28, 0.5, { kind: 'hub', id: 'ONLINE' });
    const offset = (seat % 3 - 1) * 0.75;
    place(item, { x: map.hub.x + offset + 1.1 + Math.floor(seat / 3) * 0.45,
      y: map.hub.y - offset + 1.1 + Math.floor(seat / 3) * 0.45 }, 100);
    item.sprite.visible = false;
    return item;
  });
  for (const npc of map.people) {
    const person = add(texture('person-' + npc.outfit + ':0', () => personTexture(npc.outfit, 0)), npc,
      10, 7, 14 / 17, { kind: 'npc', id: npc.id }, true);
    people.set(npc.id, person);
  }
  // Ambient traffic: decorative cars that drive along the existing road tiles. They carry no selection or economic meaning.
  const carArt = await loadCars();
  const roads = new Set(map.tiles.filter((tile) => tile.terrain === 'road').map((tile) => tile.x + ',' + tile.y));
  const isRoad = (x: number, y: number) => roads.has(x + ',' + y);
  const STEPS: Array<[number, number]> = [[0, -1], [1, 0], [0, 1], [-1, 0]]; // ne, se, sw, nw on screen
  const cars: Array<{ item: Renderable; x: number; y: number; dir: number; variant: number; t: number; speed: number; ox: number; oy: number; fromOx: number; fromOy: number }> = [];
  const junction = (x: number, y: number) => STEPS.filter(([dx, dy]) => isRoad(x + dx, y + dy)).length > 2;
  if (carArt.length && roads.size) {
    const list = [...roads].map((key) => key.split(',').map(Number) as [number, number]);
    let seed = 7;
    const rnd = () => (seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296;
    for (let i = 0; i < Math.min(26, Math.floor(list.length / 40)); i++) {
      const [x, y] = list[Math.floor(rnd() * list.length)]!;
      const dir = STEPS.findIndex(([dx, dy]) => isRoad(x + dx, y + dy));
      if (dir < 0) continue;
      const variant = i % 4;
      const item = add(carArt[variant]![dir]!, { x, y }, 40, 46, 0.62, undefined, true);
      const [sx, sy] = STEPS[dir]!;
      cars.push({ item, x, y, dir, variant, t: rnd(), speed: 0.9 + rnd() * 0.8, ox: -sy * 0.16, oy: sx * 0.16, fromOx: -sy * 0.16, fromOy: sx * 0.16 });
    }
  }
  function driveCars(dt: number) {
    for (const car of cars) {
      // Ease off approaching a junction and pull away after it, instead of a constant speed through crossings.
      const near = junction(car.x + STEPS[car.dir]![0], car.y + STEPS[car.dir]![1]) ? car.t : junction(car.x, car.y) ? 1 - car.t : 0;
      car.t += car.speed * dt * (1 - 0.45 * near);
      while (car.t >= 1) {
        car.t -= 1;
        car.fromOx = car.ox; car.fromOy = car.oy;
        const [dx, dy] = STEPS[car.dir]!;
        car.x += dx; car.y += dy;
        const options = [car.dir, (car.dir + 1) % 4, (car.dir + 3) % 4].filter((d) => isRoad(car.x + STEPS[d]![0], car.y + STEPS[d]![1]));
        const straight = options.includes(car.dir);
        car.dir = options.length === 0 ? (car.dir + 2) % 4 : straight && Math.random() > 0.3 ? car.dir : options[Math.floor(Math.random() * options.length)]!;
        car.item.sprite.texture = carArt[car.variant]![car.dir]!;
        car.item.sprite.width = 46; car.item.sprite.height = 40;
      }
      const [dx, dy] = STEPS[car.dir]!;
      // Drive on the right-hand side of the road; after a turn, glide into the new lane rather than jumping.
      const lane = 0.16, blend = easeInOut(Math.min(1, car.t / 0.6));
      car.ox = car.fromOx + (-dy * lane - car.fromOx) * blend; car.oy = car.fromOy + (dx * lane - car.fromOy) * blend;
      place(car.item, { x: car.x + dx * car.t + car.ox, y: car.y + dy * car.t + car.oy }, 2);
    }
  }
  // Ambient pedestrians stroll the pavements beside roads. They are not the recorded customers (those stay at their homes
  // and are selectable); walkers carry no selection and no economic meaning.
  const sidewalk = new Set(map.tiles.filter((t) => t.terrain === 'pavement' && STEPS.some(([dx, dy]) => isRoad(t.x + dx, t.y + dy))).map((t) => t.x + ',' + t.y));
  const onWalk = (x: number, y: number) => sidewalk.has(x + ',' + y);
  const walkers: Array<{ item: Renderable; x: number; y: number; dir: number; t: number; speed: number; outfit: number; stride: number; side: number; pose: number }> = [];
  {
    const list = [...sidewalk].map((key) => key.split(',').map(Number) as [number, number]);
    let seed = 41;
    const rnd = () => (seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296;
    for (let i = 0; i < Math.min(60, Math.floor(list.length / 25)); i++) {
      const [x, y] = list[Math.floor(rnd() * list.length)]!;
      const dir = STEPS.findIndex(([dx, dy]) => onWalk(x + dx, y + dy));
      if (dir < 0) continue;
      const outfit = Math.floor(rnd() * 12);
      const item = add(texture('person-' + outfit + ':0', () => personTexture(outfit, 0)), { x, y }, 10, 7, 14 / 17, undefined, true);
      walkers.push({ item, x, y, dir, t: rnd(), speed: 0.35 + rnd() * 0.25, outfit, stride: rnd(), side: rnd() * 0.5 - 0.25, pose: 0 });
    }
  }
  function walk(dt: number) {
    for (const w of walkers) {
      w.t += w.speed * dt;
      w.stride += w.speed * dt * 4;                    // two steps per tile
      while (w.t >= 1) {
        w.t -= 1;
        const [dx, dy] = STEPS[w.dir]!;
        w.x += dx; w.y += dy;
        const options = [w.dir, (w.dir + 1) % 4, (w.dir + 3) % 4].filter((d) => onWalk(w.x + STEPS[d]![0], w.y + STEPS[d]![1]));
        w.dir = options.length === 0 ? (w.dir + 2) % 4 : options.includes(w.dir) && Math.random() > 0.25 ? w.dir : options[Math.floor(Math.random() * options.length)]!;
      }
      const [dx, dy] = STEPS[w.dir]!;
      const pose = 1 + Math.floor(w.stride) % 2;
      if (pose !== w.pose) { w.pose = pose; w.item.sprite.texture = texture('person-' + w.outfit + ':' + pose, () => personTexture(w.outfit, pose)); }
      w.item.sprite.scale.x = (dx - dy < 0 ? -1 : 1) * w.item.width / w.item.sprite.texture.width;
      w.item.sprite.scale.y = w.item.height / w.item.sprite.texture.height;
      place(w.item, { x: w.x + dx * w.t - dy * w.side, y: w.y + dy * w.t + dx * w.side }, 1);
    }
  }
  const rail = new Graphics();
  ground.addChild(rail);
  const train = createTrain(rail, objects, map.width);
  textures.set('smoke-puff', puffTexture());
  const smoke = createSmoke(objects, textures.get('smoke-puff')!);
  if (usingIsoCity() && cityArt.length) {
    // Chimney tips per illustrated industry sprite (fractions of the drawn sprite): refinery (10) and part works (11).
    const chimneys = new Map<Texture, Array<[number, number]>>([[cityArt[10]!, [[0.74, 0.03], [0.8, 0.05]]], [cityArt[11]!, [[0.83, 0.03]]]]);
    for (const item of layers) for (const [fx, fy] of chimneys.get(item.sprite.texture) ?? []) smoke.attach(item.sprite, fx, fy);
  }
  const vehicle = add(texture('van:0', () => vanTexture(seatColors[0])), map.hub, 16, 26, 20 / 28, undefined, true);
  vehicle.sprite.visible = false;
  let fit = 1;
  let width = 0;
  let height = 0;
  // Keep city blocks readable as the display-only map grows.
  const defaultZoom = () => width < 520 ? 3.4 : 1.9;
  let zoom = defaultZoom();
  let firstResize = true;
  function setZoom(next: number, pivotX = width / 2, pivotY = height / 2) {
    const before = world.scale.x;
    zoom = Math.max(0.7, Math.min(9, next));
    world.scale.set(zoom * fit);
    const change = world.scale.x / before;
    world.position.set(pivotX - (pivotX - world.x) * change, pivotY - (pivotY - world.y) * change);
    onZoom(Math.round(zoom * 100));
  }
  function reset() {
    zoom = defaultZoom();
    world.scale.set(zoom * fit);
    world.position.set(width / 2 - (map.width - map.height) * 10 * fit * zoom,
      (height - (map.width + map.height - 2) * 10 * fit * zoom) / 2 + 7 * fit * zoom);
    onZoom(Math.round(zoom * 100));
  }
  function focusPoint(point: Point, nextZoom = width < 520 ? 3.8 : 2.6) {
    setZoom(nextZoom);
    const [x, y] = project(point);
    world.position.set(width / 2 - x * world.scale.x, height / 2 - y * world.scale.y);
  }
  function fitCity() {
    reset();
    setZoom(1);
  }
  function resize() {
    const oldWidth = width;
    const oldHeight = height;
    width = host.clientWidth;
    height = host.clientHeight;
    if (!width || !height) return;
    const oldFit = fit;
    const margin = width < 520 ? 14 : 44;
    fit = Math.min((width - margin) / ((map.width + map.height) * 20), (height - margin) / ((map.width + map.height) * 10));
    app.renderer.resize(width, height);
    if (firstResize) reset();
    else {
      const scaleChange = fit / oldFit;
      world.scale.set(zoom * fit);
      world.position.set(width / 2 + (world.x - oldWidth / 2) * scaleChange,
        height / 2 + (world.y - oldHeight / 2) * scaleChange);
    }

    firstResize = false;
  }
  const observer = new ResizeObserver(resize);
  observer.observe(host);
  resize();
  // Pointer Events cover mouse, pen and touch. One pointer pans or taps; two pointers pinch-zoom and pan together.
  let press: { id: number; x: number; y: number; mapX: number; mapY: number; moved: boolean } | undefined;
  const pointers = new Map<number, Point>();
  let pinch: { distance: number; centerX: number; centerY: number } | undefined;
  const pinchState = () => {
    const [a, b] = [...pointers.values()];
    return { distance: Math.hypot(a!.x - b!.x, a!.y - b!.y) || 1, centerX: (a!.x + b!.x) / 2, centerY: (a!.y + b!.y) / 2 };
  };
  function endPointer(event: PointerEvent) {
    pointers.delete(event.pointerId);
    if (pointers.size < 2) pinch = undefined;
    if (press?.id === event.pointerId) press = undefined;
    if (!pointers.size) delete host.dataset.dragging;
  }
  host.addEventListener('pointerdown', (event) => {
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    host.focus({ preventScroll: true });
    host.setPointerCapture(event.pointerId);
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (pointers.size === 1) {
      press = { id: event.pointerId, x: event.clientX, y: event.clientY, mapX: world.x, mapY: world.y, moved: false };
    } else if (pointers.size === 2) {
      if (press) press.moved = true;
      pinch = pinchState();
      host.dataset.dragging = 'true';
    }
  }, { signal });
  host.addEventListener('pointermove', (event) => {
    if (!pointers.has(event.pointerId)) return;
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (pinch && pointers.size >= 2) {
      const next = pinchState();
      const bounds = host.getBoundingClientRect();
      setZoom(zoom * next.distance / pinch.distance, next.centerX - bounds.left, next.centerY - bounds.top);
      world.position.set(world.x + next.centerX - pinch.centerX, world.y + next.centerY - pinch.centerY);
      pinch = next;
      return;
    }
    if (!press || event.pointerId !== press.id) return;
    const dx = event.clientX - press.x;
    const dy = event.clientY - press.y;
    if (!press.moved && Math.hypot(dx, dy) < 7) return;
    press.moved = true;
    host.dataset.dragging = 'true';
    world.position.set(press.mapX + dx, press.mapY + dy);
  }, { signal });
  host.addEventListener('pointerup', (event) => {
    if (press && event.pointerId === press.id && !press.moved && pointers.size === 1) {
      const bounds = host.getBoundingClientRect();
      const x = (event.clientX - bounds.left - world.x) / world.scale.x;
      const y = (event.clientY - bounds.top - world.y) / world.scale.y;
      const slop = event.pointerType === 'touch' ? 8 : 0;
      const found = layers.filter((item) => item.selection && item.sprite.visible &&
        Math.abs(x - item.x) < item.width / 2 + slop && y >= item.y - item.height * item.sprite.anchor.y - slop &&
        y <= item.y + item.height * (1 - item.sprite.anchor.y) + slop)
        .sort((a, b) => b.sprite.zIndex - a.sprite.zIndex || Number(a.selection?.kind !== 'npc') - Number(b.selection?.kind !== 'npc'));
      onSelect(found[0]?.selection ?? null);
    }
    endPointer(event);
  }, { signal });
  host.addEventListener('pointercancel', endPointer, { signal });
  host.addEventListener('lostpointercapture', endPointer, { signal });
  host.addEventListener('wheel', (event) => {
    event.preventDefault();
    const bounds = host.getBoundingClientRect();
    setZoom(zoom * Math.exp(-Math.sign(event.deltaY) * 0.16), event.clientX - bounds.left, event.clientY - bounds.top);
  }, { signal, passive: false });
  host.addEventListener('keydown', (event) => {
    const movement: Record<string, [number, number]> = { ArrowLeft: [42, 0], ArrowRight: [-42, 0], ArrowUp: [0, 42], ArrowDown: [0, -42] };
    const pan = movement[event.key];
    if (pan) world.position.set(world.x + pan[0], world.y + pan[1]);
    else if (event.key === '+' || event.key === '=') setZoom(zoom * 1.2);
    else if (event.key === '-') setZoom(zoom / 1.2);
    else if (event.key.toLowerCase() === 'r') fitCity();
    else return;
    event.preventDefault();
  }, { signal });

  let last: SceneFrame | undefined;
  function pin(x: number, y: number, color: number) {
    marks.poly([x - 5, y - 6, x + 5, y - 6, x, y + 1]).fill(color).stroke({ color: 0x34473b, width: 1 });
  }
  function parcel(x: number, y: number, color: number) {
    marks.roundRect(x - 10, y - 29, 20, 16, 3).fill(0x263d35).stroke({ color, width: 1 });
    marks.rect(x - 5, y - 25, 10, 8).fill(color);
    marks.rect(x - 1, y - 25, 2, 8).fill(0x846747);
  }
  function selectedItem(selection: Selection) {
    switch (selection.kind) {
      case 'store': return companies.get(selection.id);
      case 'site': return sites.get(selection.id);
      case 'npc': return people.get(selection.id);
      case 'hub': return hub;
      case 'hall': return undefined;
    }
  }
  const siteState = new Map<string, string>();
  function draw() {
    animateRising();
    const dt = Math.min(app.ticker.deltaMS, 80) / 1000;
    // Reduced motion: traffic, walkers and the train hold still; smoke fades in place and buildings fade rather than rise.
    if (!reduceMotion) { if (cars.length) driveCars(dt); walk(dt); train.tick(dt); }
    smoke.tick(dt);
    const frame = current();
    host.dataset.cameraX = String(Math.round(world.x));
    host.dataset.cameraY = String(Math.round(world.y));
    // Pixi culls display objects against the camera without changing entity state.
    for (const item of layers) {
      const x = world.x + item.x * world.scale.x;
      const y = world.y + item.y * world.scale.y;
      const margin = Math.max(item.width, item.height) * world.scale.x;
      item.sprite.renderable = x >= -margin && x <= width + margin && y >= -margin && y <= height + margin;
    }
    if (last?.state === frame.state && last?.animation === frame.animation && last?.selected === frame.selected &&
        last?.catchmentRadius === frame.catchmentRadius && last?.customersVisible === frame.customersVisible &&
        last?.ownershipVisible === frame.ownershipVisible && last?.selectedSeat === frame.selectedSeat) return;
    const { state, animation, selected } = frame;
    host.dataset.occupiedSites = String(map.sites.filter(site => state.seats.some(s =>
      s.outlets.some(o => o.outlet.channel === 'STORE' && o.outlet.siteId === site.id))).length);
    host.dataset.ownershipVisible = String(frame.ownershipVisible !== false);
    pads.visible = frame.ownershipVisible !== false;
    if (last?.state !== state) {
      for (const item of companies.values()) item.sprite.visible = false;
      pads.clear();
      growFacilities(state, last !== undefined);
      for (const item of sites.values()) { rising.delete(item.sprite); item.sprite.alpha = 1; item.sprite.visible = true; item.sprite.texture = textures.get('site-marker')!;
        item.sprite.width = 96; item.sprite.height = 48; item.sprite.anchor.set(0.5); item.width = 96; item.height = 48; }
      for (const site of map.sites) {
        const merchants = state.seats.flatMap((s) => s.outlets
          .filter(({ outlet }) => outlet.channel === 'STORE' && outlet.siteId === site.id)
          .map((listing) => ({ merchant: s, listing })));
        if (merchants.length) {
          const shell = sites.get(site.id)!;
          const pending = merchants.every(({ merchant }) => !state.activatedStores.includes(storeKey(merchant.seatId, site.id)));
          const shellState = pending ? 'pending' : 'open';
          rising.delete(shell.sprite); shell.sprite.alpha = 1;
          sizeBuilding(shell, pending ? scaffold : buildingArt('store', Number(site.id)), 2.7);
          if (last !== undefined && siteState.get(site.id) !== shellState) rise(shell);
          siteState.set(site.id, shellState);
          shell.sprite.tint = merchants.every(({ merchant }) => merchant.status !== 'ACTIVE') ? 0x929b9e : 0xffffff;
          const [px, py] = project(site), colour = Number.parseInt(seatColors[Number(merchants[0]!.merchant.seatId)]!.slice(1), 16);
          pads.poly([px - 60, py, px, py - 30, px + 60, py, px, py + 30]).fill({ color: colour, alpha: 0.32 }).stroke({ color: colour, width: 2.5, alpha: 0.9 });
        } else siteState.delete(site.id);
        merchants.forEach(({ merchant, listing }, index) => {
          const id = storeKey(merchant.seatId, site.id);
          const item = companies.get(id)!;
          item.sprite.visible = frame.ownershipVisible !== false;
          item.sprite.tint = merchant.status !== 'ACTIVE' || listing.stockTargetQty === '0' ? 0xc2c3b5 : 0xffffff;
          const offset = (index - (merchants.length - 1) / 2) * 0.72;
          place(item, { x: site.x + offset + 1.1, y: site.y - offset + 1.1 }, 100);
        });
      }
    }
    for (const [id, item] of companies) {
      const [seat, site] = id.split('/');
      item.sprite.visible = frame.ownershipVisible !== false && state.seats[Number(seat)]!.outlets.some(o => o.outlet.channel === 'STORE' && o.outlet.siteId === site);
    }
    onlineOwners.forEach((item, index) => {
      item.sprite.visible = frame.ownershipVisible !== false && state.seats[index]!.outlets.some(o => o.outlet.channel === 'ONLINE');
    });
    for (const npc of map.people) {
      const item = people.get(npc.id)!;
      item.selection = frame.customersVisible ? { kind: 'npc', id: npc.id } : undefined;
      if (last?.animation?.customerId === npc.id || animation?.customerId === npc.id) {
        place(item, npc, 1);
        item.sprite.texture = texture('person-' + npc.outfit + ':0', () => personTexture(npc.outfit, 0));
        item.sprite.scale.x = item.width / item.sprite.texture.width;
      }
    }
    vehicle.sprite.visible = false;
    marks.clear();
    routes.clear();
    overlay.clear();
    if (frame.ownershipVisible !== false) {
      for (const site of map.sites) {
        const owned = state.seats[Number(frame.selectedSeat ?? '0')]?.outlets.some(o => o.outlet.channel === 'STORE' && o.outlet.siteId === site.id);
        if (!owned) continue;
        const [x, y] = project(site), color = Number.parseInt(seatColors[Number(frame.selectedSeat ?? '0')]!.slice(1), 16);
        overlay.poly([x - 56, y, x, y - 28, x + 56, y, x, y + 28]).stroke({ color, width: 3, alpha: 0.9 });
      }
    }
    if (frame.catchmentRadius !== null) {
      for (const site of map.sites) {
        const focused = selected?.id === site.id && selected.kind === 'site' ||
          selected?.kind === 'store' && selected.id.endsWith('/' + site.id);
        if (!focused && sites.get(site.id)?.sprite.visible) continue;
        overlay.poly(diamond(economicPoint(site), frame.catchmentRadius)).fill({ color: 0xeed481, alpha: focused ? 0.19 : 0.09 })
          .stroke({ width: focused ? 2 : 1, color: 0xeed481, alpha: focused ? 0.95 : 0.5 });
      }
    }
    if (animation) {
      const route = animation.route.map(visualPoint);
      const isVan = animation.kind === 'van';
      const target = isVan ? vehicle : people.get(animation.customerId);
      if (target) {
        const progress = isVan ? animation.progress : Math.min(1, animation.progress / 0.76);
        const moving = positionOnRoute(route, progress);
        const color = isVan ? 0x8dead2 : 0xffdb7b;
        target.sprite.visible = true;
        place(target, moving.point, 3);
        drawRoute(routes, route, color);
        if (isVan) {
          const owner = seatColors[Number(animation.seat)]!;
          target.sprite.texture = texture('van:' + animation.seat, () => vanTexture(owner));
        } else if (progress < 1) {
          const npc = map.people.find((person) => person.id === animation.customerId)!;
          const pose = 1 + Math.floor(animation.progress * 19) % 2;
          target.sprite.texture = texture('person-' + npc.outfit + ':' + pose, () => personTexture(npc.outfit, pose));
        }
        target.sprite.scale.x = (moving.facingLeft ? -1 : 1) * target.width / target.sprite.texture.width;
        marks.circle(target.x, target.y - 3, isVan ? 15 : 8).stroke({ width: 2, color });
        if (progress >= 1) parcel(target.x, target.y, color);
        else pin(target.x, target.y - 24, color);
      }
      host.dataset.animation = animation.kind;
      host.dataset.animationSequence = animation.sequence;
    } else {
      delete host.dataset.animation;
      delete host.dataset.animationSequence;
    }
    if (selected) {
      const item = selectedItem(selected);
      if (item?.sprite.visible) {
        const { x, y } = item;
        if (selected.kind === 'npc') marks.circle(x, y - 1, 8).stroke({ width: 2, color: 0xffe7a0 });
        else marks.poly([x - 20, y, x, y - 10, x + 20, y, x, y + 10]).stroke({ width: 2, color: 0xffe7a0 });
        pin(x, y - item.height - 2, 0xffe7a0);
      }
    }
    last = frame;
  }
  draw();
  app.ticker.add(draw);
  // Performance: no frames are rendered while the map is scrolled out of view or the tab is hidden.
  let onScreen = true;
  const syncTicker = () => { if (onScreen && !document.hidden) app.ticker.start(); else app.ticker.stop(); };
  const visibility = new IntersectionObserver(([entry]) => { onScreen = entry?.isIntersecting ?? true; syncTicker(); });
  visibility.observe(host);
  document.addEventListener('visibilitychange', syncTicker, { signal });
  host.dataset.mapReady = 'true';
  return {
    zoomIn: () => setZoom(zoom * 1.2),
    zoomOut: () => setZoom(zoom / 1.2),
    reset,
    fitCity,
    focusPoint,
    /** Read-only camera state in the renderer's own world/projection units. */
    camera: () => ({ x: world.x, y: world.y, scale: world.scale.x, w: width, h: height }),
    /** Pan so a world point is centred. Never touches replay position. */
    centerOn(point: Point) {
      world.position.set(width / 2 - point.x * world.scale.x, height / 2 - point.y * world.scale.y);
    },
    focus(selection: Selection) {
      const item = selectedItem(selection);
      if (!item || !item.sprite.visible && selection.kind !== 'store') return;
      setZoom(Math.max(2.8, zoom));
      world.position.set(width / 2 - item.x * world.scale.x, height / 2 + 14 - item.y * world.scale.y);
    },
    destroy() {
      observer.disconnect();
      visibility.disconnect();
      delete host.dataset.mapReady;
      app.destroy({ removeView: true }, { children: true });
      for (const entry of textures.values()) entry.destroy(true);
    },
  };
}

