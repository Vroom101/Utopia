export const ROUTES = ['home', 'arena', 'agents', 'competitions', 'leaderboard', 'evidence', 'hall', 'compare', 'me', 'duel'] as const;
/** Routes in the main navigation. 'me' (My Agents) opens from the wallet menu; 'compare' from the Leaderboard and My Agents. */
export const NAV_ROUTES = ['home', 'arena', 'agents', 'competitions', 'leaderboard', 'evidence', 'hall'] as const;
export type Route = typeof ROUTES[number];

export function parseRoute(hash: string): Route {
  const name = hash.replace(/^#\/?/, '').split(/[?/]/)[0] ?? '';
  return (ROUTES as readonly string[]).includes(name) ? name as Route : 'home';
}
export const routeHref = (route: Route): string => '#/' + route;
