import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import type {PublicClient} from 'viem';
import {makePlan,validateConfig,type Address,type Config} from './sepolia-plan.js';
import {canonicalReceipt} from './sepolia-readback.js';

const config=():Config=>JSON.parse(readFileSync(new URL('../sepolia.config.example.json',import.meta.url),'utf8'));
const fees={baseFeeWei:1000000n,suggestedPriorityFeeWei:2n,blockGasLimit:200000000n};
const mint={observed:76742295n,sdkLimit:100000000n};
const build=(c:Config,quote=fees)=>makePlan(c,quote,{},mint,1327762n,1294703n);

test('six deterministic mints and admission-dependent permissions are budgeted',()=>{
  const plan=build(config());
  assert.equal(plan.scenarioA.filter(r=>r.id.endsWith('-mint')).length,6);
  assert.deepEqual(plan.scenarioA.find(r=>r.id==='seat-0-guard')?.dependencies,['anchor-binding','seat-0-mint']);
  assert.ok(plan.scenarioA.find(r=>r.id==='u2-admit')?.dependencies.includes('canonical-adapter'));
  assert.equal(plan.budget.A.feeCeilingResult,'WITHIN_CEILING_CONDITIONAL_ON_FUNDING_AND_PREFLIGHT');
  assert.equal(plan.approval,'PUBLIC_BROADCAST_NOT_AUTHORIZED');
  assert.ok('swaps' in plan.budget.C && plan.budget.C.swaps===41);
});

test('mint reuse removes the mint row without changing the guard scope',()=>{
  const addr='0x0000000000000000000000000000000000000001';
  const plan=makePlan(config(),fees,{},mint,1327762n,1294703n,{0:{address:addr,reusable:true,estimateGas:null}});
  assert.equal(plan.scenarioA.some(r=>r.id==='seat-0-mint'),false);
  assert.equal(plan.scenarioA.find(r=>r.id==='seat-0-guard')?.target,addr);
});

test('funding principal is separated from consolidated gas and is checked against ceiling',()=>{
  const c=config();
  const sponsor:Address='0x0000000000000000000000000000000000001001';
  const broadcaster:Address='0x0000000000000000000000000000000000001002';
  c.roles.fundingWallets=[sponsor];
  c.roles.broadcaster=broadcaster;
  c.budget.fundingTransfers=[{from:sponsor,to:broadcaster,valueWei:'360000000000000000'}];
  const plan=build(c);
  assert.equal(plan.budget.A.grossInternalFundingTransfersWei,360000000000000000n);
  assert.equal(plan.budget.A.maximumFundingPrincipalOutflowWei,360000000000000000n+300000n*2000002n);
  assert.ok(plan.budget.A.maximumNetTeamExpenditureWei!<BigInt(c.budget.ceilingWei));
  assert.equal(plan.budget.A.feeCeilingResult,'OVER_CEILING_AT_PROPOSED_FEE_CAP');
  assert.ok(plan.scenarioA.find(r=>r.id==='seat-0-guard')?.dependencies.includes('fund-1'));
});

test('rejects conflicting identities and requests to enable execution',()=>{
  const c=config();
  c.roles.broadcaster=c.canonical.engineSigner;
  assert.throws(()=>validateConfig(c),/Duplicate.*broadcaster/);
  assert.throws(()=>validateConfig({...config(),executionEnabled:true}),/read-only Sepolia policy/);
});

test('confirmation and finality gates reject premature and non-canonical receipts',async()=>{
  const hash='0xabc';
  let head=100n, finalized=98n, canonicalHash='0xdef';
  const client={
    getTransactionReceipt:async()=>({blockNumber:100n,blockHash:'0xdef',status:'success'}),
    getBlock:async(input:{blockTag?:string})=>input.blockTag?
      {number:input.blockTag==='finalized'?finalized:head}:{hash:canonicalHash},
  } as unknown as PublicClient;
  await assert.rejects(canonicalReceipt(client,hash,false),/three canonical/);
  head=102n;
  await canonicalReceipt(client,hash,false);
  await assert.rejects(canonicalReceipt(client,hash,true),/canonical\/finalized/);
  finalized=100n;
  await canonicalReceipt(client,hash,true);
  canonicalHash='0x012';
  await assert.rejects(canonicalReceipt(client,hash,true),/canonical\/finalized/);
});
