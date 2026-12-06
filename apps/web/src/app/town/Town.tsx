import { useEffect, useRef, useState } from 'react';
import type { TownMap } from './layout.ts';
import { initScene } from './scene.ts';
import type { SceneFrame, Selection } from './scene.ts';
import type { ReactNode } from 'react';
export type CameraApi = { camera: () => { x: number; y: number; scale: number; w: number; h: number }; centerOn: (p: { x: number; y: number }) => void };

export function Town({ map, frame, onSelect, focus, overlay }: {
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

  useEffect(() => {
    const controller = new AbortController();
    const target = host.current!;
    void initScene(target, map, () => frameRef.current.frame(),
      (selection) => frameRef.current.onSelect(selection), setZoom, controller.signal)
      .then((next) => { if (controller.signal.aborted) next?.destroy(); else { camera.current = next; setApi(next ?? null); } })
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
    <div className="map-surface" ref={host} tabIndex={0} role="region" aria-label="Interactive town map"
      aria-describedby="map-controls-help" />
    {overlay?.(api)}
    {error && <p className="map-error" role="alert">The town renderer could not start. {error}</p>}
    <div className="map-tools" aria-label="Map camera controls">
      <button type="button" onClick={() => camera.current?.zoomIn()} aria-label="Zoom in" title="Zoom in (+)">+</button>
      <button type="button" onClick={() => camera.current?.zoomOut()} aria-label="Zoom out" title="Zoom out (−)">−</button>
      <button type="button" onClick={() => camera.current?.reset()} aria-label="Fit town" title="Fit town (R)" className="fit-button">⌗</button>
      <output aria-label="Map zoom">{zoom}%</output>
    </div>
  </>;
}

