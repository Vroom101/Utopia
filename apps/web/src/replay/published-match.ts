import { sha256 } from 'viem';
import { ReplayPlayer } from './player.ts';
import { readContractOverlay, readContractReport, readMarketOperations } from './team-evidence.ts';

export interface PublishedMatchEvidence {
  overlay: ReturnType<typeof readContractOverlay>;
  report: ReturnType<typeof readContractReport>;
  operations: ReturnType<typeof readMarketOperations>;
}

// Pin from the published bytes at source commit
// 2d57543c7ae2b6a8dca293b62a64240a007980b1, not a producer runtime claim.
export const QUAL2_PUBLICATION_SHA256 = '8e3a0fa8204d0ea5447b00132fb2423e07cbaac6e0a1c6116c6146a3f6ee1143';
const object = (input: unknown): input is Record<string, unknown> => !!input && typeof input === 'object' && !Array.isArray(input);
const digest = (bytes: Uint8Array) => sha256(bytes).slice(2);

/** Load byte-pinned historical evidence, never execute an Agent or transaction. */
export async function loadPublishedMatch(baseUrl: URL, manifestSha256: string, fetcher: typeof fetch = fetch) {
  if (!/^[a-f0-9]{64}$/.test(manifestSha256)) throw new Error('A trusted publication-manifest SHA-256 pin is required.');
  async function bytes(name: string, limit: number) {
    const response = await fetcher(new URL(name, baseUrl), { credentials: 'omit' });
    if (!response.ok) throw new Error('Published Match file unavailable: ' + name);
    const declared = Number(response.headers.get('Content-Length'));
    if (declared > limit) throw new Error('Published Match file exceeds size limit: ' + name);
    const data = new Uint8Array(await response.arrayBuffer());
    if (data.length > limit) throw new Error('Published Match file exceeds size limit: ' + name);
    return data;
  }
  const manifestBytes = await bytes('publication-manifest.json', 1024 * 1024);
  if (digest(manifestBytes) !== manifestSha256) throw new Error('Publication manifest SHA-256 does not match its trusted pin.');
  const manifest: unknown = JSON.parse(new TextDecoder().decode(manifestBytes));
  if (!object(manifest) || manifest.format !== 'utopia-contract-publication/v1' || !Array.isArray(manifest.files)) throw new Error('Unsupported Match publication.');
  const manifestFiles = manifest.files as unknown[];
  const paths = {
    'replay-viewer-input.json': 'replay/replay-viewer-input.json',
    'contract-evidence-ref.json': 'replay/contract-evidence-ref.json',
    'operations.json': 'contract-match-v1/settlement/operations.json',
    'report.json': 'report.json', 'viewer-report.json': 'viewer-report.json',
  };
  const files = await Promise.all(Object.entries(paths).map(async ([name, path]) => {
    const entries = manifestFiles.filter((row: unknown) => object(row) && row.path === path);
    if (entries.length !== 1 || !object(entries[0]) || !/^[a-f0-9]{64}$/.test(String(entries[0].sha256))) throw new Error('Publication index has missing or duplicate file: ' + name);
    const data = await bytes(name, name === 'replay-viewer-input.json' ? 32 * 1024 * 1024 : 8 * 1024 * 1024);
    if (digest(data) !== entries[0].sha256 || String(data.length) !== entries[0].bytes) throw new Error('Published file bytes do not match the manifest: ' + name);
    return [name, JSON.parse(new TextDecoder().decode(data))] as const;
  }));
  const raw = Object.fromEntries(files);
  const player = new ReplayPlayer();
  const replay = player.loadRetail(raw['replay-viewer-input.json'], raw['viewer-report.json']);
  const overlay = readContractOverlay(raw['contract-evidence-ref.json'], raw['report.json']);
  const report = readContractReport(raw['report.json'], overlay, replay);
  const operations = readMarketOperations(raw['operations.json'], overlay, replay);
  const evidence: PublishedMatchEvidence = { overlay, report, operations };
  return { replay, viewerReport: raw['viewer-report.json'] as unknown, evidence, raw: raw as Record<string, unknown> };
}

export function loadPublishedQual2(fetcher: typeof fetch = fetch) {
  const base = new URL('./assets/matches/qual2/', document.baseURI);
  return loadPublishedMatch(base, QUAL2_PUBLICATION_SHA256, fetcher);
}
