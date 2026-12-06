// Read-only validation of public Governed Accounts BEFORE any agentcapital.governedAccount record is prepared.
// Checks Account chain, official BasicFactory lineage, ownership, permissions and Seat association. Never signs or sends.
// Lineage and association events are accepted only from successful canonical receipts, and only when emitted by the official factory / the declared adapter.
// NOTE: these readbacks do NOT replace Account signature verification for admission (see ADMISSION_DEPLOYMENT.md).
import { readFileSync } from 'node:fs';
import { decodeEventLog, getAddress, isAddress, isAddressEqual, parseAbi, zeroAddress } from 'viem';

export const OFFICIAL = { // Bloxchain official-deployed-addresses.json, catalog createx-v1.1.0, Sepolia (11155111); re-verify code before use
  chainId: 11155111,
  basicFactory: '0xd0b7fb73518a6f02a06213c909ecb9f410c48da8',
  basicAccount: '0xcd82b509a099b69e612ebc8c20bbe9f900b17402',
};
export const SEATS = { idle: 0, holder: 1, producer: 2, manufacturer: 3, trader: 4, adaptive: 5 };
export const ADAPTER_SELECTORS = ['0x749d5dce', '0x7fd54083', '0x79afa135', '0x80348b79']; // the four U2 adapter selectors (canonical-local)
export const LEGACY_SELECTORS = ['0x90bf7ee4', '0xe209c36e', '0x9579b8a8', '0xfe175c0e'];     // must be absent
const here = (p) => new URL(p, import.meta.url);
const adapterAbi = JSON.parse(readFileSync(here('./governed-account-abi.json'))).adapter;
const denylist = new Set(JSON.parse(readFileSync(here('./local-anvil-denylist.json'))).addresses);
const factoryAbi = [
  ...parseAbi(['function isClone(address) view returns (bool)']),
  { type: 'event', name: 'BloxCloned', inputs: [{ name: 'original', type: 'address', indexed: true }, { name: 'clone', type: 'address', indexed: true }, { name: 'initialOwner', type: 'address', indexed: true }] },
];
const accountAbi = parseAbi(['function owner() view returns (address)', 'function getAuthorizedWallets(bytes32) view returns (address[])',
  'function getFunctionWhitelistTargets(bytes4) view returns (address[])', 'function getSupportedFunctions() view returns (bytes4[])']);
const same = (a, b) => isAddressEqual(a, b);

