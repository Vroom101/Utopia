// Utopia Sepolia ENSv2 provisioning: utopia.eth + six Agent identities.
//
//   node scripts/ensv2/sepolia-provision.mjs simulate        # Anvil fork, wallet impersonated, NO key, NO real tx
//   node scripts/ensv2/sepolia-provision.mjs broadcast       # real Sepolia; run in YOUR terminal, you type the keystore password
//
// Safety: only WALLET may send. The keystore is decrypted in memory; the key and password are never printed or written.
import { spawn } from 'node:child_process';
import { createDecipheriv, randomBytes, scryptSync } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import {
  concat, createPublicClient, createWalletClient, encodeFunctionData, erc20Abi, getAddress, http, isAddressEqual, keccak256,
  parseAbi, stringToHex, toHex, zeroAddress, zeroHash, hexToBytes, bytesToHex,
} from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { sepolia } from 'viem/chains';
import { normalize, packetToBytes } from 'viem/ens';
import { fileURLToPath } from 'node:url';

const mode = process.argv[2];
if (!['simulate', 'broadcast'].includes(mode)) throw new Error('Usage: sepolia-provision.mjs simulate|broadcast');
const WALLET = getAddress('0x775c599edC5cD1ECa91A41A44Aa10CF8d70d50b1');
const A = { // Official ENSv2 Sepolia deployments, https://docs.ens.domains/learn/deployments/ (checked 2026-12-06)
  registrar: '0xf633e7fc17e2bbe0d0965d18ec1821dcb754a3d3', registry: '0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4',
  mockUsdc: '0x240b0316df57887dbbe58b586508b19e633a14aa', factory: '0xda70306c98e97ece36f997a21368e53298572991',
  resolverImpl: '0x115eb53f0c60696633855f90b138178fb40b2b2c', userRegistryImpl: '0x0822d199699f0a9d378617817a1439663234a126',
};
const SEPOLIA_RPC = process.env.UTOPIA_SEPOLIA_RPC_URL ?? 'https://ethereum-sepolia-rpc.publicnode.com';
const PARENT = 'utopia', DURATION = 31536000n, FEE_CAP = 8_100_000n; // refuse to pay more than 8.1 MockUSDC
const outDir = fileURLToPath(new URL('../../evidence/sepolia-provision/', import.meta.url));
mkdirSync(outDir, { recursive: true });
const stateFile = join(outDir, mode === 'simulate' ? 'sim-state.json' : 'state.json');
const state = existsSync(stateFile) ? JSON.parse(readFileSync(stateFile, 'utf8')) : { secret: toHex(randomBytes(32)), txs: [] };
const save = () => writeFileSync(stateFile, JSON.stringify(state, null, 2));

// Authoritative Qual2 seat configuration digests: contract-match-v1/match/seats.json (qual2-final).
const SEATS = [
  ['idle', 0, '0ace102556fee1d63a04de2ea1e276f3b17d232f174d79e4f1b6db31d763e0ea'],
  ['holder', 1, '32ff33bca9f738778e0e7bd5f3f0a9d93b1641b44d591c792ee646528fad19ba'],
  ['producer', 2, '6da6299c54028361a2d81da4151d0e90c96258e70702430ab428b61bc96c90bc'],
  ['manufacturer', 3, '04f35e10bde42d354fd5ab7c8086c50d66de707002d385dfd04ef20e8b533671'],
  ['trader', 4, 'e160b03ee9c4c85a6ecdc53c9b51b117adf15b5b710beb9c9d2ffeacfba68415'],
  ['adaptive', 5, '6ae4baea5e6328fc64b959687c8ade5b2d1697fcd16697f263fa076e4852528e'],
];
const TEXT_KEYS = { participant: 'agentcapital.participant', artifactCommitment: 'agentcapital.artifactCommitment',
  artifactVersion: 'agentcapital.artifactVersion', competitionHistory: 'agentcapital.competitionHistory' };
// agentcapital.governedAccount is deliberately NOT written: no public Governed Account exists yet (Person B). Left pending.

