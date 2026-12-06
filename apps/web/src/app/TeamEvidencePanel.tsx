import { useState } from 'react';
import type { ChangeEvent } from 'react';
import { readContractOverlay, readContractReport, readGovernanceDisplay, readIdentityRoster, readMarketOperations } from '../replay/team-evidence.ts';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { Panel } from './RetailPanels.tsx';

export type IdentityRoster = ReturnType<typeof readIdentityRoster>;

export function TeamEvidencePanel({ replay, turn, onRoster, onGovernance }: {
  replay: RetailReplay;
  turn: string;
  onRoster: (roster: IdentityRoster) => void;
  onGovernance: (evidence: GovernanceEvidenceV1) => void;
}) {
  const [overlay, setOverlay] = useState<ReturnType<typeof readContractOverlay>>();
  const [report, setReport] = useState<ReturnType<typeof readContractReport>>();
  const [operations, setOperations] = useState<ReturnType<typeof readMarketOperations>>([]);
  const [message, setMessage] = useState('');

  async function load(event: ChangeEvent<HTMLInputElement>, kind: 'roster' | 'overlay' | 'report' | 'governance' | 'operations') {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    try {
      if (file.size > 8 * 1024 * 1024) throw new Error('Evidence must be at most 8 MB.');
      const data: unknown = JSON.parse(await file.text());
      if (kind === 'roster') onRoster(readIdentityRoster(data, replay));
      if (kind === 'overlay') {
        setOverlay(readContractOverlay(data));
        setReport(undefined);
        setOperations([]);
      }
      if (kind === 'report' && overlay) setReport(readContractReport(data, overlay));
      if (kind === 'governance') onGovernance(readGovernanceDisplay(data));
      if (kind === 'operations' && overlay) setOperations(readMarketOperations(data, overlay));
      setMessage('Evidence file loaded.');
    } catch (error) {
      setMessage(error instanceof Error ? error.message : 'Invalid evidence file.');
    }
  }

  return <Panel title="Match sidecars" subtitle="Review separately supplied U3/U4 artifacts">
    <div className="identity-profile">
      <label>Identity roster <input type="file" accept=".json" onChange={(event) => void load(event, 'roster')} /></label>
      <label>Contract references <input type="file" accept=".json" onChange={(event) => void load(event, 'overlay')} /></label>
      <label>U3 verifier report <input type="file" accept=".json" disabled={!overlay} onChange={(event) => void load(event, 'report')} /></label>
      <label>U4 market operations <input type="file" accept=".json" disabled={!overlay} onChange={(event) => void load(event, 'operations')} /></label>
      <label>Governance references <input type="file" accept=".json" onChange={(event) => void load(event, 'governance')} /></label>
      {message && <p role="status">{message}</p>}
      {overlay && <>
        <h4>Supplied transaction references · chain {overlay.chainId}</h4>
        <dl className="profile-facts">
          <div><dt>Attempt ID</dt><dd>{overlay.attemptId}</dd></div>
          <div><dt>Binding digest</dt><dd>{overlay.bindingDigest}</dd></div>
          <div><dt>Completion transaction</dt><dd>{overlay.completionTxHash}</dd></div>
          <div><dt>Turn {turn}</dt><dd>{overlay.turns.get(turn)?.join(' · ') || 'No references supplied'}</dd></div>
        </dl>
      </>}
      {report && <>
        <h4>Supplied U3 result · {report.overall}</h4>
        {report.logicalMatchId && <dl className="profile-facts"><div><dt>Logical Match ID</dt><dd>{report.logicalMatchId}</dd></div></dl>}
        <p>Native replay {report.A_nativeReplay} · Reconciliation {report.B_contractReconciliation} · Chain evidence {report.C_chainEvidence}</p>
        <p>TRUSTED_LOCAL_RPC · EXECUTION_NOT_VERIFIED · UNCALIBRATED · RANKED_NOT_AUTHORIZED</p>
        <p className="identity-muted">Sidecar anchors match. The viewer shows the supplied verifier result as a separate reference.</p>
      </>}
      {operations.filter((row) => row.turn === turn).map((row) => <dl key={row.logicalKey} className="profile-facts">
        <div><dt>{row.kind} · Ordinal {row.ordinal}</dt><dd>{row.logicalKey}</dd></div>
        <div><dt>Payload commitment</dt><dd>{row.payloadCommitment}</dd></div>
        <div><dt>Transaction reference</dt><dd>{row.txHash}</dd></div>
      </dl>)}
    </div>
  </Panel>;
}