/** @returns {Promise<{ok:boolean, errors:string[], rows:object[]}>} Never throws on a failed check; every failure is listed. */
export async function validateGovernedAccounts(input, { accountClient, ensWallet, officialFactory = OFFICIAL.basicFactory }) {
  const errors = [], rows = [];
  const fail = (label, msg) => errors.push(`${label}: ${msg}`);
  if (input.accountChainId !== OFFICIAL.chainId) { errors.push('accountChainId must be 11155111 (public Sepolia). Local Anvil (31337) Accounts are never accepted.'); return { ok: false, errors, rows }; }
  if (await accountClient.getChainId() !== OFFICIAL.chainId) { errors.push('Account RPC is not Sepolia (11155111).'); return { ok: false, errors, rows }; }
  if (!isAddress(input.factory ?? '') || !same(input.factory, officialFactory)) errors.push(`factory must be the official BasicFactory ${officialFactory}.`);
  for (const k of ['adapter']) if (!isAddress(input[k] ?? '') || input[k] === zeroAddress) errors.push(`${k} must be a non-zero address.`);
  if (!/^0x[0-9a-fA-F]{64}$/.test(input.attemptId ?? '') || !/^0x[0-9a-fA-F]{64}$/.test(input.bindingDigest ?? '')) errors.push('attemptId and bindingDigest must be bytes32.');
  if (errors.length) return { ok: false, errors, rows };
  for (const [name, addr] of [['official BasicFactory', officialFactory], ['official BasicAccount', OFFICIAL.basicAccount], ['adapter', input.adapter]]) {
    const code = await accountClient.getCode({ address: addr });
    if (!code || code === '0x') errors.push(`${name} has no deployed code on Sepolia.`);
  }
  if (errors.length) return { ok: false, errors, rows };
  const anchored = await accountClient.readContract({ address: input.adapter, abi: adapterAbi, functionName: 'anchoredBinding', args: [input.attemptId] });
  if (anchored.toLowerCase() !== input.bindingDigest.toLowerCase()) errors.push('adapter.anchoredBinding(attemptId) does not equal bindingDigest.');
  const seenAccounts = new Set(), seenOperators = new Set(), seenSeats = new Set();
  for (const [label, row] of Object.entries(input.accounts ?? {})) {
    const seat = SEATS[label];
    if (seat === undefined) { fail(label, 'unknown Agent label'); continue; }
    const need = ['account', 'owner', 'operator'].filter(k => !isAddress(row?.[k] ?? '') || row[k] === zeroAddress);
    if (need.length || !/^0x[0-9a-fA-F]{64}$/.test(row.creationTransaction ?? '') || !/^0x[0-9a-fA-F]{64}$/.test(row.associationTransaction ?? '')) { fail(label, `incomplete entry (account/owner/operator addresses and creationTransaction/associationTransaction hashes required)`); continue; }
    const { account, owner, operator } = row; const acct = account.toLowerCase();
    const result = { label, seat, account: getAddress(account), owner: getAddress(owner), operator: getAddress(operator), checks: {} };
    const ok = (k, v, msg) => { result.checks[k] = !!v; if (!v) fail(label, msg); };
    ok('notLocalAnvil', !denylist.has(acct) && !denylist.has(owner.toLowerCase()) && !denylist.has(operator.toLowerCase()), 'address appears in the LOCAL_ANVIL evidence denylist');
    ok('notEnsWallet', !same(account, ensWallet), 'the ENS owner wallet is not a Governed Account');
    ok('uniqueAccount', !seenAccounts.has(acct), 'duplicate Account'); seenAccounts.add(acct);
    ok('uniqueOperator', !seenOperators.has(operator.toLowerCase()), 'operator shared between Agents'); seenOperators.add(operator.toLowerCase());
    ok('uniqueSeat', !seenSeats.has(seat), 'duplicate Seat'); seenSeats.add(seat);
    try {
      const code = await accountClient.getCode({ address: account });
      ok('deployedCode', code && code !== '0x', 'no deployed code at the Account address');
      ok('factoryIsClone', await accountClient.readContract({ address: officialFactory, abi: factoryAbi, functionName: 'isClone', args: [account] }), 'official BasicFactory.isClone(account) is false');
      // Factory lineage: the creation receipt must hold BloxCloned(original=official BasicAccount, clone=account, initialOwner) from the official factory.
      const creation = await accountClient.getTransactionReceipt({ hash: row.creationTransaction });
      ok('creationReceiptSuccess', creation.status === 'success' && (creation.transactionHash === undefined || creation.transactionHash.toLowerCase() === row.creationTransaction.toLowerCase()), 'creationTransaction receipt is not a successful receipt for that hash');
      let lineage = false;
      for (const log of creation.logs) {
        if (!same(log.address, officialFactory)) continue;
        try { const ev = decodeEventLog({ abi: factoryAbi, data: log.data, topics: log.topics });
          if (ev.eventName === 'BloxCloned' && same(ev.args.clone, account) && same(ev.args.original, OFFICIAL.basicAccount)) lineage = true; } catch { /* other factory event */ }
      }
      ok('lineageBloxCloned', lineage, 'creationTransaction has no BloxCloned(original=official BasicAccount, clone=account) from the official factory');
      ok('owner', same(await accountClient.readContract({ address: account, abi: accountAbi, functionName: 'owner' }), owner), 'owner() does not equal the declared owner');
      // Permissions: exactly the four adapter selectors, each targeting only the adapter; legacy selectors absent; operator holds the market role.
      for (const sel of ADAPTER_SELECTORS) {
        const t = await accountClient.readContract({ address: account, abi: accountAbi, functionName: 'getFunctionWhitelistTargets', args: [sel] });
        ok(`selector:${sel}`, t.length === 1 && same(t[0], input.adapter), `selector ${sel} must whitelist exactly the adapter`);
      }
      const supported = (await accountClient.readContract({ address: account, abi: accountAbi, functionName: 'getSupportedFunctions' })).map(s => s.toLowerCase());
      ok('legacyAbsent', LEGACY_SELECTORS.every(s => !supported.includes(s)), 'a legacy adapter selector is still registered');
      const wallets = await accountClient.readContract({ address: account, abi: accountAbi, functionName: 'getAuthorizedWallets', args: [input.marketRoleHash ?? '0xe86f66a282f9a734e5e3d3ed6185142f234a4d48d44797c1f0f47ca4fabb59ae'] });
      ok('operatorRole', wallets.length === 1 && same(wallets[0], operator), 'market role must authorize exactly the declared operator');
      // Seat association on the adapter, for the Seat this Agent occupies.
      const assoc = await accountClient.readContract({ address: input.adapter, abi: adapterAbi, functionName: 'association', args: [input.attemptId, account] });
      ok('associationConfigured', assoc.configured && same(assoc.operator, operator), 'adapter.association is not configured for this operator');
      const receipt = await accountClient.getTransactionReceipt({ hash: row.associationTransaction });
      ok('associationReceiptSuccess', receipt.status === 'success' && (receipt.transactionHash === undefined || receipt.transactionHash.toLowerCase() === row.associationTransaction.toLowerCase()), 'associationTransaction receipt is not a successful receipt for that hash');
      let seatMatch = false;
      for (const log of receipt.logs) {
        if (!same(log.address, input.adapter)) continue;
        try { const ev = decodeEventLog({ abi: adapterAbi, data: log.data, topics: log.topics });
          if (ev.eventName === 'SeatAssociated' && ev.args.attemptId.toLowerCase() === input.attemptId.toLowerCase() && Number(ev.args.seat) === seat && same(ev.args.account, account)) seatMatch = true; } catch { /* other */ }
      }
      ok('seatAssociation', seatMatch, `SeatAssociated event does not show Seat ${seat} for this Account and attempt`);
    } catch (e) { fail(label, `read failed: ${e.shortMessage ?? e.message}`); }
    rows.push(result);
  }
  if (rows.length === 0) errors.push('no Accounts supplied');
  return { ok: errors.length === 0, errors, rows };
}
