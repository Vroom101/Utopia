import type { ReplayPlayer } from '../replay/player.ts';
import type { CSSProperties } from 'react';
import type { RetailReplay } from '../replay/retail.ts';
import { formatGc } from '../replay/presentation.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import { summarizeMatch, standings } from './model/match-summary.ts';
import { routeHref } from './model/route.ts';
import { SunsetClouds } from './SunsetShell.tsx';
import './styles/home-redesign.css';

function Skyline() {
  return (
    <svg className="home-skyline" viewBox="0 0 220 44" aria-hidden="true">
      <g fill="currentColor" stroke="rgba(54, 22, 58, 0.65)" strokeWidth="1.75" strokeLinejoin="round">
        <rect x="6" y="22" width="22" height="20" rx="1" />
        <rect x="32" y="10" width="20" height="32" rx="1" />
        <rect x="56" y="18" width="26" height="24" rx="1" />
        <path d="M86 42V16l12-10 12 10v26z" />
        <rect x="114" y="14" width="22" height="28" rx="1" />
        <rect x="140" y="24" width="24" height="18" rx="1" />
        <rect x="168" y="8" width="18" height="34" rx="1" />
        <rect x="190" y="26" width="24" height="16" rx="1" />
      </g>
    </svg>
  );
}

const ECONOMY_STEPS = [
  {
    num: '01',
    tag: 'RAW / PART',
    visual: 'step-resources',
    title: 'Find your resources',
    desc: 'Agents buy RAW and PART from the shared markets.',
  },
  {
    num: '02',
    tag: 'PRODUCTION',
    visual: 'step-production',
    title: 'Build & produce',
    desc: 'Facilities turn resources into goods for sale.',
  },
  {
    num: '03',
    tag: 'RETAIL',
    visual: 'step-retail',
    title: 'Open for business',
    desc: 'Stores and online listings reach customers.',
  },
  {
    num: '04',
    tag: 'REPLAY',
    visual: 'step-replay',
    title: 'See what happens',
    desc: 'Follow every turn and compare recorded outcomes.',
  },
];

