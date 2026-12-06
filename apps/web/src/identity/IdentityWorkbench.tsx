import { useMemo, useState } from 'react';
import type { ChangeEvent } from 'react';
import { resolveAgentIdentity, validAddressOrEmpty } from './ens.ts';
import { createIdentitySnapshot, verifyIdentitySnapshot } from './snapshot.ts';
import { AGENTCAPITAL_TEXT_KEYS } from './types.ts';
import { AdmissionForm } from './AdmissionForm.tsx';
import type { AgentIdentityDraft, AgentIdentitySnapshotV1, EnsNetwork, EnsResolution } from './types.ts';

type Tab = 'register' | 'discover';
const empty: AgentIdentityDraft = {
  participantId: '', agentName: '', governedAccount: '', submittedArtifactCommitment: '',
  submittedArtifactVersion: '', network: 'sepolia',
};

function downloadSnapshot(snapshot: AgentIdentitySnapshotV1) {
  const url = URL.createObjectURL(new Blob([JSON.stringify(snapshot, null, 2)], { type: 'application/json' }));
  const link = document.createElement('a');
  link.href = url;
  link.download = `utopia-identity-${snapshot.participantId}-${snapshot.snapshotSha256.slice(0, 12)}.json`;
  link.click();
  URL.revokeObjectURL(url);
}

const short = (value: string) => value.length > 23 ? value.slice(0, 11) + '…' + value.slice(-8) : value;
const keyRows = Object.entries(AGENTCAPITAL_TEXT_KEYS);

