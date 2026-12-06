import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';
import { decodeFunctionData, encodeFunctionResult, parseAbi, zeroAddress } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { admissionSigningTextV2 } from '../src/identity/admission-v2.ts';
import { openAdmissionService } from '../server/admission.mjs';
import { recoverMessageAddress } from 'viem';

const assets = new Map([
  ['/out/app.js', 'text/javascript'], ['/out/app.css', 'text/css'],
  ['/assets/utopia-valley-bg.png', 'image/png'], ['/assets/city-buildings.png', 'image/png'],
]);
const server = createServer(async (request, response) => {
  const path = new URL(request.url, 'http://127.0.0.1').pathname;
  try {
    const filename = assets.has(path) ? path.slice(1) : 'index.html';
    const data = await readFile(new URL('../dist/' + filename, import.meta.url));
    response.writeHead(200, { 'Content-Type': assets.get(path) ?? 'text/html' }).end(data);
  } catch { response.writeHead(404).end(); }
});
await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
const origin = 'http://127.0.0.1:' + server.address().port;
let browser;
const controller = privateKeyToAccount('0x' + '12'.repeat(32));
const account = '0x' + '22'.repeat(20);
const fixtureRegistry = '0x' + '33'.repeat(20);
const service = openAdmissionService(':memory:', {
  clientForChain: () => ({
    getChainId: async () => 11155111,
    verifyMessage: async (input) => (await recoverMessageAddress(input)).toLowerCase() === input.address.toLowerCase(),
  }),
  approvedRegistries: { 11155111: [fixtureRegistry] },
  readAuthority: async () => ({ current: { registry: fixtureRegistry } }),
  verifyAccount: async (_client, { signature }) => signature === '0x1234',
});
const context = {
  competitionId: 'smoke', matchId: 'smoke', participantId: 'test-participant', agentId: 'test-agent',
  seatId: '0', chainId: 11155111, ensChainId: 11155111, accountChainId: 11155111, governedAccount: account,
};
try {
  browser = await chromium.launch({
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,
    args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'],
  });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  page.setDefaultTimeout(12_000);
  await page.goto(origin + '/demo/arena');
  await page.getByRole('heading', { name: 'Utopia Retail Tycoon' }).waitFor();
  await page.waitForFunction(() => document.querySelector('.tycoon-bg-img')?.naturalWidth > 0);
  assert.ok((await page.request.get(origin + '/assets/city-buildings.png')).ok());

  await page.getByRole('button', { name: 'Agent directory', exact: true }).click();
  await page.getByRole('heading', { name: 'Resolve by name' }).waitFor();
  await page.locator('input[type=file]').last().setInputFiles({
    name: 'invalid.json', mimeType: 'application/json', buffer: Buffer.from('{}'),
  });
  await page.getByRole('alert').filter({ hasText: 'malformed' }).waitFor();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole('heading', { name: 'Resolve by name' }).waitFor();
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));

  // Browser-only fixtures exercise the normal registration UI and the real
  // admission service with isolated authority and Account adapters.
  const resolverAbi = parseAbi(['function resolveWithGateways(bytes,bytes,string[]) view returns (bytes,address)']);
  const textAbi = parseAbi(['function text(bytes32,string) view returns (string)']);
  const addrAbi = parseAbi(['function addr(bytes32) view returns (address)']);
  const block = { number: '0xbb6420', hash: '0x' + 'ab'.repeat(32) };
  const records = {
    'agentcapital.participant': context.participantId, 'agentcapital.governedAccount': account,
    'agentcapital.artifactCommitment': 'ab'.repeat(32), 'agentcapital.artifactVersion': 'v1',
  };
  await page.route(origin + '/test-rpc', async (route) => {
    const { id, method, params } = route.request().postDataJSON();
    let result;
    if (method === 'eth_chainId') result = '0xaa36a7';
    else if (method === 'eth_blockNumber') result = block.number;
    else if (method === 'eth_getBlockByNumber') result = block;
    else {
      const { args: [, calldata] } = decodeFunctionData({ abi: resolverAbi, data: params[0].data });
      let resolved;
      try {
        const { args: [, key] } = decodeFunctionData({ abi: textAbi, data: calldata });
        resolved = encodeFunctionResult({ abi: textAbi, result: records[key] ?? '' });
      } catch {
        resolved = encodeFunctionResult({ abi: addrAbi, result: zeroAddress });
      }
      result = encodeFunctionResult({ abi: resolverAbi, result: [resolved, fixtureRegistry] });
    }
    await route.fulfill({ json: { jsonrpc: '2.0', id, result } });
  });
  let admissionMessage;
  await page.route(origin + '/api/admission/challenge', async (route) => {
    const result = await service.issue(context, route.request().postDataJSON());
    admissionMessage = result.message;
    await route.fulfill({ json: result });
  });
  await page.route(origin + '/api/admission/submit', async (route) => {
    await route.fulfill({ json: await service.admit(context, route.request().postDataJSON()) });
  });

  await page.getByRole('button', { name: 'Register', exact: true }).click();
  await page.getByLabel('Participant identity').fill(context.participantId);
  await page.getByLabel('Agent ENS name').fill('idle.utopia.eth');
  await page.getByLabel('Optional read-only RPC endpoint').fill(origin + '/test-rpc');
  await page.getByLabel('Governed Account address').fill(account);
  await page.getByLabel('Strategy artifact SHA-256 commitment').fill(records['agentcapital.artifactCommitment']);
  await page.getByLabel('Submitted artifact version').fill('v1');
  await page.getByRole('button', { name: 'Resolve ENS' }).click();
  await page.getByText(/ENS records read/).waitFor().catch(async (error) => {
    console.error('Registration errors:', await page.getByRole('alert').allTextContents());
    throw error;
  });
  await page.getByRole('button', { name: 'Capture identity snapshot' }).click();
  await page.getByLabel('ENS controller address').fill(controller.address);
  await page.getByRole('button', { name: 'Request admission challenge' }).click();
  await page.getByLabel('ENS controller signature').waitFor();
  assert.ok(admissionMessage);
  await page.getByLabel('ENS controller signature').fill(await controller.signMessage({ message: admissionSigningTextV2(admissionMessage) }));
  await page.getByLabel('Governed Account signature').fill('0x1111');
  await page.getByRole('button', { name: 'Submit admission' }).click();
  await page.getByText(/Admission rejected/).waitFor();
  await page.getByLabel('Governed Account signature').fill('0x1234');
  await page.getByRole('button', { name: 'Submit admission' }).click();
  await page.getByText('Submission admitted', { exact: true }).waitFor();
  await page.getByText(/Roster assignment · Seat 0/).waitFor();

  await page.getByRole('button', { name: 'Arena', exact: true }).click();
  const replay = await readFile(new URL('../../../fixtures/viewer/genuine/replay-0.json', import.meta.url));
  await page.locator('header input[type=file]').setInputFiles({ name: 'replay.json', mimeType: 'application/json', buffer: replay });
  await page.locator('[data-map-ready=true]').waitFor({ timeout: 30_000 });
  await page.getByRole('button', { name: /Rules/ }).click();
  await page.getByText('Match sidecars', { exact: true }).click();
  await page.getByLabel('Contract references').setInputFiles({
    name: 'invalid.json', mimeType: 'application/json', buffer: Buffer.from('{}'),
  });
  await page.getByText('Expected a U3/U4 contract evidence reference.', { exact: true }).waitFor().catch(async (error) => {
    console.error('Visible status messages:', await page.getByRole('status').allTextContents());
    throw error;
  });
  console.log('Browser smoke passed for static navigation, assets, mobile directory, registration, simulated admission, replay and evidence errors.');
} finally {
  await browser?.close();
  service.close();
  await new Promise((resolve) => server.close(resolve));
}