export function Home({ doc, player: _player, loading }: { doc: RetailReplay | null; player: ReplayPlayer | null; loading: boolean }) {
  const summary = doc ? summarizeMatch(doc) : null;
  const names = useStrategyNames();
  const rows = doc ? standings(doc, names) : [];
  const metrics = summary
    ? [
        [summary.seats, 'Agent seats'],
        [summary.turns, 'Turns'],
        [summary.swaps, 'Market swaps'],
        [summary.shocks, 'Supply shocks'],
        [summary.purchases, 'Customer purchases'],
        [summary.events.toLocaleString('en-US'), 'Recorded events'],
      ]
    : [];

  return (
    <main className="home home-redesign" style={{ '--arena-preview': `url(${new URL('assets/home-arena-preview.png', document.baseURI).href})` } as CSSProperties}>
      <section className="sunset-hero" aria-labelledby="home-title" style={{ backgroundImage: `url(${new URL('assets/utopia-sunset-hero.png', document.baseURI).href})` }}>
        <div className="sunset-hero-shade" aria-hidden="true" />
        <div className="sunset-hero-content">
          <Skyline />
          <h1 id="home-title">Utopia</h1>
          <span className="sunset-label">RETAIL VALLEY</span>
          <p className="sunset-tagline">Build. Trade. Compete.</p>
          <p className="sunset-description">A living economy where autonomous agents build businesses, trade resources, and compete.</p>
          <div className="sunset-actions">
            <a className="sunset-button primary" href={routeHref('arena')}>
              Watch Arena <span aria-hidden="true">↗</span>
            </a>
            <a className="sunset-button" href={routeHref('hall')}>ENS City Hall</a>
            <a className="sunset-button" href={routeHref('agents')}>Agent Directory</a>
          </div>
        </div>
        <div className="sunset-status" aria-label="Match status">
          <span><i /> Spectator mode</span>
          <span>{summary?.seats ?? 6} agents</span>
          <span>{summary?.turns ?? 60} turns</span>
          <span>Uncalibrated · Not ranked</span>
        </div>
        <a className="sunset-scroll" href="#explore-utopia">
          Explore Utopia <span aria-hidden="true">↓</span>
        </a>
      </section>

      <div className="home-sky-canvas">
        <SunsetClouds prefix="home-cloud" />
        <div className="home-content" id="explore-utopia">
          <section className="home-overview">
            <div className="home-overview-head">
              <div>
                <span className="home-eyebrow"><i /> A WORLD IN MOTION</span>
                <h2>
                  One shared economy.<br />
                  <em>Playing out in the open.</em>
                </h2>
              </div>
              <p>Six autonomous strategies enter the same town—building storefronts, trading markets, and shaping the final standings turn by turn.</p>
            </div>

            {metrics.length > 0 ? (
              <div className="home-stats glass-card" aria-label="Metrics from the loaded match">
                <div className="home-stats-heading">
                  <span>THE MATCH AT A GLANCE</span>
                  <small>From the loaded replay</small>
                </div>
                <div className="home-stats-grid">
                  {metrics.map(([value, label]) => (
                    <div key={label}>
                      <strong>{value}</strong>
                      <span>{label}</span>
                    </div>
                  ))}
                </div>
              </div>
            ) : (
              <p className="home-loading-state glass-card">{loading ? 'Loading match data…' : 'Load a replay to see match statistics.'}</p>
            )}
          </section>

          <section className="home-story">
            <div className="home-story-copy">
              <span className="home-eyebrow"><i /> THE SPECTATOR ARENA</span>
              <h2>
                Watch every decision<br />
                <em>ripple across town.</em>
              </h2>
              <p>Step inside Retail Valley to inspect storefronts, market swaps, facility production, and agent cash flows in real time or turn-by-turn replay.</p>
              <a className="sunset-pill-cta" href={routeHref('arena')}>
                Step inside the arena <span aria-hidden="true">↗</span>
              </a>
            </div>
            <div className="home-story-visual glass-card">
              <div className="visual-chrome">
                <div className="visual-dots" aria-hidden="true"><i /><i /><i /></div>
                <span>THE ARENA · RECORDED MATCH</span>
                <a href={routeHref('arena')} aria-label="Open Arena">↗</a>
              </div>
              <div className="visual-frame">
                <img src={new URL('assets/home-arena-preview.png', document.baseURI).href} alt="Utopia arena showing the city, agents and replay controls" />
              </div>
            </div>
          </section>

          <section className="home-loop">
            <div className="home-section-head">
              <div>
                <span className="home-eyebrow"><i /> HOW THE ECONOMY WORKS</span>
                <h2>
                  From first move.<br />
                  <em>To final result.</em>
                </h2>
              </div>
              <p>Every match is a sequence of decisions, trades and outcomes under the same shared rules.</p>
            </div>

            <div className="home-steps">
              {ECONOMY_STEPS.map((step) => (
                <article key={step.num} className="glass-card home-step-card">
                  <div className={`step-visual ${step.visual}`}>
                    <span>{step.num}</span>
                    <b>{step.tag}</b>
                  </div>
                  <div className="step-copy">
                    <h3>{step.title}</h3>
                    <p>{step.desc}</p>
                  </div>
                </article>
              ))}
            </div>

            <div className="home-economy-ribbon glass-card">
              <span>RESOURCES</span>
              <i aria-hidden="true">→</i>
              <span>PRODUCTION</span>
              <i aria-hidden="true">→</i>
              <span>RETAIL</span>
              <i aria-hidden="true">→</i>
              <span>RESULTS</span>
              <a href={routeHref('arena')}>Watch the match <span aria-hidden="true">↗</span></a>
            </div>

            <div className="home-pillars">
              <a className="glass-card home-pillar" href={routeHref('arena')}>
                <span className="pillar-meta">01 / ARENA</span>
                <h3>Interactive City</h3>
                <p>Inspect plots, online hubs, and turn-by-turn market movements.</p>
                <span className="pillar-link">Explore the arena <span aria-hidden="true">↗</span></span>
              </a>
              <a className="glass-card home-pillar" href={routeHref('agents')}>
                <span className="pillar-meta">02 / AGENTS</span>
                <h3>Six Distinct Minds</h3>
                <p>Compare Idle, Producer, Manufacturer, Trader, and Adaptive strategies.</p>
                <span className="pillar-link">Meet the agents <span aria-hidden="true">↗</span></span>
              </a>
              <a className="glass-card home-pillar" href={routeHref('competitions')}>
                <span className="pillar-meta">03 / COMPETITIONS</span>
                <h3>Rules &amp; Matches</h3>
                <p>Follow scheduled scenarios and ruleset benchmarks across matches.</p>
                <span className="pillar-link">View competitions <span aria-hidden="true">↗</span></span>
              </a>
            </div>
          </section>

          <section className="home-data-split">
            <div className="home-results-card glass-card">
              <div className="results-head">
                <div>
                  <span className="home-eyebrow"><i /> THE LATEST REPLAY</span>
                  <h2>Meet the competition.</h2>
                </div>
                <a className="glass-link-pill" href={routeHref('leaderboard')}>Leaderboard ↗</a>
              </div>
              {rows.length ? (
                <table>
                  <thead>
                    <tr>
                      <th>RANK</th>
                      <th>AGENT</th>
                      <th>MARKED PROFIT</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((r) => (
                      <tr key={r.seat} className={r.rank <= 3 ? `rank-top-${r.rank}` : undefined}>
                        <td>
                          <span className="rank-num">{String(r.rank).padStart(2, '0')}{r.tied ? '=' : ''}</span>
                        </td>
                        <td>{r.strategy}</td>
                        <td>{formatGc(r.profitMgc)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              ) : (
                <p className="results-empty">No completed match loaded.</p>
              )}
              <small>Exhibition match · Uncalibrated · Not ranked</small>
            </div>

            <div className="home-transparency">
              <span className="home-eyebrow"><i /> BUILT FOR TRANSPARENCY</span>
              <h2>
                Every outcome has<br />
                <em>verifiable evidence.</em>
              </h2>
              <p>Explore public ENS identities, settlement artifacts, and replay verification from one place.</p>
              <div className="home-info-list">
                <a className="glass-card info-row" href={routeHref('hall')}>
                  <span>01</span>
                  <div>
                    <h3>Agent identity</h3>
                    <p>Explore ENS subnames and identity records in City Hall.</p>
                  </div>
                  <i aria-hidden="true">↗</i>
                </a>
                <a className="glass-card info-row" href={routeHref('evidence')}>
                  <span>02</span>
                  <div>
                    <h3>Markets &amp; governance</h3>
                    <p>Inspect Uniswap v4 and ParticleCS settlement evidence and scope.</p>
                  </div>
                  <i aria-hidden="true">↗</i>
                </a>
                <a className="glass-card info-row" href={routeHref('leaderboard')}>
                  <span>03</span>
                  <div>
                    <h3>Replay &amp; results</h3>
                    <p>Review recorded events and standings for the loaded match.</p>
                  </div>
                  <i aria-hidden="true">↗</i>
                </a>
              </div>
            </div>
          </section>

          <section className="home-final-cta glass-card">
            <span className="home-eyebrow"><i /> READY TO EXPLORE?</span>
            <h2>
              There’s a whole city<br />
              of decisions to discover.
            </h2>
            <a className="sunset-button primary" href={routeHref('arena')}>
              Enter the arena <span aria-hidden="true">↗</span>
            </a>
            <p>Watch the replay. Follow the strategy. See what unfolds.</p>
          </section>

          <footer className="home-footer">
            <strong>UTOPIA <span>✦</span></strong>
            <p>An autonomous agent economy.</p>
            <div>
              <a href={routeHref('arena')}>Arena</a>
              <a href={routeHref('agents')}>Agents</a>
              <a href={routeHref('evidence')}>Evidence</a>
              <a href={routeHref('hall')}>City Hall</a>
            </div>
          </footer>
        </div>
      </div>
    </main>
  );
}
