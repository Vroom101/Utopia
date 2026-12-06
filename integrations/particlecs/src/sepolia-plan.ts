export type Address = `0x${string}`;
export type Role = string;
type Funding = { from: Address; to: Address; valueWei: string };
export type Agent = { seatIndex: number; agentId: string | null; owner: Address | null; operator: Address | null;
  recovery: Address | null; governedAccount: Address | null; keylessSeat: Address | null; mintIndex: string; mintSalt: Address;
  timeLockPeriodSec: string; configurationReceiptHashes: Address[] | null };
export type Config = {
  executionEnabled: boolean; network: { chainId: number; poolManager: Address; basicFactory: Address; basicAccount: Address; genesisHash: Address|null };
  confirmationPolicy: { dependentConfirmations: number; publicationBlockTag: string };
  canonical: { governanceAuthority: Address; engineSigner: Address; initialEpoch: number; abiArrayKeccak256: Address; vectorSha256: string };
  budget: { ceilingWei: string; maximumFeePerGasWei: string | null; priorityFeeCapWei: string | null; fundingTransfers: Funding[]|null };
  roles: { fundingWallets: Address[]|null; deploymentOwner: Address|null; adapterDeployer: Address|null; broadcaster: Address|null; treasuryReviewer: Address|null;
    f1Orchestrator: Address|null; shockOperator: Address|null; sharedU2Deployer: Address|null; sharedAdmissionOwner: Address|null };
  sharedU2: { manifestReference: string|null; approvedExecutionConfig: unknown; authority: Address|null; adapter: Address|null; controller: Address|null;
    custodian: Address|null; router: Address|null; hook: Address|null; gc: Address|null; raw: Address|null; part: Address|null;
    binding: Record<string,unknown>|null; bindingDigest: Address|null; logicalMatchId: Address|null; attemptId: Address|null;
    scenarioId: Address|null; rulesetSha256: Address|null };
  agents: Agent[];
  demonstration: { authorizedOperationReference: string|null; refusalOperationReference: string|null; selectedSeatIndex: number|null;
    expandedDirections: string[]; fullMatchTraceReference: string|null; fullMatchSwaps: number|null; fullMatchShocks: number|null;
    fullMatchMaxShockGas: number|null; fullMatchCompletionGas: number|null };
};
export type Fees = { baseFeeWei: bigint; suggestedPriorityFeeWei: bigint; blockGasLimit: bigint };
const confirmations = { dependentConfirmations: 3, publication: 'finalized and canonical block hash matched' };
const failure = 'Stop dependent work; reconcile canonical receipt, nonce and state before any replacement. No automatic retry or signature renewal.';
const basis = {
  u2: 'Actual retained da6b5df local Anvil receipts, provisional fixture. Equivalent Person A Sepolia manifest/simulation must replace these proxies.',
  guard: 'Actual retained local official Account guard batch maximum 4608498, matched SDK batch structure.',
  rbac: 'Actual retained local official Account RBAC batch maximum 4507945, matched SDK batch structure.',
  assoc: 'Actual retained local association maximum 132503; canonical anchor read may add gas.',
};
function nat(value: string | number, name: string) {
  if (!/^\d+$/.test(String(value)) || (typeof value==='number' && !Number.isSafeInteger(value))) throw new Error('Invalid unsigned integer: '+name);
  return BigInt(value);
}
export function addressesIn(config: Config): Address[] {
  return [...new Set([config.canonical.engineSigner,config.canonical.governanceAuthority,
    ...Object.values(config.roles).flatMap(x=>Array.isArray(x)?x:[x]),
    ...config.agents.flatMap(a=>[a.owner,a.operator,a.recovery,a.governedAccount,a.keylessSeat]),
    ...(config.budget.fundingTransfers??[]).flatMap(x=>[x.from,x.to])].filter((x): x is Address => x!==null).map(x=>x.toLowerCase() as Address))];
}