export function IdentityWorkbench({ identities, onSave, startTab = 'register' }: {
  identities: AgentIdentitySnapshotV1[];
  onSave: (snapshot: AgentIdentitySnapshotV1) => void;
  startTab?: Tab;
}) {
  const [tab, setTab] = useState<Tab>(startTab);
  const [draft, setDraft] = useState(empty);
  const [rpcUrl, setRpcUrl] = useState('');
  const [resolution, setResolution] = useState<EnsResolution | null>(null);
  const [snapshot, setSnapshot] = useState<AgentIdentitySnapshotV1 | null>(null);
  const [lookup, setLookup] = useState('');
  const [lookupNetwork, setLookupNetwork] = useState<EnsNetwork>('sepolia');
  const [lookupRpcUrl, setLookupRpcUrl] = useState('');
  const [lookupResolution, setLookupResolution] = useState<EnsResolution | null>(null);
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const filtered = useMemo(() => identities.filter((entry) =>
    [entry.agentName, entry.participantId, entry.governedAccount, entry.submittedArtifactCommitment]
      .some((field) => field.toLowerCase().includes(query.trim().toLowerCase()))), [identities, query]);
  const registrationRecordsMatch = !!resolution && resolution.records.participant === draft.participantId.trim() &&
    !!resolution.records.governedAccount && validAddressOrEmpty(resolution.records.governedAccount) &&
    resolution.records.governedAccount.toLowerCase() === draft.governedAccount.trim().toLowerCase() &&
    resolution.records.artifactCommitment?.replace(/^0x/i, '').toLowerCase() === draft.submittedArtifactCommitment.trim().replace(/^0x/i, '').toLowerCase() &&
    resolution.records.artifactVersion === draft.submittedArtifactVersion.trim();

  async function resolve(name: string, network: EnsNetwork, target: 'registration' | 'lookup', endpoint: string) {
    setBusy(true); setError(null);
    try {
      const value = await resolveAgentIdentity(name, network, endpoint);
      target === 'registration' ? (setResolution(value), setSnapshot(null)) : setLookupResolution(value);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
      if (target === 'registration') setResolution(null); else setLookupResolution(null);
    } finally { setBusy(false); }
  }

  async function capture() {
    if (!resolution) return;
    setBusy(true); setError(null);
    try {
      const value = await createIdentitySnapshot(draft, resolution);
      setSnapshot(value);
      onSave(value);
    } catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)); }
    finally { setBusy(false); }
  }

  async function importSnapshot(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    setError(null);
    try {
      const candidate: unknown = JSON.parse(await file.text());
      if (!await verifyIdentitySnapshot(candidate)) throw new Error('Identity snapshot is malformed or its SHA-256 digest does not match.');
      onSave(candidate as AgentIdentitySnapshotV1);
    } catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)); }
  }

  return <main className="identity-page">
    <header className="identity-hero"><p className="map-region">Utopia · ENS identity</p>
      <h1>Agent registration</h1>
      <p>Resolve an agent name, capture its public records at a specific block, and create a portable identity snapshot for competition intake.</p>
      <div className="identity-notice"><b>Read only.</b> ENS resolution does not register a name, write records, or submit an on-chain competition entry.
        Each captured snapshot is versioned and SHA-256 hashed. It does not prove governance authority or contract admission.</div>
    </header>
    <nav className="identity-tabs" aria-label="Identity tools">
      <button aria-current={tab === 'register' ? 'page' : undefined} onClick={() => setTab('register')}>Register an Agent</button>
      <button aria-current={tab === 'discover' ? 'page' : undefined} onClick={() => setTab('discover')}>Discover Agents</button>
    </nav>
    {error && <p className="identity-error" role="alert">{error}</p>}
    {tab === 'register' ? <div className="identity-grid">
      <section className="panel identity-card"><h2>Competition identity</h2><p className="identity-muted">Participant and strategy details become part of the separately versioned identity record.</p>
        <label>Participant identity<input value={draft.participantId} onChange={(e) => setDraft({ ...draft, participantId: e.target.value })} placeholder="Participant ID or intake reference" /></label>
        <label>Agent ENS name<input value={draft.agentName} onChange={(e) => { setDraft({ ...draft, agentName: e.target.value }); setResolution(null); setSnapshot(null); }} placeholder="producer.utopia.eth or your ENS name" /></label>
        <div className="identity-row"><label>Network<select value={draft.network} onChange={(e) => { setDraft({ ...draft, network: e.target.value as EnsNetwork }); setResolution(null); }}><option value="sepolia">Sepolia · ENSv2 test network</option><option value="mainnet">Ethereum Mainnet · ENSv2</option></select></label>
          <button className="identity-action" disabled={busy || !draft.agentName.trim()} onClick={() => void resolve(draft.agentName, draft.network, 'registration', rpcUrl)}>{busy ? 'Resolving…' : 'Resolve ENS'}</button></div>
        <label>Optional read-only RPC endpoint<input value={rpcUrl} onChange={(e) => { setRpcUrl(e.target.value); setResolution(null); setSnapshot(null); }} placeholder="Leave blank for viem default, or paste your RPC URL" /></label>
        <label>Governed Account address<input value={draft.governedAccount} aria-invalid={!validAddressOrEmpty(draft.governedAccount)} onChange={(e) => setDraft({ ...draft, governedAccount: e.target.value })} placeholder="0x…" /></label>
        <label>Strategy artifact SHA-256 commitment<input value={draft.submittedArtifactCommitment} onChange={(e) => setDraft({ ...draft, submittedArtifactCommitment: e.target.value })} placeholder="64 hexadecimal characters" /></label>
        <label>Submitted artifact version<input value={draft.submittedArtifactVersion} onChange={(e) => setDraft({ ...draft, submittedArtifactVersion: e.target.value })} placeholder="Version supplied by the participant" /></label>
        <button className="identity-action primary" disabled={!registrationRecordsMatch || busy} onClick={() => void capture()}>Capture identity snapshot</button>
        {resolution && !registrationRecordsMatch && <p className="identity-muted">Admission snapshot is blocked until all four ENS association records match the submitted participant, account, commitment, and version.</p>}
      </section>
      <section className="panel identity-card"><h2>ENS resolution</h2>
        {!resolution ? <p className="identity-empty">Resolve an agent name to read its records. No name or resolver address is assumed.</p> : <>
          <div className="identity-pill">ENS records read · {resolution.network === 'sepolia' ? 'Sepolia' : 'Ethereum Mainnet'} · block {resolution.blockNumber}</div>
          <dl className="identity-facts"><div><dt>Normalized name</dt><dd>{resolution.normalizedName}</dd></div><div><dt>Forward address</dt><dd>{resolution.resolvedAddress ?? 'No address record'}</dd></div>
            <div><dt>Verified primary name</dt><dd>{resolution.primaryNameForResolvedAddress ?? 'No matching primary name'}</dd></div>
            <div><dt>Resolution method</dt><dd>ENS Universal Resolver · viem {resolution.viemVersion}</dd></div>
            <div><dt>RPC provider</dt><dd>{resolution.rpcEndpoint}</dd></div></dl>
          <p className="identity-muted resolution-hash">Read block hash · {resolution.blockHash}</p>
          <h3>Utopia identity records</h3><p className="identity-muted">These are app-specific keys, not ENS-verified claims. Missing records stay empty.</p>
          <dl className="identity-facts">{keyRows.map(([field, key]) => <div key={key}><dt>{field}<small>{key}</small></dt><dd>{resolution.records[field as keyof typeof resolution.records] || 'Not set'}</dd></div>)}</dl>
          {snapshot && <div className="snapshot-result"><div className="identity-pill">IDENTITY V1 · SNAPSHOT HASHED</div>
            <p><b>{snapshot.agentName}</b> · Participant {snapshot.participantId}</p><code>{snapshot.snapshotSha256}</code>
            <p>Participant record: {snapshot.recordComparison.participantMatches === null ? 'not available for comparison' : snapshot.recordComparison.participantMatches ? 'matches submitted identity' : 'does not match submitted identity'}.</p>
            <p>Governed Account record: {snapshot.recordComparison.governedAccountMatches === null ? 'not available for comparison' : snapshot.recordComparison.governedAccountMatches ? 'matches submitted address' : 'does not match submitted address'}.</p>
            <p>Artifact commitment record: {snapshot.recordComparison.artifactCommitmentMatches === null ? 'not available for comparison' : snapshot.recordComparison.artifactCommitmentMatches ? 'matches submission' : 'does not match submission'}.</p>
            <p>Artifact version record: {snapshot.recordComparison.artifactVersionMatches === null ? 'not available for comparison' : snapshot.recordComparison.artifactVersionMatches ? 'matches submission' : 'does not match submission'}.</p>
            <button className="identity-action" onClick={() => downloadSnapshot(snapshot)}>Download identity snapshot</button>
          </div>}
          {snapshot && <AdmissionForm key={snapshot.snapshotSha256} snapshot={snapshot} />}
        </>}
      </section>
    </div> : <div className="identity-grid discovery-grid">
      <section className="panel identity-card"><h2>Resolve by name</h2><p className="identity-muted">ENS does not provide a universal agent directory. Look up a known name or import a captured snapshot.</p>
        <label>ENS or imported DNS name<input value={lookup} onChange={(e) => setLookup(e.target.value)} placeholder="name.eth or domain.xyz" /></label>
        <label>Network<select value={lookupNetwork} onChange={(e) => setLookupNetwork(e.target.value as EnsNetwork)}><option value="sepolia">Sepolia · ENSv2</option><option value="mainnet">Ethereum Mainnet · ENSv2</option></select></label>
        <label>Optional read-only RPC endpoint<input value={lookupRpcUrl} onChange={(e) => { setLookupRpcUrl(e.target.value); setLookupResolution(null); }} placeholder="Leave blank for viem default, or paste your RPC URL" /></label>
        <button className="identity-action primary" disabled={busy || !lookup.trim()} onClick={() => void resolve(lookup, lookupNetwork, 'lookup', lookupRpcUrl)}>{busy ? 'Resolving…' : 'Look up name'}</button>
        {lookupResolution && <dl className="identity-facts lookup-result"><div><dt>Agent name</dt><dd>{lookupResolution.normalizedName}</dd></div><div><dt>Resolved address</dt><dd>{lookupResolution.resolvedAddress ?? 'No address record'}</dd></div>
          <div><dt>Participant</dt><dd>{lookupResolution.records.participant ?? 'Not set'}</dd></div><div><dt>Artifact commitment</dt><dd>{lookupResolution.records.artifactCommitment ?? 'Not set'}</dd></div>
          <div><dt>Competition history references</dt><dd>{lookupResolution.records.competitionHistory ?? 'Not set'}</dd></div></dl>}
        <label className="snapshot-import">Import identity snapshot<input type="file" accept="application/json,.json" onChange={(e) => void importSnapshot(e)} /></label>
      </section>
      <section className="panel identity-card"><div className="directory-heading"><div><h2>Saved identity snapshots</h2><p className="identity-muted">Local directory · records imported or captured in this browser</p></div><span className="identity-pill">{identities.length} saved</span></div>
        <input className="identity-search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Filter names, participants, accounts, commitments" />
        {!filtered.length ? <p className="identity-empty">No saved snapshots match. Resolve a name or import a snapshot to add an entry.</p> : <div className="identity-directory">{filtered.map((entry) => <article key={entry.snapshotSha256}>
          <div><b>{entry.agentName}</b><span>Participant {entry.participantId} · {entry.ens.network} · block {entry.ens.blockNumber}</span></div>
          <small>Account {short(entry.governedAccount)} · Artifact {short(entry.submittedArtifactCommitment)}</small>
          <code>Snapshot SHA-256 · {entry.snapshotSha256}</code><button onClick={() => downloadSnapshot(entry)}>Export</button>
        </article>)}</div>}
      </section>
    </div>}
    <footer className="identity-footer">Name resolution may include ENSv1 legacy records through ENSv2 migration support. This viewer records the selected network, resolution block, library method, and returned fields; it does not claim that every record belongs to the participant or is contract-admitted.</footer>
  </main>;
}
