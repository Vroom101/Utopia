import { useEffect, useRef, useState } from 'react';
import type { TownMap } from './layout.ts';
import { initScene } from './scene.ts';
import type { SceneFrame, Selection } from './scene.ts';

export function Town({ map, frame, onSelect, focus }: {
  map: TownMap; frame: () => SceneFrame;
  onSelect: (selection: Selection | null) => void; focus: { selection: Selection } | null;
}) {
  const host = useRef<HTMLDivElement>(null);
  const camera = useRef<Awaited<ReturnType<typeof initScene>>>(undefined);
  const frameRef = useRef({ frame, onSelect });
  frameRef.current = { frame, onSelect };
  const [zoom, setZoom] = useState(100);
  const [error, setError] = useState('');
  const [district, setDistrict] = useState('');
  const [ownership, setOwnership] = useState(true);
  const ownershipRef = useRef(ownership);
  ownershipRef.current = ownership;

  useEffect(() => {
    const controller = new AbortController();
    const target = host.current!;
    void initScene(target, map, () => ({ ...frameRef.current.frame(), ownershipVisible: ownershipRef.current }),
      (selection) => frameRef.current.onSelect(selection), setZoom, controller.signal)
      .then((next) => { if (controller.signal.aborted) next?.destroy(); else camera.current = next; })
      .catch((reason: unknown) => {
        if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : String(reason));
      });
    return () => {
      controller.abort();
      camera.current?.destroy();
      camera.current = undefined;
    };
  }, [map]);

  useEffect(() => {
    if (focus) camera.current?.focus(focus.selection);
  }, [focus]);

  return <>
    <div className="map-surface" ref={host} tabIndex={0} role="region" aria-label="Interactive town map"
      aria-describedby="map-controls-help" />
    {error && <p className="map-error" role="alert">The town renderer could not start. {error}</p>}
    <div className="map-tools" aria-label="Map camera controls">
      <button type="button" onClick={() => camera.current?.zoomIn()} aria-label="Zoom in" title="Zoom in (+)">+</button>
      <button type="button" onClick={() => camera.current?.zoomOut()} aria-label="Zoom out" title="Zoom out (−)">−</button>
      <button type="button" onClick={() => camera.current?.fitCity()} aria-label="Fit town" title="Fit city (R)" className="fit-button">⌗</button>
      <button type="button" onClick={() => camera.current?.reset()} aria-label="Reset district view" title="District view">↺</button>
      <output aria-label="Map zoom">{zoom}%</output>
      <button type="button" aria-pressed={ownership} onClick={() => setOwnership(v => !v)} className="ownership-toggle">Ownership</button>
    </div>
    <div className="city-district-nav">
      <label htmlFor="city-district">Explore city</label>
      <select id="city-district" value={district} onChange={(event) => {
        setDistrict(event.target.value);
        const target = map.districts.find(({ id }) => id === event.target.value);
        if (target) camera.current?.focusPoint(target);
      }}>
        <option value="" disabled>Choose a district</option>
        {map.districts.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
      </select>
    </div>
    <nav className="city-minimap" aria-label="City district navigation">
      <svg viewBox={`0 0 ${map.width} ${map.height}`} role="group" aria-label={`${map.width} by ${map.height} visual city overview`}>
        <rect width={map.width} height={map.height} rx="4" fill="#81966f" />
        {map.lots.map(lot => <rect key={lot.id} x={lot.x - lot.size / 2} y={lot.y - lot.size / 2}
          width={lot.size} height={lot.size} fill={lot.kind === 'tower' || lot.kind === 'civic' ? '#587c91' : lot.kind === 'factory' || lot.kind === 'warehouse' ? '#899091' : '#c5c7ba'} />)}
        {map.tiles.filter(({ terrain }) => terrain === 'road').map(({ x, y }) =>
          <rect key={`${x},${y}`} x={x} y={y} width="1" height="1" fill="#d1d6cb" />)}
        {map.homes.map(({ id, x, y }) => <rect key={'h' + id} x={x - 1} y={y - 1} width="2" height="2" fill="#f1e8cd" />)}
        {map.sites.map(({ id, x, y }) => <rect key={'s' + id} x={x - 1} y={y - 1} width="2" height="2" fill="#e2b15a" />)}
        {map.districts.map((target) => <g key={target.id} role="button" tabIndex={0} aria-label={'Focus ' + target.name}
          onClick={() => { setDistrict(target.id); camera.current?.focusPoint(target); }}
          onKeyDown={(event) => { if (event.key === 'Enter' || event.key === ' ') {
            event.preventDefault(); setDistrict(target.id); camera.current?.focusPoint(target);
          } }}><title>{target.name}</title><circle cx={target.x} cy={target.y} r="4" fill={district === target.id ? '#eec16e' : '#233b49'} stroke="#ffffff" strokeWidth="0.6" /></g>)}
      </svg>
      <span>District map</span>
    </nav>
    <p className="city-evidence-note">City scenery · numbered badges identify recorded businesses</p>
  </>;
}