export function validateConfig(c: Config) {
  if (c.executionEnabled !== false || c.network.chainId !== 11155111 || c.canonical.initialEpoch !== 1
    || c.confirmationPolicy.dependentConfirmations !== 3 || c.confirmationPolicy.publicationBlockTag !== 'finalized'
    || nat(c.budget.ceilingWei,'ceiling') > 350000000000000000n) throw new Error('Invalid read-only Sepolia policy');
  if (c.agents.length !== 6 || c.agents.some((a,i)=>a.seatIndex!==i)) throw new Error('Expected six agent slots ordered by Seat index');
  const addr = (x: string) => {
    if (!/^0x[0-9a-f]{40}$/i.test(x)||/^0x0{40}$/i.test(x)) throw new Error('Invalid or zero configuration role address');
    return x.toLowerCase();
  };
  addressesIn(c).forEach(addr);
  for(const a of c.agents) {
    if (nat(a.timeLockPeriodSec,'timelock') < 86400n || nat(a.timeLockPeriodSec,'timelock') > 7776000n) throw new Error('BasicAccount timelock must be 1–90 days');
    nat(a.mintIndex,'mint index');
    if (!/^0x[0-9a-f]{64}$/i.test(a.mintSalt)) throw new Error('Mint salt must be bytes32');
    if (a.owner && a.recovery && addr(a.owner)===addr(a.recovery)) throw new Error('Mint owner and recovery must differ');
    if (c.roles.broadcaster && [a.owner,a.recovery].some(v=>v && addr(v)===addr(c.roles.broadcaster!))) throw new Error('Mint broadcaster must differ from owner and recovery');
  }
  const distinct = (list: (Address|string|null)[], label: string) => {
    const set = list.filter((x):x is string=>x!==null).map(x=>x.toLowerCase());
    if(new Set(set).size!==set.length) throw new Error('Duplicate '+label);
  };
  distinct(c.agents.map(a=>a.agentId),'Agent identity');
  distinct(c.agents.map(a=>a.operator),'Agent operator');
  distinct(c.agents.map(a=>a.keylessSeat),'keyless Seat');
  distinct(c.agents.map(a=>a.governedAccount),'Account');
  distinct(c.agents.map(a=>a.owner ? [addr(a.owner),a.mintIndex,a.mintSalt.toLowerCase()].join(':') : null),'deterministic mint slot');
  const isolated=[c.canonical.governanceAuthority,c.canonical.engineSigner,c.roles.f1Orchestrator,c.roles.broadcaster,c.roles.treasuryReviewer,c.roles.shockOperator,...c.agents.map(g=>g.operator)];
  distinct(isolated,'separated authority, signer, F1, broadcaster, reviewer, shock operator or Agent operator');
  const frozenRoles=[c.roles.deploymentOwner,c.roles.sharedAdmissionOwner,c.sharedU2.adapter,...c.agents.flatMap(a=>[a.owner,a.recovery,a.keylessSeat,a.governedAccount])].filter(Boolean).map(x=>addr(x!));
  if ([c.canonical.engineSigner,c.canonical.governanceAuthority].some(x=>frozenRoles.includes(addr(x)))) throw new Error('Signer/governance collides with a deployment owner, Account key or Seat');
}

type Draft = { id:string; team:'A'|'B'|'Funding'; purpose:string; sender: Address|null; senderRole: Role; target: Address|null; creation?:boolean;
  calldataReference:string; dependencies:string[]; estimatedGas:bigint; limit:bigint; source:string; injectedValue?:bigint; events:string[]; readback:string };
const canonLimit = (n: bigint) => (n*125n+99n)/100n;
const measured = (n:number) => ({estimatedGas:BigInt(n),limit:canonLimit(BigInt(n))});

