import { parentPort, workerData } from 'node:worker_threads';
import { recoverMessageAddress } from 'viem';
import { openAdmissionService } from '../../server/admission.mjs';
const service = openAdmissionService(workerData.filename, {
  clientForChain: chainId => ({ getChainId: async () => chainId,
    verifyMessage: async input => (await recoverMessageAddress(input)).toLowerCase() === input.address.toLowerCase() }),
  approvedRegistries: { 1: [workerData.registry], 11155111: [workerData.registry] },
  readAuthority: async () => ({ current: { registry: workerData.registry } }),
  verifyAccount: async () => true, // Explicit local fixture adapter; not live Account evidence.
});
parentPort.once('message', async () => {
  try { parentPort.postMessage({ result: await service.admit(workerData.context, workerData.candidate) }); }
  catch (error) { parentPort.postMessage({ error: error.message }); }
  finally { service.close(); }
});
parentPort.postMessage({ ready: true });
