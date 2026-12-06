// Live Sepolia refresh of the verified ENS identities. An RPC failure is never evidence that a name is unregistered.
import type { EnsAgent } from './ens-city.ts';
import { PARENT_NAME } from './ens-city.ts';

/** Working public Sepolia read-only RPC documented in the frontend handoff. */
export const SEPOLIA_PUBLIC_RPC = 'https://ethereum-sepolia-rpc.publicnode.com';

export type LiveStatus = 'VERIFIED' | 'LAST_VERIFIED_REFRESH_UNAVAILABLE' | 'RPC_UNAVAILABLE' | 'CONFIRMED_UNREGISTERED' | 'DIFFERS';
export interface LiveResult { status: LiveStatus; attempts: number; detail: string; block?: string }

export interface LiveResolution {
  blockNumber: string;
  records: { participant: string | null; governedAccount: string | null; artifactCommitment: string | null; artifactVersion: string | null; competitionHistory: string | null };
  registration?: { registry: string; resolver: string; owner: string; expiry: string; tokenId: string } | null;
}
export type Resolver = (name: string) => Promise<LiveResolution>;

const same = (a: string | null | undefined, b: string | null | undefined) => (a ?? '').toLowerCase() === (b ?? '').toLowerCase();

/** What differs between a live resolution and the verified manifest entry (empty = matches). */
export function differences(agent: EnsAgent, live: LiveResolution): string[] {
  const out: string[] = [], r = live.registration!;
  if (!same(r.owner, agent.owner)) out.push(`owner ${r.owner}`);
  if (!same(r.registry, agent.registry)) out.push('registry');
  if (!same(r.resolver, agent.resolver)) out.push('resolver');
  if (r.expiry !== agent.expiry) out.push('expiry');
  if (r.tokenId !== agent.tokenId) out.push('token ID');
  const rec = live.records;
  if (!same(rec.participant, agent.participant)) out.push('participant record');
  if (!same(rec.artifactCommitment, agent.artifactCommitment)) out.push('artifact commitment');
  if (rec.artifactVersion !== agent.artifactVersion) out.push('artifact version');
  if (rec.competitionHistory !== agent.competitionHistory) out.push('competition history');
  if (rec.governedAccount) out.push('governedAccount is no longer empty');
  return out;
}

interface Options { retries?: number; delayMs?: number; sleep?: (ms: number) => Promise<void>; control?: Resolver }

/**
 * Resolve with bounded retries. `registration: null` can come from a transient RPC error, so it is only reported as
 * CONFIRMED_UNREGISTERED when every attempt returned null AND the parent namespace (a control) registers on the same endpoint.
 */
export async function refreshAgent(agent: EnsAgent, resolve: Resolver, options: Options = {}): Promise<LiveResult> {
  const retries = Math.max(1, Math.min(options.retries ?? 3, 5));
  const sleep = options.sleep ?? ((ms: number) => new Promise<void>((done) => setTimeout(done, ms)));
  let nulls = 0, failures = 0, lastError = '';
  for (let attempt = 1; attempt <= retries; attempt++) {
    try {
      const live = await resolve(agent.name);
      if (live.registration) {
        const diff = differences(agent, live);
        return diff.length
          ? { status: 'DIFFERS', attempts: attempt, block: live.blockNumber, detail: 'Differs from the verified manifest: ' + diff.join(', ') }
          : { status: 'VERIFIED', attempts: attempt, block: live.blockNumber, detail: 'Live Sepolia read matches the verified manifest.' };
      }
      nulls++;
    } catch (error) { failures++; lastError = error instanceof Error ? error.message : String(error); }
    if (attempt < retries) await sleep((options.delayMs ?? 400) * attempt);
  }
  if (failures === 0 && nulls === retries) {
    // Every read answered but found nothing: confirm the endpoint is healthy with the parent namespace before trusting that.
    try {
      const control = await (options.control ?? resolve)(PARENT_NAME);
      if (control.registration) return { status: 'CONFIRMED_UNREGISTERED', attempts: retries, detail: 'The endpoint resolves the parent namespace but returns no registration for this name.' };
    } catch (error) { lastError = error instanceof Error ? error.message : String(error); }
  }
  return {
    status: 'LAST_VERIFIED_REFRESH_UNAVAILABLE', attempts: retries,
    detail: `Live refresh unavailable after ${retries} attempts${lastError ? ' (' + lastError.slice(0, 120) + ')' : ' (empty registration responses are not proof of absence)'}. Showing the last verified registration.`,
  };
}

/** Same classification when no verified baseline exists: failures are RPC_UNAVAILABLE, never "unregistered". */
export async function probeName(name: string, resolve: Resolver, options: Options = {}): Promise<LiveResult> {
  const placeholder = { name } as EnsAgent;
  const result = await refreshAgent(placeholder, async (n) => {
    const live = await resolve(n);
    // No baseline to compare: treat any registration as verified-by-read by echoing it back into an equal comparison.
    return live.registration ? { ...live, registration: live.registration } : live;
  }, { ...options, });
  return result.status === 'DIFFERS' || result.status === 'VERIFIED' ? { ...result, status: 'VERIFIED', detail: 'Registered on Sepolia.' }
    : result.status === 'LAST_VERIFIED_REFRESH_UNAVAILABLE' ? { ...result, status: 'RPC_UNAVAILABLE', detail: result.detail.replace(' Showing the last verified registration.', '') } : result;
}