export function makePlan(c:Config, fees:Fees|null, balances:Record<string,bigint>, mintGas: {observed: bigint; sdkLimit: bigint; probe?:bigint},
  canonicalLiquidityGas:bigint, refusalGas:bigint, mintReadback:Record<number,{address:Address;reusable:boolean;estimateGas:bigint|null}>={},
  adapterEstimate?:bigint) {
  validateConfig(c);
  const ceiling=nat(c.budget.ceilingWei,'ceiling');
  const priority=c.budget.priorityFeeCapWei===null ? (fees?.suggestedPriorityFeeWei??null) : nat(c.budget.priorityFeeCapWei,'priority fee');
  const assumedCap=c.budget.maximumFeePerGasWei===null ? (fees && priority!==null ? 2n*fees.baseFeeWei+priority : null) : nat(c.budget.maximumFeePerGasWei,'maximum fee');
  const requested=fees&&priority!==null?fees.baseFeeWei+(priority<fees.suggestedPriorityFeeWei?priority:fees.suggestedPriorityFeeWei):null;
  const effective=requested===null||assumedCap===null||assumedCap<fees!.baseFeeWei?null:requested<assumedCap?requested:assumedCap;
  const rs=c.roles, u=c.sharedU2, stages:Draft[]=[];
  const push=(d:Draft) => { stages.push(d); return d.id; };
  const dep = (id:string,purpose:string,gas:number,target:Address|null, deps:string[], ref:string, creation=false,senderRole='sharedU2Deployer',sender=rs.sharedU2Deployer) => push({
    id,team:'A',purpose,sender,senderRole,target,creation,calldataReference:'Person A manifest / '+ref,
    dependencies:deps,...measured(gas),source:basis.u2,events:[],readback:'Contract, roles and complete ordered admission wiring from Person A manifest.'});
  const fundIds=new Map<string,string[]>();
  for(const [i,transfer] of (c.budget.fundingTransfers??[]).entries()){
    const from=transfer.from.toLowerCase(), to=transfer.to.toLowerCase();
    if(from===to || !rs.fundingWallets?.some(x=>x.toLowerCase()===from))throw new Error('Invalid internal transfer principal');
    const id=push({id:'fund-'+(i+1),team:'Funding',purpose:'Internal fee payer top-up',sender:transfer.from,senderRole:'fundingWallet',target:transfer.to,
      calldataReference:'empty calldata; EOA transfer only',dependencies:[],estimatedGas:21000n,limit:300000n,
      source:'Existing EOA intrinsic gas proxy; ceiling includes a state-creation allowance. Estimate actual recipient and funding state before approval.',
      injectedValue:nat(transfer.valueWei,'funding transfer'),events:[],readback:'Receipt status, actual value, and payer balances at canonical confirmation block.'});
    fundIds.set(to,[...(fundIds.get(to)??[]),id]);
  }
  const authority=dep('u2-authority','Deploy qualified DeploymentAuthority',4751861,null,[],'DeploymentAuthority(owner)',true);
  const adapter=push({id:'canonical-adapter',team:'B',purpose:'Deploy accepted canonical adapter',sender:rs.adapterDeployer,senderRole:'adapterDeployer',target:null,creation:true,
    calldataReference:'GovernedU2MarketAdapter(deploymentOwner, sharedU2.authority, canonical.governanceAuthority, canonical.engineSigner)',
    dependencies:[authority],estimatedGas:adapterEstimate??3500000n,limit:adapterEstimate===undefined?4500000n:canonLimit(adapterEstimate),
    source:adapterEstimate===undefined?'Provisional 2567387 gas local receipt plus allowance for canonical bytecode/lifecycle; current public state creation repricing may materially change this.':'Sepolia eth_estimateGas against the compiled canonical artifact and actual constructor inputs.',
    events:['SignerRotated(1,zero,initialEngineSigner,block)'],readback:'Runtime code hash; owner; Authority; immutable governance; active signer; currentEpoch=1.'});
  let tail=dep('u2-controller','Deploy attempt controller',270820,null,[authority],'U2AttemptController CREATE2',true);
  for(const [kind,gas] of [['custodian',1017962],['gc',730231],['raw',730243],['part',730159],['router',1040738],['hook',2414414]] as const){
    tail=dep('u2-deploy-'+kind,'Deploy fresh '+kind,gas,u.controller,[tail],'controller.deploy '+kind);
  }
  for(const [kind,gas] of [['bind-router-hook',56255],...Array.from({length:6},(_,i)=>['register-seat-'+i,82641] as const),
    ['freeze-seats',50306],['bind-vault',142813],['finalize-gc',766611],['finalize-raw',811990],['finalize-part',762865],
    ['initialize-raw-pool',88851],['seed-raw',219800],['initialize-part-pool',88886],['seed-part',180800],['seal-controller',43549]] as const){
    tail=dep('u2-'+kind,kind,gas,u.controller,[tail],'controller setup: '+kind);
  }
  const admit=dep('u2-admit','Admit fresh binding including canonical adapter and official PoolManager',1599642,u.authority,
    [tail,adapter],'DeploymentAuthority.admit(bindingV2, authRef)',false,'sharedAdmissionOwner',rs.sharedAdmissionOwner);
  stages.at(-1)!.events=['AttemptAdmitted'];
  const anchor=push({id:'anchor-binding',team:'B',purpose:'Anchor original admitted ExecutionBindingV2',sender:rs.deploymentOwner,senderRole:'deploymentOwner',target:u.adapter,
    calldataReference:'anchorBinding(approved shared manifest binding)',dependencies:[admit],...measured(180000),source:'Conservative planning allowance; estimate after actual admission.',
    events:['BindingAnchored'],readback:'Original digest matches authority.attempt and adapter.anchoredBinding; initial ordinal remains zero.'});
  const allReady:string[]=[];
  for(const a of c.agents){
    const label='seat-'+a.seatIndex, current=mintReadback[a.seatIndex], account=current?.reusable?current.address:null;
    const mintId=label+'-mint';
    if (!current?.reusable) push({id:mintId,team:'B',purpose:'Deterministic official BasicAccount mint and atomic initialization',sender:a.owner,senderRole:label+' initial owner',
      target:c.network.basicFactory,calldataReference:'cloneBloxDeterministic(owner,broadcaster,recovery,timeLockPeriodSec,mintIndex,mintSalt)',
      dependencies:[],estimatedGas:current?.estimateGas??mintGas.probe??mintGas.observed,limit:mintGas.sdkLimit,
      source:current?.estimateGas!==null&&current?.estimateGas!==undefined?'Sepolia eth_estimateGas using configured actual owner/arguments':
        mintGas.probe!==undefined?'Synthetic Sepolia eth_estimateGas with sender balance override; SDK send limit.':'Pinned official Sepolia catalog observed deterministic mint; SDK send limit.',
      events:['BloxCloned'],readback:'Recompute predicted address, check isClone, exact EIP-1167 runtime, owner, broadcaster, recovery and timelock. A missing local receipt never triggers a new mint if code exists.'});
    const verifiedMint=current?.reusable?[]:[mintId];
    const guard=push({id:label+'-guard',team:'B',purpose:'Register four canonical selectors and whitelist exact adapter',sender:rs.broadcaster,senderRole:'broadcaster',target:account,
      calldataReference:'Official guardConfigBatchRequestAndApprove; owner signs unsigned GuardController batch from permission payload builder.',
      dependencies:[anchor,...verifiedMint],...measured(4608498),source:basis.guard,events:['Account TransactionEvent COMPLETED=5','TxExecutionResult'],
      readback:'All four schemas and exact single adapter targets; no legacy schemas or targets. Owner signature, official handler and nonce required.'});
    const rbac=push({id:label+'-rbac',team:'B',purpose:'Grant exact operator and broadcaster permissions',sender:rs.broadcaster,senderRole:'broadcaster',target:account,
      calldataReference:'Official roleConfigBatchRequestAndApprove; owner signs unsigned RuntimeRBAC batch from permission payload builder.',
      dependencies:[guard],...measured(4507945),source:basis.rbac,events:['Account TransactionEvent COMPLETED=5','TxExecutionResult'],
      readback:'Operator member count=1; correct broadcaster; exact selector action bits and official handlers; separate treasury policy.'});
    const associate=push({id:label+'-associate',team:'B',purpose:'Freeze the Account to its admitted keyless Seat',sender:rs.deploymentOwner,senderRole:'deploymentOwner',target:u.adapter,
      calldataReference:'associate(attemptId,bindingDigest,seatIndex,actualAccount,operator)',dependencies:[anchor,...verifiedMint],...measured(132503),
      source:basis.assoc,events:['SeatAssociated'],readback:'Both adapter mappings agree with official Account and router.seatAccount; compare owner-supplied roster.'});
    allReady.push(rbac,associate);
  }
  const selected=c.demonstration.selectedSeatIndex;
  const selectedAccount=selected!==null?mintReadback[selected]?.reusable===true?mintReadback[selected]!.address:null:null;
  const demo = (id:string, purpose:string, gas:bigint, dependencies:string[], success:boolean) => ({
    id,team:'B' as const,purpose,sender:rs.broadcaster,senderRole:'broadcaster',target:selectedAccount,
    calldataReference:success?'Person A reserves exact canonical operation; prepare Account new meta tx (signed txId 0), journal raw signed outer bytes before later broadcast.':
      'Person A approves a separate disposable operation with a valid Account/Engine authorization and deliberately mismatched expected output.',
    dependencies,estimatedGas:gas,limit:canonLimit(gas),source:'Accepted canonical Anvil receipt measured gas; estimate with actual public calldata after prerequisites.',
    events:success?['COMPLETED=5','GovernedOperation','Settled','OperationSettled']:['FAILED=6','TxExecutionResult with revert selector'],
    readback:success?'Verify receipt outcome, matched operation identity, ordinal and protected reserves/supplies.':'D6: Account nonce may advance while both replay keys, ordinal and protected balances/reserves remain unchanged.' });
  const settled=push(demo('demo-success','One actual coordinated governed settlement',canonicalLiquidityGas,allReady,true));
  push(demo('demo-refusal','One actual coordinated canonical terminal refusal',refusalGas,[settled],false));
  const expanded=[...stages];
  for(const [i,direction] of c.demonstration.expandedDirections.entries()){
    if(!['buyRaw','sellRaw','buyPart','sellPart'].includes(direction))throw Error('Unknown expanded market direction');
    expanded.push(demo('expanded-'+(i+1),'Additional authorized '+direction,canonicalLiquidityGas,[expanded.at(-1)!.id],true));
  }
  const full = c.demonstration;
  const priced=(d:Draft)=>{
    const internal=d.team==='Funding'?(d.injectedValue??0n):0n;
    return {...d,dependencies:[...new Set([...d.dependencies,...(d.team!=='Funding'&&d.sender?fundIds.get(d.sender.toLowerCase())??[]:[])])],
      valueWei:internal, externalProtocolValueWei:0n, confirmationGate:confirmations, failureHandling:failure,
      preparationStatus:d.sender && (d.target!==null || d.creation) ? 'ADDRESSES_AVAILABLE_REQUIRES_APPROVED_CALLDATA' : 'AWAITING_ADDRESSES',
      maximumFeePerGasWei:assumedCap, priorityFeeCapWei:priority, expectedGasFeeWei:effective===null?null:effective*d.estimatedGas,
      maximumGasFeeWei:assumedCap===null?null:assumedCap*d.limit};
  };
  function summarize(name:string, rows:Draft[], unknownFunding=true){
    const gas=rows.reduce((n,r)=>n+r.estimatedGas,0n), limit=rows.reduce((n,r)=>n+r.limit,0n);
    const gross=rows.reduce((n,r)=>n+(r.injectedValue??0n),0n);
    const cap=assumedCap===null?null:limit*assumedCap;
    const feeByPayer:Record<string,bigint>={};
    for(const r of rows){const k=r.sender?.toLowerCase()??'UNSET:'+r.senderRole;feeByPayer[k]=(feeByPayer[k]??0n)+r.limit;}
    const payerBalances=Object.entries(feeByPayer).map(([key,gasLimit])=>{
      const opening=balances[key]??null, credits=(c.budget.fundingTransfers??[]).filter(f=>f.to.toLowerCase()===key).reduce((n,f)=>n+BigInt(f.valueWei),0n),
        debits=(c.budget.fundingTransfers??[]).filter(f=>f.from.toLowerCase()===key).reduce((n,f)=>n+BigInt(f.valueWei),0n);
      const maximumGasFeeWei=assumedCap===null?null:gasLimit*assumedCap;
      const remaining=opening===null||maximumGasFeeWei===null?null:opening+credits-debits-maximumGasFeeWei;
      return { payer:key,gasLimit,maximumGasFeeWei,openingBalanceWei:opening,creditsWei:credits,debitsWei:debits,
        remainingAfterMaxExposureWei:remaining,unfundedWei:remaining===null?null:remaining<0n?-remaining:0n };
    });
    const teamTotals=Object.fromEntries(['A','B','Funding'].map(team=>{
      const sub=rows.filter(r=>r.team===team);
      return [team,{estimatedGas:sub.reduce((n,r)=>n+r.estimatedGas,0n),gasLimit:sub.reduce((n,r)=>n+r.limit,0n)}];
    }));
    const overBlock=fees?rows.filter(r=>r.limit>fees.blockGasLimit).map(r=>r.id):[];
    const infeasibleFeeCap=fees&&assumedCap!==null&&(assumedCap<fees.baseFeeWei || (priority!==null&&priority>assumedCap));
    const isFunder=(address:string)=>rs.fundingWallets?.some(f=>f.toLowerCase()===address.toLowerCase())===true;
    const sponsorOutflow=assumedCap===null||unknownFunding||!rs.fundingWallets?.length?null:
      rows.filter(row=>row.sender&&isFunder(row.sender)).reduce((n,row)=>n+row.limit*assumedCap
        +(row.team==='Funding'&&row.target&&!isFunder(row.target)?row.injectedValue??0n:0n),0n);
    return { scenario:name, estimatedGas:gas, gasLimit:limit, expectedGasFeeWei:effective===null?null:gas*effective, maximumGasFeeWei:cap,
      grossInternalFundingTransfersWei:unknownFunding?null:gross, knownGrossFundingTransfersWei:gross, externalProtocolValueWei:0n,
      maximumNetTeamExpenditureWei:cap, maximumFundingPrincipalOutflowWei:sponsorOutflow, breakEvenMaximumFeePerGasWei:ceiling/limit, ceilingWei:ceiling, teamTotals, payerBalances, overBlock,
      feeCeilingResult:cap===null?'FEES_UNOBSERVED':cap>ceiling||(sponsorOutflow!==null&&sponsorOutflow>ceiling)?'OVER_CEILING_AT_PROPOSED_FEE_CAP':overBlock.length?'TX_LIMIT_EXCEEDS_OBSERVED_BLOCK':
        infeasibleFeeCap?'FEE_CAP_CANNOT_CLEAR_READBACK':unknownFunding||payerBalances.some(x=>x.unfundedWei===null||x.unfundedWei>0n)?
        'WITHIN_CEILING_CONDITIONAL_ON_FUNDING_AND_PREFLIGHT':'WITHIN_MODELLED_CEILING', executionApproved:false };
  }
  const A=summarize('A',stages,c.budget.fundingTransfers===null), B=summarize('B',expanded,c.budget.fundingTransfers===null);
  const {fullMatchTraceReference,fullMatchSwaps,fullMatchShocks,fullMatchMaxShockGas,fullMatchCompletionGas}=full;
  let C:object={status:'BLOCKED_BY_QUALIFIED_MATCH_TRACE',estimatedGas:null,maximumGasFeeWei:null,requestedTurns:60};
  if(fullMatchTraceReference&&fullMatchSwaps!==null&&fullMatchShocks!==null&&fullMatchMaxShockGas!==null&&fullMatchCompletionGas!==null) {
    const repeatSetup=stages.filter(row=>(row.team==='A'&&row.id!=='u2-authority')||row.id===anchor||row.id.endsWith('-associate'));
    const matchRows:Draft[]=[...repeatSetup];
    for(const [kind,count,gas,team,senderRole,sender] of [
      ['swap',fullMatchSwaps,canonicalLiquidityGas,'B','broadcaster',rs.broadcaster],
      ['shock',fullMatchShocks,BigInt(fullMatchMaxShockGas),'A','shockOperator',rs.shockOperator],
      ['complete',1,BigInt(fullMatchCompletionGas),'A','sharedAdmissionOwner',rs.sharedAdmissionOwner],
    ] as const){
      nat(count,'trace transaction count');
      for(let i=0;i<count;i++)matchRows.push({id:'match-'+kind+'-'+(i+1),team,purpose:'Trace '+kind,senderRole,sender,target:null,
        calldataReference:'Person A approved Match trace and journal',dependencies:[],estimatedGas:gas,limit:canonLimit(gas),
        source:'Canonical local swap maximum or qualified U3/U4 mined gas',events:[],readback:'Requires coordinated Match execution and verifier.'});
    }
    C={...summarize('C',[...stages,...matchRows],c.budget.fundingTransfers===null),status:'CONDITIONAL_TRACE_MODEL',requestedTurns:60,
      swaps:fullMatchSwaps,shocks:fullMatchShocks,fullMatchTraceReference,
      additionalEstimatedGas:matchRows.reduce((n,r)=>n+r.estimatedGas,0n),
      note:'Includes A and a separate Match attempt; assumes reuse of the Authority, adapter, six Accounts and permissions. Actual trace operations remain under Person A journal.'};
  }
  return { approval:'PUBLIC_BROADCAST_NOT_AUTHORIZED', abiStatus:'ABI_PENDING', readiness:'SEPOLIA_PREPARATION_BLOCKED_BY_UNRESOLVED_APPROVAL_INPUTS',
    feeAssumptions:{ expectedEffectiveFeePerGasWei:effective, maximumFeePerGasWei:assumedCap, priorityFeeCapWei:priority,
      source:c.budget.maximumFeePerGasWei===null?'Observed 2 × base + suggested tip proposal; never authorization':'Configured fee cap subject to independent approval and latest fee recheck' },
    budget:{A,B,C}, scenarioA:stages.map(priced), scenarioBAdditional:expanded.slice(stages.length).map(priced),
    controls:{ ...confirmations, beforeSigning:['chain ID and genesis','approved configuration hash','transaction sender and nonce',
      'target runtime code hash','payer balance and full aggregate ceiling','on-chain readback of dependencies','explicit per-transaction approval'],
      funding:'Net team expenditure is gas plus external value. Internal principal is reported as gross transfer and as payer credits/debits. It is counted once for sponsor disbursement, never again as net expenditure.' },
  };
}
