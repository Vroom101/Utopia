// Operator configuration module for server/admission-server.mjs  (UTOPIA_ADMISSION_ADAPTER=server/admission-adapter.mjs).
// It wires chains, storage and limits from the environment. It does NOT implement authentication or Account verification:
// those come from operator-supplied modules (below) and startup FAILS CLOSED if either is missing or invalid.
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { createPublicClient, getAddress, http } from 'viem';
import { anvil, sepolia } from 'viem/chains';
import { verifyGovernedAccount } from './admission.mjs';

const need = (name) => { const v = process.env[name]?.trim(); if (!v) throw new Error(`Missing required environment variable ${name}.`); return v; };
const int = (name, fallback) => { const v = process.env[name]; if (v === undefined || v === '') return fallback; const n = Number(v); if (!Number.isInteger(n)) throw new Error(`${name} must be an integer.`); return n; };
const rpc = (name) => { const u = new URL(need(name)); if (!['https:', 'http:'].includes(u.protocol)) throw new Error(`${name} must be HTTP(S).`); return u.toString(); };

export async function createAdmissionConfig() {
  const ensRpc = rpc('UTOPIA_ENS_RPC_URL');                  // Sepolia (11155111) ENS reads
  const accountRpc = rpc('UTOPIA_ACCOUNT_RPC_URL');          // Account chain RPC (used as its own client when the Account chain is 31337)
  const accountChainId = int('UTOPIA_ACCOUNT_CHAIN_ID', 11155111);
  if (![11155111, 31337].includes(accountChainId)) throw new Error('UTOPIA_ACCOUNT_CHAIN_ID must be 11155111 or 31337.');
  // The service looks clients up by chain ID. ENS is always Sepolia (11155111). The Account chain gets its own RPC when it is a
  // different chain (Local Anvil 31337). When both are Sepolia they are the same chain and share the ENS client by necessity.
  const ensClient = createPublicClient({ chain: sepolia, transport: http(ensRpc, { timeout: 15_000, retryCount: 2 }) });
  const accountClient = accountChainId === 31337
    ? createPublicClient({ chain: anvil, transport: http(accountRpc, { timeout: 15_000, retryCount: 2 }) })
    : ensClient;
  const clientForChain = (chainId) => {
    if (chainId === 11155111) return ensClient;
    if (chainId === 31337 && accountChainId === 31337) return accountClient;
    throw new Error(`Chain ${chainId} is not configured.`);
  };
  // Operator-supplied trusted modules. No default exists on purpose.
  const authModule = await import(pathToFileURL(resolve(need('UTOPIA_AUTH_MODULE'))).href);
  if (typeof authModule.authenticate !== 'function') throw new Error('UTOPIA_AUTH_MODULE must export authenticate(request) returning the trusted participant/scheduler session.');
  let verifyAccount = verifyGovernedAccount; // real ERC-1271 check against deployed Account code; fails closed when no code
  if (process.env.UTOPIA_ACCOUNT_VERIFIER_MODULE) {
    const m = await import(pathToFileURL(resolve(process.env.UTOPIA_ACCOUNT_VERIFIER_MODULE)).href);
    if (typeof m.verifyAccount !== 'function') throw new Error('UTOPIA_ACCOUNT_VERIFIER_MODULE must export verifyAccount(client, input).');
    verifyAccount = m.verifyAccount;
  }
  const registries = need('UTOPIA_APPROVED_ENS_REGISTRIES').split(',').map((a) => getAddress(a.trim())); // reviewed ENSv2 registries
  return {
    filename: need('UTOPIA_ADMISSION_DB'),                   // persistent writable SQLite path (not ephemeral storage)
    origin: need('UTOPIA_FRONTEND_ORIGIN'),                  // exact HTTPS origin, e.g. https://game.example
    host: process.env.UTOPIA_ADMISSION_HOST ?? '127.0.0.1', port: int('UTOPIA_ADMISSION_PORT', 8787),
    authenticate: authModule.authenticate, verifyAccount, clientForChain,
    approvedRegistries: { 11155111: registries },
    challengeTtlSeconds: int('UTOPIA_CHALLENGE_TTL_SECONDS', 300),
    maxOutstandingChallenges: int('UTOPIA_MAX_OUTSTANDING_CHALLENGES', 3),
    challengeRateLimit: int('UTOPIA_CHALLENGE_RATE_LIMIT', 10),
  };
}
