// Implements only the Cast commands used by the governed smoke signer. The Rust
// port's path argument is a dev-actor label. All keys are derived in memory.
import assert from 'node:assert/strict';
import { getAddress } from 'viem';
import type { Hex } from 'viem';
import { mnemonicToAccount } from 'viem/accounts';

const args = process.argv.slice(2);
const [flag, actor] = args.splice(-2);
assert.equal(flag, '--keystore');
assert.match(actor!, /^anvil-dev-(1|5|1[6-9]|2[01])$/);
const account = mnemonicToAccount('test test test test test test test test test test test junk', {
  addressIndex: Number(actor!.split('-').at(-1)),
});
if (args.length === 2 && args[0] === 'wallet' && args[1] === 'address') {
  console.log(account.address);
} else if (args.length === 4 && args[0] === 'wallet' && args[1] === 'sign' && args[2] === '--no-hash') {
  assert.match(args[3]!, /^0x[0-9a-f]{64}$/);
  console.log(await account.sign({ hash: args[3] as Hex }));
} else {
  const [command, to, data, rpcFlag, rpc, chainFlag, chain, legacy, nonceFlag, nonce, gasFlag, gas, feeFlag, fee] = args;
  assert.equal(args.length, 14);
  assert.deepEqual([command, rpcFlag, chainFlag, chain, legacy, nonceFlag, gasFlag, feeFlag],
    ['mktx', '--rpc-url', '--chain', '31337', '--legacy', '--nonce', '--gas-limit', '--gas-price']);
  assert.match(rpc!, /^http:\/\/127\.0\.0\.1:[1-9]\d{0,4}$/);
  assert.equal(rpc, process.env.PARTICLECS_RPC_URL);
  assert.match(data!, /^0xde0df793(?:[0-9a-f]{2})+$/);
  console.log(await account.signTransaction({ type: 'legacy', chainId: 31337, to: getAddress(to!), data: data as Hex,
    nonce: Number(nonce), gas: BigInt(gas!), gasPrice: BigInt(fee!), value: 0n }));
}
