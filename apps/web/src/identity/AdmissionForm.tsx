import { useState } from 'react';
import type { FormEvent } from 'react';
import { admissionSigningTextV2 } from './admission-v2.ts';
import type { IdentityAdmissionV2Message } from './admission-v2.ts';
import type { AgentIdentitySnapshotV1 } from './types.ts';
import { useWallet } from '../app/wallet/WalletContext.tsx';
import { sameAddress, walletErrorMessage } from '../app/wallet/wallet.ts';

type ResponseBody =
  | { status: 'CHALLENGE_ISSUED'; message: IdentityAdmissionV2Message }
  | { status: 'ADMITTED'; submissionId: string; seatId: string }
  | { status: 'REJECTED'; reason: string };

async function post(path: string, body: object): Promise<ResponseBody> {
  const response = await fetch('/api/admission/' + path, {
    method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body), signal: AbortSignal.timeout(30_000),
  });
  if (!response.headers.get('content-type')?.includes('application/json')) {
    return { status: 'REJECTED', reason: 'ADMISSION_SERVICE_UNAVAILABLE' };
  }
  const result = await response.json() as Partial<ResponseBody> | null;
  if (result?.status === 'REJECTED' && typeof result.reason === 'string') return { status: 'REJECTED', reason: result.reason };
  if (response.ok && result?.status === 'CHALLENGE_ISSUED' &&
      result.message?.schemaVersion === 'agentcapital.identity-admission.v2') {
    return { status: 'CHALLENGE_ISSUED', message: result.message };
  }
  if (response.ok && result?.status === 'ADMITTED' && typeof result.submissionId === 'string' &&
      result.submissionId.length > 0 && typeof result.seatId === 'string' && /^[0-5]$/.test(result.seatId)) {
    return { status: 'ADMITTED', submissionId: result.submissionId, seatId: result.seatId };
  }
  return { status: 'REJECTED', reason: 'INVALID_SERVICE_RESPONSE' };
}

export function AdmissionForm({ snapshot }: { snapshot: AgentIdentitySnapshotV1 }) {
  const [controller, setController] = useState('');
  const [challenge, setChallenge] = useState<IdentityAdmissionV2Message>();
  const [controllerSignature, setControllerSignature] = useState('');
  const [accountSignature, setAccountSignature] = useState('');
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState('Local identity preview');
  const [receipt, setReceipt] = useState<{ submissionId: string; seatId: string }>();
  const wallet = useWallet();
  const [signError, setSignError] = useState('');
  async function signWithWallet() {
    if (!challenge) return;
    setSignError('');
    // The server verifies this EIP-191 signature against the challenge's authorized ENS controller, so only that account can sign.
    if (!sameAddress(wallet.address, challenge.authorizedEnsController)) {
      setSignError(`Connect the ENS controller ${challenge.authorizedEnsController} in MetaMask to sign.`);
      return;
    }
    try { setControllerSignature(await wallet.signMessage(admissionSigningTextV2(challenge))); }
    catch (reason) { setSignError(walletErrorMessage(reason)); }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setBusy(true);
    setStatus(challenge ? 'Admission submitted' : 'Authentication pending');
    try {
      const result = challenge
        ? await post('submit', { snapshot, proof: {
            ...challenge, ensControllerSignature: controllerSignature.trim(), governedAccountSignature: accountSignature.trim(),
          } })
        : await post('challenge', { snapshot, controller: controller.trim() });
      if (result.status === 'REJECTED') {
        setStatus(result.reason === 'AUTHENTICATION_REQUIRED'
          ? 'Authentication pending. Sign in through the competition host.'
          : 'Admission rejected · ' + result.reason.replaceAll('_', ' ').toLowerCase());
      } else if (result.status === 'CHALLENGE_ISSUED') {
        if (result.message.ensChainId !== snapshot.ens.chainId || result.message.chainId !== snapshot.ens.chainId ||
            result.message.accountChainId !== snapshot.accountChainId || result.message.identitySnapshotSha256 !== snapshot.snapshotSha256) {
          setStatus('Admission rejected · service challenge has a different network or identity binding.');
          return;
        }
        setChallenge(result.message);
        setStatus('Authenticated · awaiting signatures');
      } else {
        setReceipt(result);
        setStatus('Submission admitted');
      }
    } catch {
      setStatus('Admission service unavailable. Try again when the competition host is reachable.');
    } finally { setBusy(false); }
  }

  return <form className="snapshot-result identity-admission-form" onSubmit={submit}>
    <h3>Competition admission</h3>
    <p>ENS · {snapshot.ens.network} ({snapshot.ens.chainId}) · Account · {snapshot.accountChainId === 31337 ? 'Local Anvil' : snapshot.accountChainId === 11155111 ? 'Sepolia' : 'Unspecified legacy snapshot'} ({snapshot.accountChainId ?? 'pending'})</p>
    <p>Account authorization must use the competition host’s supported Account authentication mechanism.</p>
    <p role="status">{status}</p>
    {receipt ? <p>Roster assignment · Seat {receipt.seatId} · Submission {receipt.submissionId}</p> : <>
      {!challenge ? <label>ENS controller address<input required value={controller}
        onChange={(event) => setController(event.target.value)} placeholder="0x…" />
        {wallet.address && controller.toLowerCase() !== wallet.address.toLowerCase() &&
          <button type="button" className="identity-action" onClick={() => setController(wallet.address!)}>Use connected wallet</button>}</label> : <>
        <label>Message to sign in your wallet<textarea readOnly rows={5} value={admissionSigningTextV2(challenge)} /></label>
        <label>ENS controller signature<input required value={controllerSignature}
          onChange={(event) => setControllerSignature(event.target.value)} /></label>
        {wallet.address && <button type="button" className="identity-action" disabled={busy} onClick={() => void signWithWallet()}>Sign with MetaMask</button>}
        {signError && <p role="alert">{signError}</p>}
        <label>Governed Account signature<input required value={accountSignature}
          onChange={(event) => setAccountSignature(event.target.value)} /></label>
        <button type="button" className="identity-action" disabled={busy} onClick={() => {
          setChallenge(undefined);
          setControllerSignature('');
          setAccountSignature('');
          setStatus('Local identity preview');
        }}>Request a new challenge</button>
      </>}
      {!snapshot.accountChainId && <p>Recapture this legacy preview with an explicit Account network before requesting admission.</p>}
      <button className="identity-action primary" disabled={busy || !snapshot.accountChainId}>{challenge ? 'Submit admission' : 'Request admission challenge'}</button>
    </>}
  </form>;
}
