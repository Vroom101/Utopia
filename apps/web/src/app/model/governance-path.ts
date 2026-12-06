import type { GovernanceEvidenceV1 } from '../../identity/governance.ts';

export type StageStatus = 'RECORDED' | 'REJECTED' | 'NOT_REACHED' | 'NOT_SUPPLIED' | 'EXAMPLE';
export interface Stage { id: string; label: string; status: StageStatus; detail: string }

/**
 * The mandatory path: Engine action → official BasicAccount permission → GovernedMarketAdapter → Uniswap settlement.
 * Each stage reflects only evidence for that stage; a successful outer transaction never implies the inner ones.
 */
export function authorizationPath({ engineSwaps, evidence }: { engineSwaps: number; evidence: GovernanceEvidenceV1 | undefined }): Stage[] {
  const engine: Stage = { id: 'engine', label: 'Engine-authorized action',
    status: engineSwaps > 0 ? 'RECORDED' : 'NOT_SUPPLIED', detail: `${engineSwaps} swap actions recorded by the Engine in this replay` };
  const supplied = evidence !== undefined;
  const example = evidence?.evidenceClass === 'ILLUSTRATIVE_FIXTURE';
  const ops = evidence?.marketOperations ?? [];
  const rejected = ops.some((op) => op.status === 'REJECTED');
  const authorized = ops.some((op) => op.status === 'AUTHORIZED' && op.transactionReference);
  const rest = (label: string, id: string, detail: string): Stage => ({ id, label,
    status: example ? 'EXAMPLE' : rejected ? 'NOT_REACHED' : 'NOT_SUPPLIED', detail });
  const permission: Stage = !supplied ? rest('Official BasicAccount permission check', 'permission', 'No governance evidence supplied')
    : example ? rest('Official BasicAccount permission check', 'permission', 'Illustrative layout only')
    : rejected ? { id: 'permission', label: 'Official BasicAccount permission check', status: 'REJECTED', detail: 'Operation rejected by the account' }
    : authorized ? { id: 'permission', label: 'Official BasicAccount permission check', status: 'RECORDED', detail: 'Authorized operation with transaction reference' }
    : rest('Official BasicAccount permission check', 'permission', 'No authorized operation with a transaction reference');
  const adapter = rest('GovernedMarketAdapter', 'adapter', 'Adapter outcome is not part of the supplied evidence format');
  const settlement = rest('Uniswap settlement', 'settlement', 'Combined governed execution pending; inner settlement outcome not supplied');
  return [engine, permission, adapter, settlement];
}
