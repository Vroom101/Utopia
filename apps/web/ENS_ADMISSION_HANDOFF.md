# Utopia ENS admission handoff

The Utopia web app resolves names through viem on Sepolia or Mainnet. It captures matching participant, Governed Account, artifact commitment and version records in an immutable SHA-256 snapshot. The existing browser directory remains useful for local discovery. Competition intake uses the existing domain-separated v2 signing format and requires both the ENS controller and Governed Account signatures.

The Node service independently checks live ENSv2 ownership and direct resolver association before writing admissions in SQLite. It consumes each server-issued nonce atomically, limits submissions and enforces scheduler-assigned Seats. The output is the confirmed Utopia admission receipt and, once all six Seats are present, the optional U3/U4 identity roster. See [admission service](ADMISSION_SERVICE_INTERFACE.md).

The historical Sepolia lookup of `agentcapital.eth` returned chain ID `11155111` at block `12277686` with block hash `0xd5ce1ad1d3eae253a5054044969e7f15486f5c90bcd70444d6d4af64d205a58a`. It returned a zero resolver, no resolved address and five absent text records. Record it as `SEPOLIA_RPC_LOOKUP_PASSED` and `ENS_NEGATIVE_RESOLUTION_PASSED`. The configured sample names and `utopia.eth` availability are recorded in [Utopia ENSv2 qualification](UTOPIA_ENS_QUALIFICATION.md).

The remaining live dependencies are the owner-approved Utopia parent and first configured identity, BasicAccount qualification against Person B's actual ABI and deployment, and installation of Person A's session and scheduler adapter. The viewer adapters use the supplied team interface and await the actual U3/U4 and ParticleCS evidence packages.
