# Sepolia ENS identity evidence (public, sanitized)

Copied byte-for-byte from `origin/deploy/sepolia-ens` (`apps/web/evidence/sepolia-provision/public/`). The frontend pins the
SHA-256 of `identity-manifest.json` and `transactions.json` (see `src/app/model/ens-city.ts`) and refuses altered copies.
These records are **public Sepolia ENS** evidence only. They are not Qual2 execution evidence (Qual2 ran on a local Anvil chain).