const abi = parseAbi([
  'function deployProxy(address implementation,uint256 salt,bytes data) returns (address)',
  'function mint(address,uint256)',
  'function commit(bytes32)',
  'function makeCommitment(string label,address owner,bytes32 secret,address subregistry,address resolver,uint64 duration,bytes32 referrer) pure returns (bytes32)',
  'function register(string label,address owner,bytes32 secret,address subregistry,address resolver,uint64 duration,address paymentToken,bytes32 referrer) returns (uint256)',
  'function getRegisterPrice(string,uint64,address) view returns (uint256 base,uint256 premium)',
  'function isAvailable(string) view returns (bool)',
  'function MIN_COMMITMENT_AGE() view returns (uint256)',
  'function setSubregistry(uint256 id,address registry)',
  'function register(string label,address owner,address registry,address resolver,uint256 roleBitmap,uint64 expiry) returns (uint256)',
  'function setText(bytes name,string key,string value)',
  'function multicall(bytes[] data) returns (bytes[])',
  'function getState(uint256 id) view returns ((uint8 status,uint64 expiry,address latestOwner,uint256 tokenId,uint256 resource))',
  'function getResolver(string label) view returns (address)',
  'function getSubregistry(string label) view returns (address)',
]);
const b = (n) => 1n << BigInt(n);
const RESOLVER_ROLES = b(0) | (b(0) << 128n) | b(4) | (b(4) << 128n);                     // set addr/text + admin on ROOT
const REGISTRY_ROLES = b(0) | (b(0) << 128n) | b(16) | b(20) | b(24) | b(12);             // REGISTRAR(+admin) RENEW SET_SUBREGISTRY SET_RESOLVER UNREGISTER
const SUBNAME_ROLES = b(24) | (b(24) << 128n) | b(156);                                   // same as prepare-subnames.mjs

