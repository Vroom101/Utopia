# ENSv2 identity provisioning on Sepolia

ENS's official deployment table lists ENSv2 on Sepolia (chain ID `11155111`) and Ethereum Mainnet. Applications should select the chain and use the Universal Resolver through viem; they should not pin a resolver deployment address. New `.eth` names are registered through the ENSv2 ETH Registrar.

## Safe record-write preparation

The script `scripts/ensv2/prepare-record-calls.mjs` prepares resolver calls for one through six Agent names. It uses ENSv2's documented Permissioned Resolver `setText(bytes,string,string)` interface with DNS-encoded, normalized names and the five AgentCapital keys. It only produces calldata; it does not query ENS, sign, register, deploy, or broadcast.

Use it only after the name owner has selected an existing parent name, confirmed its current resolver from an approved Sepolia RPC, and confirmed the signing account has the required resolver roles for all five text keys. The parent must be controlled by the project owner; no parent name or resolver is assumed by this repository. For separately owned Agent subnames, use an ENSv2 UserRegistry and separately approve its role and subregistry configuration; the script deliberately does not deploy or configure those contracts.

Create an owner-reviewed JSON manifest with this shape (values are supplied by the owner; no example identity is registered):

```json
{
  "chainId": 11155111,
  "parentName": "<owner-controlled-parent>.eth",
  "resolver": "<resolver-address-read-from-ENS>",
  "identities": [
    {
      "label": "<agent-label>",
      "participant": "<participant-id>",
      "governedAccount": "0x<40-hex-address>",
      "artifactCommitment": "<64-hex-sha256>",
      "artifactVersion": "<submitted-version>",
      "competitionHistory": ""
    }
  ]
}
```

Then run from `apps/web`:

```sh
node scripts/ensv2/prepare-record-calls.mjs ./owner-reviewed-manifest.json > ./ensv2-record-write-plan.json
```

Review every normalized name, record value, target resolver, and calldata before handing the plan to an authorized signer. Never put keys or signing credentials in the static app or manifest. Broadcasting, registration, resolver deployment, and parent/subregistry changes require separate owner approval. ENS records are declarations; their presence does not establish ownership or competition admission.

Official references: [ENSv2 deployments](https://docs.ens.domains/learn/deployments/), [ENSv2 app developer guide](https://docs.ens.domains/ensv2/tutorial-app-developers/), [Issuing subnames in ENSv2](https://docs.ens.domains/ensv2/subnames/), and [ENSv2 Permissioned Resolver](https://docs.ens.domains/ensv2/permissioned-resolver/).
