import { useEffect, useRef, useState } from 'react';
import type { TownMap } from './layout.ts';
import { initScene } from './scene.ts';
import type { SceneFrame, Selection } from './scene.ts';
import type { ReactNode } from 'react';
export type CameraApi = { camera: () => { x: number; y: number; scale: number; w: number; h: number }; centerOn: (p: { x: number; y: number }) => void };

export function Town({ map, frame, onSelect, focus, overlay, autoFit, hero }: {
  autoFit?: boolean; hero?: boolean;
  map: TownMap; frame: () => SceneFrame; overlay?: (api: CameraApi | null) => ReactNode;
  onSelect: (selection: Selection | null) => void; focus: { selection: Selection } | null;
}) {
  const host = useRef<HTMLDivElement>(null);
  const camera = useRef<Awaited<ReturnType<typeof initScene>>>(undefined);
  const frameRef = useRef({ frame, onSelect });
  frameRef.current = { frame, onSelect };
  const [zoom, setZoom] = useState(100);
  const [error, setError] = useState('');
  const [api, setApi] = useState<CameraApi | null>(null);
  const [district, setDistrict] = useState('');
  const [ownership, setOwnership] = useState(true);
  const ownershipRef = useRef(ownership);
  ownershipRef.current = ownership;

  useEffect(() => {
    const controller = new AbortController();
    const target = host.current!;
    void initScene(target, map, () => ({ ...frameRef.current.frame(), ownershipVisible: ownershipRef.current }),
      (selection) => frameRef.current.onSelect(selection), setZoom, controller.signal, { hero })
      .then((next) => { if (controller.signal.aborted) next?.destroy(); else { camera.current = next; setApi(next ?? null); if (hero) next?.focusPoint({ x: map.width / 2 - 1, y: map.height / 2 - 5 }, target.clientWidth < 520 ? 1.55 : 1.3); else if (autoFit) next?.fitCity(); } })
      .catch((reason: unknown) => {
        if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : String(reason));
      });
    return () => {
      controller.abort();
      camera.current?.destroy();
      camera.current = undefined;
      setApi(null);
    };
  }, [map]);

  useEffect(() => {
    if (focus) camera.current?.focus(focus.selection);
  }, [focus]);

  return <>
    {hero
      ? <div className="map-surface" ref={host} aria-hidden="true" />
      : <div className="map-surface" ref={host} tabIndex={0} role="region" aria-label="Interactive town map"
        aria-describedby="map-controls-help" />}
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
    {overlay?.(api)}
    <p className="city-evidence-note">City scenery · numbered badges identify recorded businesses · industrial plots rise with recorded facilities (positions illustrative)</p>
  </>;
}