// ---------- clients ----------
let anvil;
async function startAnvil() {
  const port = 8650 + Math.floor(Math.random() * 100);
  anvil = spawn(join(homedir(), '.foundry/bin/anvil.exe'), ['--fork-url', SEPOLIA_RPC, '--port', String(port), '--auto-impersonate', '--silent', '--chain-id', '11155111'], { stdio: 'ignore' });
  const url = `http://127.0.0.1:${port}`;
  for (let i = 0; i < 60; i++) { try { await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{"jsonrpc":"2.0","id":1,"method":"eth_chainId"}' }); return url; } catch { await new Promise(r => setTimeout(r, 500)); } }
  throw new Error('Anvil did not start.');
}
function decryptKeystore(path, password) {
  const j = JSON.parse(readFileSync(path, 'utf8')), c = j.crypto;
  const p = c.kdfparams;
  const dk = scryptSync(password, Buffer.from(p.salt, 'hex'), p.dklen, { N: p.n, r: p.r, p: p.p, maxmem: 512 * 1024 * 1024 });
  const ct = Buffer.from(c.ciphertext, 'hex');
  const mac = keccak256(concat([bytesToHex(dk.subarray(16, 32)), bytesToHex(ct)])).slice(2);
  if (mac !== c.mac.toLowerCase()) throw new Error('Wrong keystore password.');
  const d = createDecipheriv('aes-128-ctr', dk.subarray(0, 16), Buffer.from(c.cipherparams.iv, 'hex'));
  return bytesToHex(Buffer.concat([d.update(ct), d.final()]));
}
function askHidden(prompt) {
  return new Promise((resolve) => {
    const rl = createInterface({ input: process.stdin, output: process.stdout, terminal: true });
    rl._writeToOutput = (s) => { if (s.includes(prompt)) process.stdout.write(s); };
    rl.question(prompt, (a) => { rl.close(); process.stdout.write('\n'); resolve(a); });
  });
}
const rpc = mode === 'simulate' ? await startAnvil() : SEPOLIA_RPC;
const pub = createPublicClient({ chain: sepolia, transport: http(rpc) });
if (await pub.getChainId() !== 11155111) throw new Error('RPC is not Sepolia (11155111).');
let account = WALLET;
if (mode === 'broadcast') {
  const keystore = join(homedir(), '.foundry/keystores/utopia-sepolia');
  const pk = decryptKeystore(keystore, await askHidden('Keystore password for utopia-sepolia (hidden): '));
  account = privateKeyToAccount(pk);
  if (!isAddressEqual(account.address, WALLET)) throw new Error(`Keystore address ${account.address} is not the approved wallet. Aborting.`);
  console.log('Keystore address matches the approved wallet.');
}
const wallet = createWalletClient({ chain: sepolia, account, transport: http(rpc) });
const log = (...a) => console.log(...a);
const gasPrice = await pub.getGasPrice();
let totalGas = 0n;

async function send(step, { to, functionName, args, note }) {
  const done = state.txs.find(t => t.step === step && t.status === 'success');
  if (done) { log(`= ${step}: already done ${done.hash}`); return done; }
  const sim = await pub.simulateContract({ account: WALLET, address: to, abi, functionName, args }); // revert => throws, nothing sent
  const gas = await pub.estimateContractGas({ account: WALLET, address: to, abi, functionName, args });
  const hash = await wallet.writeContract({ ...sim.request, account, gas: gas * 13n / 10n });
  const rec = await pub.waitForTransactionReceipt({ hash });
  if (rec.status !== 'success') throw new Error(`${step} reverted: ${hash}`);
  totalGas += rec.gasUsed;
  const blk = await pub.getBlock({ blockNumber: rec.blockNumber });
  const row = { step, note, to, functionName, hash, status: 'success', block: String(rec.blockNumber), blockHash: blk.hash,
    gasUsed: String(rec.gasUsed), costWei: String(rec.gasUsed * rec.effectiveGasPrice), result: sim.result === undefined ? null : String(sim.result) };
  state.txs.push(row); save();
  log(`+ ${step}  gas ${rec.gasUsed}  block ${rec.blockNumber}  ${hash}`);
  return { ...row, result: sim.result };
}
const encode = (functionName, args) => encodeFunctionData({ abi, functionName, args });
const salt = (n) => BigInt(keccak256(stringToHex(`utopia.sepolia.${n}.v1`)));

// ---------- preflight ----------
const [avail, quote, ethBal, minAge] = await Promise.all([
  pub.readContract({ address: A.registrar, abi, functionName: 'isAvailable', args: [PARENT] }),
  pub.readContract({ address: A.registrar, abi, functionName: 'getRegisterPrice', args: [PARENT, DURATION, A.mockUsdc] }),
  pub.getBalance({ address: WALLET }),
  pub.readContract({ address: A.registrar, abi, functionName: 'MIN_COMMITMENT_AGE' }),
]);
const fee = quote[0] + quote[1];
if (!avail && !state.txs.some(t => t.step === 'S6_REGISTER_PARENT')) throw new Error('utopia.eth is no longer available.');
if (fee > FEE_CAP) throw new Error(`Quote ${fee} exceeds the approved cap.`);
log(`Mode ${mode} | block ${await pub.getBlockNumber()} | ETH ${ethBal} | fee ${fee} MockUSDC units | gasPrice ${gasPrice} wei`);

// ---------- sequence ----------
// S1 PermissionedResolver proxy (records resolver for parent + all Agents)
const resolverInitData = encodeFunctionData({ abi: [{ type: 'function', name: 'initialize', stateMutability: 'nonpayable', outputs: [], inputs: [{ name: 'grants', type: 'tuple[]', components: [{ name: 'account', type: 'address' }, { name: 'roleBitmap', type: 'uint256' }] }, { name: 'setters', type: 'bytes[]' }] }], functionName: 'initialize', args: [[{ account: WALLET, roleBitmap: RESOLVER_ROLES }], []] });
const s1 = await send('S1_DEPLOY_RESOLVER', { to: A.factory, functionName: 'deployProxy', args: [A.resolverImpl, salt('resolver'), resolverInitData], note: 'PermissionedResolver proxy' });
const resolver = getAddress(state.resolver ?? s1.result);
state.resolver = resolver; save();
// S2/S3 MockUSDC mint + approve
await send('S2_MINT_MOCKUSDC', { to: A.mockUsdc, functionName: 'mint', args: [WALLET, 10_000_000n], note: 'free MockUSDC, 10.0' });
const approveSim = { to: A.mockUsdc, functionName: 'approve', args: [A.registrar, fee] };
if (!state.txs.some(t => t.step === 'S3_APPROVE' && t.status === 'success')) {
  const hash = await wallet.writeContract({ address: A.mockUsdc, abi: erc20Abi, functionName: 'approve', args: [A.registrar, fee] });
  const rec = await pub.waitForTransactionReceipt({ hash }); if (rec.status !== 'success') throw new Error('approve failed');
  state.txs.push({ step: 'S3_APPROVE', hash, status: 'success', block: String(rec.blockNumber), gasUsed: String(rec.gasUsed), to: A.mockUsdc, functionName: 'approve' }); save(); totalGas += rec.gasUsed;
  log(`+ S3_APPROVE ${hash}`);
}
// S4 commit
const commitment = await pub.readContract({ address: A.registrar, abi, functionName: 'makeCommitment', args: [PARENT, WALLET, state.secret, zeroAddress, resolver, DURATION, zeroHash] });
await send('S4_COMMIT', { to: A.registrar, functionName: 'commit', args: [commitment], note: 'commitment for utopia.eth' });
// S5 wait
const wait = Number(minAge) + 5;
if (!state.txs.some(t => t.step === 'S6_REGISTER_PARENT')) {
  log(`Waiting ${wait}s for MIN_COMMITMENT_AGE...`);
  if (mode === 'simulate') { await pub.request({ method: 'evm_increaseTime', params: [wait] }); await pub.request({ method: 'evm_mine', params: [] }); }
  else await new Promise(r => setTimeout(r, wait * 1000));
}
// S6 register parent
await send('S6_REGISTER_PARENT', { to: A.registrar, functionName: 'register', args: [PARENT, WALLET, state.secret, zeroAddress, resolver, DURATION, A.mockUsdc, zeroHash], note: 'utopia.eth for 1 year' });
const parentState = await pub.readContract({ address: A.registry, abi, functionName: 'getState', args: [BigInt(keccak256(stringToHex(PARENT)))] });
if (parentState.status !== 2 || !isAddressEqual(parentState.latestOwner, WALLET)) throw new Error('Parent ownership verification failed.');
log(`Parent verified: owner ${parentState.latestOwner} expiry ${parentState.expiry}`);
// S7 UserRegistry proxy
const regInit = encodeFunctionData({ abi: [{ type: 'function', name: 'initialize', stateMutability: 'nonpayable', outputs: [], inputs: [{ name: 'grants', type: 'tuple[]', components: [{ name: 'account', type: 'address' }, { name: 'roleBitmap', type: 'uint256' }] }] }], functionName: 'initialize', args: [[{ account: WALLET, roleBitmap: REGISTRY_ROLES }]] });
const s7 = await send('S7_DEPLOY_USER_REGISTRY', { to: A.factory, functionName: 'deployProxy', args: [A.userRegistryImpl, salt('user-registry'), regInit], note: 'UserRegistry proxy' });
const userRegistry = getAddress(state.userRegistry ?? s7.result); state.userRegistry = userRegistry; save();
// S8 attach
await send('S8_ATTACH_SUBREGISTRY', { to: A.registry, functionName: 'setSubregistry', args: [parentState.tokenId, userRegistry], note: 'utopia.eth -> UserRegistry' });
// S9 six subnames
for (const [label] of SEATS) {
  await send(`S9_REGISTER_${label.toUpperCase()}`, { to: userRegistry, functionName: 'register',
    args: [label, WALLET, zeroAddress, resolver, SUBNAME_ROLES, parentState.expiry], note: `${label}.utopia.eth` });
}
// S10 records, one multicall per identity
const dns = (name) => toHex(packetToBytes(normalize(name)));
for (const [label, seat, digest] of SEATS) {
  const name = `${label}.utopia.eth`;
  const values = { participant: WALLET, artifactCommitment: `0x${digest}`, artifactVersion: 'w3-dev-2',
    competitionHistory: `qual2-local-exhibition:seat${seat}:LOCAL_ANVIL_NOT_PUBLIC` };
  const calls = Object.entries(values).map(([k, v]) => encode('setText', [dns(name), TEXT_KEYS[k], v]));
  await send(`S10_RECORDS_${label.toUpperCase()}`, { to: resolver, functionName: 'multicall', args: [calls], note: `${name} text records` });
}
log(`\nDONE. Total gas ${totalGas} (~${totalGas * gasPrice} wei). Evidence: ${stateFile}`);
if (anvil) anvil.kill();
