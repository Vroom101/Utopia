// Writes agentcapital.governedAccount for the Agent identities once Person B publishes real public Accounts.
//   node scripts/ensv2/set-governed-accounts.mjs accounts.json simulate     # read-only simulation, no key
//   node scripts/ensv2/set-governed-accounts.mjs accounts.json broadcast    # signs with the encrypted keystore (password typed locally)
// accounts.json: { "accountChainId": 11155111, "accounts": { "idle": "0x...", "holder": "0x...", ... } }  (one to six labels)
// The ENS chain (Sepolia) and the Account chain are independent. Set UTOPIA_ACCOUNT_RPC_URL to verify deployed Account code on its own chain.
import { createDecipheriv, scryptSync } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { bytesToHex, concat, createPublicClient, createWalletClient, encodeFunctionData, getAddress, http, isAddress, isAddressEqual, keccak256, parseAbi, toHex, zeroAddress } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { sepolia, anvil } from 'viem/chains';
import { normalize, packetToBytes } from 'viem/ens';

const [file, mode] = process.argv.slice(2);
if (!file || !['simulate', 'broadcast'].includes(mode)) throw new Error('Usage: set-governed-accounts.mjs <accounts.json> simulate|broadcast');
const WALLET = getAddress('0x775c599edC5cD1ECa91A41A44Aa10CF8d70d50b1');
const LABELS = ['idle', 'holder', 'producer', 'manufacturer', 'trader', 'adaptive'];
const KEY = 'agentcapital.governedAccount';
const RPC = process.env.UTOPIA_SEPOLIA_RPC_URL ?? 'https://ethereum-sepolia-rpc.publicnode.com';
const input = JSON.parse(readFileSync(file, 'utf8'));
const accountChainId = input.accountChainId;
if (![11155111, 31337].includes(accountChainId)) throw new Error('accountChainId must be 11155111 or 31337.');
const entries = Object.entries(input.accounts ?? {});
if (entries.length < 1 || entries.length > 6) throw new Error('Supply one to six accounts.');
const seen = new Set();
for (const [label, addr] of entries) {
  if (!LABELS.includes(label)) throw new Error(`Unknown label ${label}.`);
  if (!isAddress(addr) || isAddressEqual(addr, zeroAddress)) throw new Error(`${label}: Governed Account must be a non-zero EVM address.`);
  if (isAddressEqual(addr, WALLET)) throw new Error(`${label}: the ENS owner wallet is not a Governed Account.`);
  if (seen.has(addr.toLowerCase())) throw new Error(`${label}: Governed Accounts must be unique per Agent.`);
  seen.add(addr.toLowerCase());
}
const ens = createPublicClient({ chain: sepolia, transport: http(RPC) });
if (await ens.getChainId() !== 11155111) throw new Error('ENS RPC is not Sepolia.');
const accountRpc = process.env.UTOPIA_ACCOUNT_RPC_URL ?? (accountChainId === 11155111 ? RPC : null);
if (!accountRpc) throw new Error('Set UTOPIA_ACCOUNT_RPC_URL for the Account chain.');
const acct = createPublicClient({ chain: accountChainId === 31337 ? anvil : sepolia, transport: http(accountRpc) });
if (await acct.getChainId() !== accountChainId) throw new Error('Account RPC chain mismatch.');
for (const [label, addr] of entries) { const code = await acct.getCode({ address: addr }); if (!code || code === '0x') throw new Error(`${label}: no deployed Account code at ${addr} on chain ${accountChainId}.`); }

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
