# Admission backend: deployment configuration

**Status: `AUTHENTICATION_PENDING` and `ACCOUNT_ASSOCIATION_PENDING`.** No live intake is enabled. No authentication or Account association exists yet, and none is stubbed.

Start (Node >=22.20 <23, from `apps/web`): `UTOPIA_ADMISSION_ADAPTER=server/admission-adapter.mjs node server/admission-server.mjs`

`server/admission-adapter.mjs` only reads configuration. It contains **no authentication and no Account bypass**. Startup fails if
the operator has not supplied a real session authenticator.

| Variable | Required | Meaning |
|---|---|---|
| `UTOPIA_ADMISSION_ADAPTER` | yes | `server/admission-adapter.mjs` |
| `UTOPIA_AUTH_MODULE` | **yes, no default** | Operator module exporting `authenticate(request)`. It returns the trusted `{participantId, competitionId, matchId, agentId, seatId, ensChainId, accountChainId, governedAccount}` from login and scheduler data, or `null`. |
| `UTOPIA_ACCOUNT_VERIFIER_MODULE` | no (but required for any real BasicAccount) | Exports `verifyAccount(client, input)`. The default is the ERC-1271 check (`verifyGovernedAccount`). **Official BasicAccounts do not support ERC-1271** (`isValidSignature` reverts `NotSupported()`, per Person B's handoff 8058cf5), so the default rejects every real BasicAccount and admission **fails closed**. A qualified custom Account verifier must verify the Account's actual authorization **signature** (the Bloxchain meta-transaction workflow). Ownership, role or permission readback (`validate-governed-accounts.mjs`) is evidence about the Account, **never a substitute for signature verification**, and must not be used to replace it. The authorization interface is to be agreed with Person A and Person B. |
| `UTOPIA_ENS_RPC_URL` | yes | Sepolia (11155111) RPC for ENS reads. |
| `UTOPIA_ACCOUNT_RPC_URL` | yes | Account-chain RPC. It is a separate client when `UTOPIA_ACCOUNT_CHAIN_ID=31337`. |
| `UTOPIA_ACCOUNT_CHAIN_ID` | no (11155111) | `11155111` or `31337`. |
| `UTOPIA_APPROVED_ENS_REGISTRIES` | yes | Comma-separated reviewed registries. For the Agent names use the UserRegistry `0x2C89Dceb9F23826267f8e1e5Fda3eE9206F7fF5B`. |
| `UTOPIA_ADMISSION_DB` | yes | SQLite path on a **persistent, writable volume with file locking** (not ephemeral/serverless storage). |
| `UTOPIA_FRONTEND_ORIGIN` | yes | Exact HTTPS origin (`http` is allowed only for localhost). |
| `UTOPIA_ADMISSION_HOST` / `UTOPIA_ADMISSION_PORT` | no | Default `127.0.0.1:8787`. The server speaks plain HTTP. **Terminate HTTPS at a reverse proxy** that serves the viewer and `/api/admission/*` on the same origin. |
| `UTOPIA_CHALLENGE_TTL_SECONDS` / `UTOPIA_MAX_OUTSTANDING_CHALLENGES` / `UTOPIA_CHALLENGE_RATE_LIMIT` | no | Defaults 300 / 3 / 10 (allowed ranges 1-600 / 1-10 / 1-100). |

Built-in limits: 96 KiB request bodies (413 above), no compressed bodies (415), 15 s request timeout, POST-only JSON on two routes,
nonce consumption durable in SQLite (one transaction with the Seat and Account uniqueness checks), `ccipRead` off.

## Verified here (no real authentication supplied)
Missing env, missing auth module, an auth module without `authenticate`, and a non-HTTPS remote origin each abort startup.
With a deny-all authenticator the server starts, returns `401 AUTHENTICATION_REQUIRED` for unauthenticated calls and `403` for a wrong Origin.

## Still required before live intake
1. A real `authenticate` module (participant login plus Seat/Match assignment from the scheduler). `AUTHENTICATION_PENDING`.
2. Person B's public Governed Accounts and an agreed non-ERC-1271 Account verifier (see `UTOPIA_ACCOUNT_VERIFIER_MODULE`). `ACCOUNT_ASSOCIATION_PENDING`.
3. The six `agentcapital.governedAccount` records (`scripts/ensv2/set-governed-accounts.mjs`, owner-approved).
4. A persistent host with HTTPS and a reverse proxy, and the frontend hosting URL for `UTOPIA_FRONTEND_ORIGIN`.
