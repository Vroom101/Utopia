// Writes agentcapital.governedAccount once Person B publishes real PUBLIC Sepolia BasicAccounts.
//   node scripts/ensv2/set-governed-accounts.mjs accounts.json validate     # read-only checks only
//   node scripts/ensv2/set-governed-accounts.mjs accounts.json simulate     # validate, then simulate the ENS writes (no key)
//   node scripts/ensv2/set-governed-accounts.mjs accounts.json broadcast    # validate, then sign with the encrypted keystore (password typed locally)
// accounts.json (utopia.governed-accounts.v2):
//   { "accountChainId": 11155111, "factory": "<official BasicFactory>", "adapter": "0x..", "attemptId": "0x..32", "bindingDigest": "0x..32",
//     "accounts": { "idle": { "account": "0x..", "owner": "0x..", "operator": "0x..", "creationTransaction": "0x..", "associationTransaction": "0x.." }, ... } }
// Validation (validate-governed-accounts.mjs) runs FIRST and any failure aborts: Account chain, official BasicFactory lineage, ownership,
// permissions, Seat association, and rejection of every local Anvil address. The ENS chain (Sepolia) and Account chain are independent RPCs.
import { createDecipheriv, scryptSync } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { bytesToHex, concat, createPublicClient, createWalletClient, encodeFunctionData, getAddress, http, isAddressEqual, keccak256, parseAbi, toHex, zeroAddress } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { sepolia } from 'viem/chains';
import { normalize, packetToBytes } from 'viem/ens';
import { validateGovernedAccounts } from './validate-governed-accounts.mjs';

const [file, mode] = process.argv.slice(2);
if (!file || !['validate', 'simulate', 'broadcast'].includes(mode)) throw new Error('Usage: set-governed-accounts.mjs <accounts.json> validate|simulate|broadcast');
const WALLET = getAddress('0x775c599edC5cD1ECa91A41A44Aa10CF8d70d50b1');
const KEY = 'agentcapital.governedAccount';
const RPC = process.env.UTOPIA_SEPOLIA_RPC_URL ?? 'https://ethereum-sepolia-rpc.publicnode.com';
const input = JSON.parse(readFileSync(file, 'utf8'));
const ens = createPublicClient({ chain: sepolia, transport: http(RPC) });
if (await ens.getChainId() !== 11155111) throw new Error('ENS RPC is not Sepolia.');
const accountRpc = process.env.UTOPIA_ACCOUNT_RPC_URL ?? RPC;
const acct = createPublicClient({ chain: sepolia, transport: http(accountRpc) });
const verdict = await validateGovernedAccounts(input, { accountClient: acct, ensWallet: WALLET });
for (const r of verdict.rows) console.log(`${Object.values(r.checks).every(Boolean) ? 'VALID  ' : 'INVALID'} ${r.label}.utopia.eth seat ${r.seat} account ${r.account}`);
if (!verdict.ok) { console.error('\nVALIDATION FAILED, nothing prepared:\n - ' + verdict.errors.join('\n - ')); process.exit(2); }
console.log('All Account validations passed.');
if (mode === 'validate') process.exit(0);
const entries = Object.entries(input.accounts).map(([label, row]) => [label, row.account]);

const resolverAbi = parseAbi(['function setText(bytes name,string key,string value)', 'function multicall(bytes[] data) returns (bytes[])']);
const registry = '0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4';
let account = WALLET;
if (mode === 'broadcast') {
  const j = JSON.parse(readFileSync(join(homedir(), '.foundry/keystores/utopia-sepolia'), 'utf8')), c = j.crypto, p = c.kdfparams;
  const password = await new Promise((resolve) => { const rl = createInterface({ input: process.stdin, output: process.stdout, terminal: true });
    rl._writeToOutput = (s) => { if (s.includes('Keystore')) process.stdout.write(s); }; rl.question('Keystore password for utopia-sepolia (hidden): ', (a) => { rl.close(); process.stdout.write('\n'); resolve(a); }); });
  const dk = scryptSync(password, Buffer.from(p.salt, 'hex'), p.dklen, { N: p.n, r: p.r, p: p.p, maxmem: 512 * 1024 * 1024 });
  const ct = Buffer.from(c.ciphertext, 'hex');
  if (keccak256(concat([bytesToHex(dk.subarray(16, 32)), bytesToHex(ct)])).slice(2) !== c.mac.toLowerCase()) throw new Error('Wrong keystore password.');
  const d = createDecipheriv('aes-128-ctr', dk.subarray(0, 16), Buffer.from(c.cipherparams.iv, 'hex'));
  account = privateKeyToAccount(bytesToHex(Buffer.concat([d.update(ct), d.final()])));
  if (!isAddressEqual(account.address, WALLET)) throw new Error('Keystore address is not the approved wallet. Aborting.');
}
const wallet = createWalletClient({ chain: sepolia, account, transport: http(RPC) });
for (const [label, addr] of entries) {
  const name = normalize(`${label}.utopia.eth`);
  const resolver = await ens.getEnsResolver({ name });
  const owner = await ens.readContract({ address: registry, abi: parseAbi(['function getResolver(string) view returns (address)']), functionName: 'getResolver', args: ['utopia'] });
  if (!resolver || isAddressEqual(resolver, zeroAddress)) throw new Error(`${name}: no resolver.`);
  const data = encodeFunctionData({ abi: resolverAbi, functionName: 'setText', args: [toHex(packetToBytes(name)), KEY, getAddress(addr)] });
  const request = { account: WALLET, address: resolver, abi: resolverAbi, functionName: 'multicall', args: [[data]] };
  await ens.simulateContract(request);
  console.log(`${mode === 'simulate' ? 'SIMULATED OK' : 'sending'}: ${name} ${KEY} = ${getAddress(addr)} (Account chain ${accountChainId}) via resolver ${resolver}`);
  if (mode === 'broadcast') {
    const hash = await wallet.writeContract({ ...request, account });
    const rec = await ens.waitForTransactionReceipt({ hash });
    if (rec.status !== 'success') throw new Error(`${name}: reverted ${hash}`);
    const back = await ens.getEnsText({ name, key: KEY });
    if (back?.toLowerCase() !== addr.toLowerCase()) throw new Error(`${name}: read-back mismatch.`);
    console.log(`  + ${hash} block ${rec.blockNumber} https://sepolia.etherscan.io/tx/${hash}`);
  }
}
