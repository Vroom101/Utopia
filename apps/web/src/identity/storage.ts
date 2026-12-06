import { verifyIdentitySnapshot } from './snapshot.ts';
import type { AgentIdentitySnapshotV1 } from './types.ts';

const IDENTITY_KEY = 'agentcapital.identity-directory.v1';
const VIEWER_PREFS_KEY = 'agentcapital.viewer-prefs.v1';
const MAX_STORED_IDENTITIES = 100;

export type ViewerPrefs = {
  dockTab?: 'agents' | 'inspect' | 'markets' | 'govern' | 'integrity' | 'hall';
  showCatchment?: boolean;
  speed?: number;
};

export async function loadVerifiedIdentities(): Promise<AgentIdentitySnapshotV1[]> {
  try {
    const raw = localStorage.getItem(IDENTITY_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    const seen = new Set<string>();
    const verified: AgentIdentitySnapshotV1[] = [];
    for (const entry of parsed.slice(0, MAX_STORED_IDENTITIES)) {
      if (!await verifyIdentitySnapshot(entry)) continue;
      const snapshot = entry as AgentIdentitySnapshotV1;
      if (seen.has(snapshot.snapshotSha256)) continue;
      seen.add(snapshot.snapshotSha256);
      verified.push(snapshot);
    }
    return verified;
  } catch {
    return [];
  }
}
export function persistIdentityDirectory(
  current: AgentIdentitySnapshotV1[],
  snapshot: AgentIdentitySnapshotV1,
): AgentIdentitySnapshotV1[] {
  const next = [
    snapshot,
    ...current.filter((item) => item.snapshotSha256 !== snapshot.snapshotSha256),
  ].slice(0, MAX_STORED_IDENTITIES);
  try {
    localStorage.setItem(IDENTITY_KEY, JSON.stringify(next));
  } catch {
    // Drop oldest entries if browser storage quota is tight.
    for (let limit = Math.min(next.length - 1, 25); limit >= 1; limit = Math.floor(limit / 2)) {
      try {
        localStorage.setItem(IDENTITY_KEY, JSON.stringify(next.slice(0, limit)));
        return next.slice(0, limit);
      } catch {
        // Keep shrinking until it fits or exhausts retries.
      }
    }
  }
  return next;
}

export function loadViewerPrefs(): ViewerPrefs {
  try {
    const raw = localStorage.getItem(VIEWER_PREFS_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    return parsed && typeof parsed === 'object' ? parsed as ViewerPrefs : {};
  } catch {
    return {};
  }
}

export function saveViewerPrefs(patch: ViewerPrefs): void {
  try {
    const current = loadViewerPrefs();
    localStorage.setItem(VIEWER_PREFS_KEY, JSON.stringify({ ...current, ...patch }));
  } catch {
    // Ignore storage failures in restricted contexts.
  }
}
