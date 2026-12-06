import { Application, Container, Graphics, Sprite, Texture } from 'pixi.js';
import type { PurchaseFrame, Point } from '../../replay/purchase-animation.ts';
import type { RetailPosition } from '../../replay/retail-position.ts';
import { economicPoint, seatColors, storeKey, visualPoint } from './layout.ts';
import type { TownMap } from './layout.ts';
import { usingIsoCity, loadCars, heroGroundTexture, usingOpenGfx, loadOpenGfx, buildingTexture, cityBuildingIndex, cityBuildingTextures, ownershipTexture, personTexture, project, terrainTexture, treeTexture, vanTexture } from './art.ts';

const TINTS = [0xffd9c7, 0xc9e8ff, 0xfff0b8, 0xd6f0c2, 0xffc7d9, 0xe0d2ff, 0xffe0b0, 0xbff0e6, 0xffffff, 0xf4d3a8];
const reduceMotion = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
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
    if (tile.tree) add(texture('tree-' + tile.variant % 4, () => treeTexture(tile.variant % 4)), tile, 42, 30, 38 / 44, undefined, true);
  }
  for (const home of map.homes) {
    addBuilding('apartment', home.style, home, 2.7);
  }
  for (const lot of map.scenery) {
    const halfCell = lot.size % 2 === 0 ? 0.5 : 0;
    // The civic exchange parcel is decorative; it is selectable only as the ENS City Hall landmark and carries no economic binding.
    addBuilding(lot.kind, lot.style, { x: lot.x - halfCell, y: lot.y - halfCell }, lot.size - 0.2, lot.id === 'exchange' ? { kind: 'hall', id: 'city-hall' } : undefined);
  }
  const scaffold = texture('scaffold', () => buildingTexture({ kind: 'construction', style: 0 }));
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
  const cars: Array<{ item: Renderable; x: number; y: number; dir: number; variant: number; t: number; speed: number }> = [];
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
      cars.push({ item, x, y, dir, variant, t: rnd(), speed: 0.9 + rnd() * 0.8 });
    }
  }
  function driveCars(dt: number) {
    for (const car of cars) {
      car.t += car.speed * dt;
      while (car.t >= 1) {
        car.t -= 1;
        const [dx, dy] = STEPS[car.dir]!;
        car.x += dx; car.y += dy;
        const options = [car.dir, (car.dir + 1) % 4, (car.dir + 3) % 4].filter((d) => isRoad(car.x + STEPS[d]![0], car.y + STEPS[d]![1]));
        const straight = options.includes(car.dir);
        car.dir = options.length === 0 ? (car.dir + 2) % 4 : straight && Math.random() > 0.3 ? car.dir : options[Math.floor(Math.random() * options.length)]!;
        car.item.sprite.texture = carArt[car.variant]![car.dir]!;
        car.item.sprite.width = 46; car.item.sprite.height = 40;
      }
      const [dx, dy] = STEPS[car.dir]!;
      // Drive on the right-hand side of the road.
      const lane = 0.16, ox = -dy * lane, oy = dx * lane;
      place(car.item, { x: car.x + dx * car.t + ox, y: car.y + dy * car.t + oy }, 2);
    }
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
  function draw() {
    if (cars.length && !reduceMotion) driveCars(Math.min(app.ticker.deltaMS, 80) / 1000);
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
    if (last?.state !== state) {
      for (const item of companies.values()) item.sprite.visible = false;
      for (const item of sites.values()) { item.sprite.visible = true; item.sprite.texture = textures.get('site-marker')!;
        item.sprite.width = 96; item.sprite.height = 48; item.sprite.anchor.set(0.5); item.width = 96; item.height = 48; }
      for (const site of map.sites) {
        const merchants = state.seats.flatMap((s) => s.outlets
          .filter(({ outlet }) => outlet.channel === 'STORE' && outlet.siteId === site.id)
          .map((listing) => ({ merchant: s, listing })));
        if (merchants.length) {
          const shell = sites.get(site.id)!;
          const pending = merchants.every(({ merchant }) => !state.activatedStores.includes(storeKey(merchant.seatId, site.id)));
          sizeBuilding(shell, pending ? scaffold : buildingArt('store', Number(site.id)), 2.7);
          shell.sprite.tint = merchants.every(({ merchant }) => merchant.status !== 'ACTIVE') ? 0x929b9e : 0xffffff;
        }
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
      delete host.dataset.mapReady;
      app.destroy({ removeView: true }, { children: true });
      for (const entry of textures.values()) entry.destroy(true);
    },
  };
}

