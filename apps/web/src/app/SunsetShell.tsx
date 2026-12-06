import type { ReactNode } from 'react';

function CloudShape({ id, className }: { id: string; className: string }) {
  return (
    <svg className={`dusk-cloud ${className}`} viewBox="0 0 360 120" fill="none" aria-hidden="true">
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#ffdfc2" stopOpacity="0.54" />
          <stop offset="46%" stopColor="#f592ad" stopOpacity="0.30" />
          <stop offset="100%" stopColor="#7a429c" stopOpacity="0.03" />
        </linearGradient>
      </defs>
      <path
        d="M44 96h268c22 0 38-14 38-32 0-16-13-29-30-31-5-19-23-33-45-33-15 0-28 6-37 16-8-10-21-16-36-16-24 0-44 17-48 39-5-2-11-3-17-3-20 0-37 13-41 31-2-1-5-1-8-1-17 0-30 12-30 27 0 2 0 3 1 3z"
        fill={`url(#${id})`}
      />
    </svg>
  );
}

export function SunsetClouds({ prefix = 'cloud' }: { prefix?: string }) {
  return (
    <div className="dusk-clouds" aria-hidden="true">
      <CloudShape id={`${prefix}-a`} className="dusk-cloud--1" />
      <CloudShape id={`${prefix}-b`} className="dusk-cloud--2" />
      <CloudShape id={`${prefix}-c`} className="dusk-cloud--3" />
      <CloudShape id={`${prefix}-d`} className="dusk-cloud--4" />
      <CloudShape id={`${prefix}-e`} className="dusk-cloud--5" />
      <CloudShape id={`${prefix}-f`} className="dusk-cloud--6" />
    </div>
  );
}

export function SunsetPageShell({ className = '', children }: { className?: string; children: ReactNode }) {
  return (
    <main className={`sunset-page ${className}`.trim()}>
      <SunsetClouds prefix="page-cloud" />
      <div className="sunset-page-inner">{children}</div>
    </main>
  );
}
