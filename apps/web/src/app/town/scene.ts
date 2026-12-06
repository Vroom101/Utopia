import { Application, Container, Graphics, Sprite, Texture } from 'pixi.js';
import type { PurchaseFrame, Point } from '../../replay/purchase-animation.ts';
import type { RetailPosition } from '../../replay/retail-position.ts';
import { seatColors, storeKey, visualPoint } from './layout.ts';
import type { TownMap } from './layout.ts';
import { buildingTexture, cityBuildingIndex, cityBuildingTextures, personTexture, project, terrainTexture, treeTexture, vanTexture } from './art.ts';

export type Selection = { kind: 'store' | 'npc' | 'site' | 'hub'; id: string };
export interface SceneFrame {
  state: RetailPosition; animation: PurchaseFrame | null; selected: Selection | null; catchmentRadius: number | null; customersVisible: boolean;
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
].flatMap((point) => project(point));

export async function initScene(
  host: HTMLElement,
  map: TownMap,
  current: () => SceneFrame,
  onSelect: (selection: Selection | null) => void,
  onZoom: (zoom: number) => void,
  signal: AbortSignal,
) {
  const app = new Application();
  await app.init({ width: 1, height: 1, antialias: true, backgroundAlpha: 0, preference: 'webgl', powerPreference: 'low-power' });
  if (signal.aborted) {
    app.destroy({ removeView: true });
    return;
  }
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
  const floor = new Sprite(terrain.texture);
  floor.position.set(terrain.x, terrain.y);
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
  for (const tile of map.tiles) {
    if (tile.tree) add(texture('tree-' + tile.variant, () => treeTexture(tile.variant)), tile, 44, 34, 38 / 44);
  }
  for (const home of map.homes) {
    add(texture('home-' + home.style, () => buildingTexture({ kind: 'home', style: home.style })), home);
  }
  for (const lot of map.scenery) {
    const artIndex = cityBuildingIndex(lot.kind, lot.style);
    const art = artIndex === undefined ? undefined : cityArt[artIndex];
    add(art ?? texture(lot.kind + ':' + lot.style, () => buildingTexture(lot)), lot,
      art ? 140 : 76, art ? 126 : 76, art ? 0.96 : 61 / 76, undefined, !!art);
  }
  const scaffold = texture('scaffold', () => buildingTexture({ kind: 'construction', style: 0 }));
  const siteMarker = new Graphics();
  for (const site of map.sites) {
    siteMarker.clear().poly([-11, 0, 0, -5, 11, 0, 0, 5]).fill(0x57734c).stroke({ color: 0xf0daa0, width: 1 });
    const marker = texture('site-marker', () => app.renderer.generateTexture({ target: siteMarker, resolution: 1 }));
    sites.set(site.id, add(marker, site, 10, 26, 0.5, { kind: 'site', id: site.id }));
    seatColors.forEach((color, seat) => {
      const id = storeKey(String(seat), site.id);
      const store = add(scaffold, site, 35, 34, 61 / 76, { kind: 'store', id });
      store.sprite.visible = false;
      companies.set(id, store);
    });
  }
  siteMarker.destroy();
  const hubArt = cityArt[11];
  const hub = add(hubArt ?? texture('hub', () => buildingTexture({ kind: 'fulfilment', style: 1 })), map.hub,
    hubArt ? 94 : 35, hubArt ? 92 : 34, hubArt ? 0.96 : 61 / 76, { kind: 'hub', id: 'ONLINE' }, !!hubArt);
  for (const npc of map.people) {
    const person = add(texture('person-' + npc.outfit + ':0', () => personTexture(npc.outfit, 0)), npc,
      15, 12, 14 / 17, { kind: 'npc', id: npc.id });
    people.set(npc.id, person);
  }
  const vehicle = add(texture('van:0', () => vanTexture(seatColors[0])), map.hub, 28, 42, 20 / 28);
  vehicle.sprite.visible = false;
  let fit = 1;
  let width = 0;
  let height = 0;
  // Keep city blocks readable as the display-only map grows.
  const defaultZoom = () => width < 520 ? 1.12 : 1.52;
  let zoom = defaultZoom();
  let firstResize = true;
  function setZoom(next: number, pivotX = width / 2, pivotY = height / 2) {
    const before = world.scale.x;
    zoom = Math.max(0.65, Math.min(3.4, next));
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
        Math.abs(x - item.x) < item.width / 2 + slop && y >= item.y - item.height - slop && y <= item.y + 4 + slop)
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
    else if (event.key.toLowerCase() === 'r') reset();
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
    }
  }
  function draw() {
    const frame = current();
    host.dataset.cameraX = String(Math.round(world.x));
    host.dataset.cameraY = String(Math.round(world.y));
    if (last?.state === frame.state && last?.animation === frame.animation && last?.selected === frame.selected &&
        last?.catchmentRadius === frame.catchmentRadius && last?.customersVisible === frame.customersVisible) return;
    const { state, animation, selected } = frame;
    if (last?.state !== state) {
      for (const item of companies.values()) item.sprite.visible = false;
      for (const item of sites.values()) item.sprite.visible = true;
      for (const site of map.sites) {
        const merchants = state.seats.flatMap((s) => s.outlets
          .filter(({ outlet }) => outlet.channel === 'STORE' && outlet.siteId === site.id)
          .map((listing) => ({ merchant: s, listing })));
        if (merchants.length) sites.get(site.id)!.sprite.visible = false;
        merchants.forEach(({ merchant, listing }, index) => {
          const id = storeKey(merchant.seatId, site.id);
          const item = companies.get(id)!;
          const pending = !state.activatedStores.includes(id);
          const owner = seatColors[Number(merchant.seatId)]!;
          item.sprite.visible = true;
          item.sprite.texture = pending ? scaffold : texture('store:' + id,
            () => buildingTexture({ kind: 'store', style: Number(site.id), owner }));
          item.sprite.tint = merchant.status !== 'ACTIVE' || listing.stockTargetQty === '0' ? 0xc2c3b5 : 0xffffff;
          const offset = (index - (merchants.length - 1) / 2) * 0.24;
          place(item, { x: site.x + offset, y: site.y - offset });
        });
      }
    }
    for (const npc of map.people) {
      const item = people.get(npc.id)!;
      item.selection = frame.customersVisible ? { kind: 'npc', id: npc.id } : undefined;
      if (last?.animation?.customerId === npc.id || animation?.customerId === npc.id) {
        place(item, npc, 1);
        item.sprite.scale.x = 1;
        item.sprite.texture = texture('person-' + npc.outfit + ':0', () => personTexture(npc.outfit, 0));
      }
    }
    vehicle.sprite.visible = false;
    marks.clear();
    routes.clear();
    overlay.clear();
    if (frame.catchmentRadius !== null) {
      for (const site of map.sites) {
        const focused = selected?.id === site.id && selected.kind === 'site' ||
          selected?.kind === 'store' && selected.id.endsWith('/' + site.id);
        if (!focused && sites.get(site.id)?.sprite.visible) continue;
        overlay.poly(diamond(site, frame.catchmentRadius)).fill({ color: 0xeed481, alpha: focused ? 0.19 : 0.09 })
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
        target.sprite.scale.x = moving.facingLeft ? -1 : 1;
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
    /** Read-only camera state in the renderer's own world/projection units. */
    camera: () => ({ x: world.x, y: world.y, scale: world.scale.x, w: width, h: height }),
    /** Pan so a world point is centred. Never touches replay position. */
    centerOn(point: Point) {
      world.position.set(width / 2 - point.x * world.scale.x, height / 2 - point.y * world.scale.y);
    },
    focus(selection: Selection) {
      const item = selectedItem(selection);
      if (!item?.sprite.visible) return;
      setZoom(Math.max(1.5, zoom));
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

