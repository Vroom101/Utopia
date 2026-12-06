import { ABIS, BasicFactory, GuardController, GUARD_CONTROLLER_FUNCTION_SELECTORS as Guard, GUARD_CONTROLLER_OPERATION_TYPES,
  GuardConfigActionType, RUNTIME_RBAC_FUNCTION_SELECTORS as Rbac, RUNTIME_RBAC_OPERATION_TYPES, RoleConfigActionType, TxAction,
  encodeRegisterFunction, encodeAddTargetToWhitelist, encodeCreateRole, encodeAddWallet, encodeAddFunctionToRole,
  guardConfigBatchExecutionParams, roleConfigBatchExecutionParams } from '@bloxchain/sdk';
import { decodeFunctionData, encodeFunctionData, keccak256, numberToHex, parseAbi, parseEventLogs, stringToHex, toFunctionSelector, zeroAddress } from 'viem';
import type { Abi, Address, Hex, PublicClient } from 'viem';
import { formatAbiItem } from 'viem/utils';
import { sepolia } from 'viem/chains';
import type { Agent, Config } from './sepolia-plan.js';

const readerAbi=parseAbi([
  'function implementation() view returns (address)', 'function supportsInterface(bytes4) view returns (bool)',
  'function extsload(bytes32) view returns (bytes32)',
  'function owner() view returns (address)', 'function getBroadcasters() view returns (address[])',
  'function getRecovery() view returns (address)', 'function getTimeLockPeriodSec() view returns (uint256)',
  'function seatAccount(uint8) view returns (address)',
]);
const deterministicMintAbi=parseAbi([
  'function cloneBloxDeterministic(address initialOwner,address broadcaster,address recovery,uint256 timeLockPeriodSec,uint256 index,bytes32 salt) returns (address)',
]);
const same=(a:string,b:string)=>a.toLowerCase()===b.toLowerCase();
const legacy=['0x90bf7ee4','0xe209c36e','0x9579b8a8','0xfe175c0e'] as const;
const directionNames=['buyRaw','sellRaw','buyPart','sellPart'] as const;
const ids=['0x749d5dce','0x7fd54083','0x79afa135','0x80348b79'];
const operatorRole=keccak256(stringToHex('AGENT_U2_MARKET_OPERATOR'));
const broadcasterRole=keccak256(stringToHex('BROADCASTER_ROLE'));
const signBit=1 << TxAction.SIGN_META_REQUEST_AND_APPROVE;
const executeBit=1 << TxAction.EXECUTE_META_REQUEST_AND_APPROVE;
const resourceNotFound=keccak256(stringToHex('ResourceNotFound(bytes32)')).slice(0,10);
const cloneRuntime=(template:Address)=>'0x363d3d373d3d3d363d73'+template.toLowerCase().slice(2)+'5af43d82803e903d91602b57fd5bf3';

export async function observe(client: PublicClient, config:Config, addresses:Record<string,Address>, roleAddresses:Address[]) {
  if(await client.getChainId()!==11155111)throw new Error('Wrong RPC chain; expected Sepolia 11155111');
  const head=await client.getBlock({blockTag:'latest'});
  if(head.number===null||!head.hash||head.baseFeePerGas===null)throw new Error('Latest block lacks EIP-1559 chain context');
  const finalized=await client.getBlock({blockTag:'finalized'});
  const height=finalized.number;
  if(height===null||!finalized.hash)throw new Error('Finalized block lacks a canonical number or hash');
  const read = async <T>(label:string, request:Promise<T>) => {
    try { return await request; }
    catch (e) { throw new Error(label+': '+(e instanceof Error?e.message.split('\n')[0]:'RPC error')); }
  };
  const [genesis,priority,contractRows,balances,templateAddress,supportsErc165,poolRead] = await Promise.all([
    read('genesis',client.getBlock({blockNumber:0n})),
    read('priority fee',client.request({method:'eth_maxPriorityFeePerGas'})),
    Promise.all(Object.entries(addresses).map(async ([name,address])=>{
      const code=await read(name+' bytecode',client.getCode({address,blockNumber:height}));
      if(!code||code==='0x')throw new Error('Missing deployed code for official '+name);
      return [name,{address,byteLength:(code.length-2)/2,runtimeCodeHash:keccak256(code)}] as const;
    })),
    Promise.all(roleAddresses.map(async address=>[address.toLowerCase(),await read('role balance',client.getBalance({address,blockNumber:height}))] as const)),
    read('factory implementation()',client.readContract({address:config.network.basicFactory,abi:readerAbi,functionName:'implementation',blockNumber:height})),
    read('template ERC-165',client.readContract({address:config.network.basicAccount,abi:readerAbi,functionName:'supportsInterface',args:['0x01ffc9a7'],blockNumber:height})),
    read('PoolManager extsload',client.readContract({address:config.network.poolManager,abi:readerAbi,functionName:'extsload',args:[('0x'+'0'.repeat(64)) as Hex],blockNumber:height})),
  ]);
  if(config.network.genesisHash&&!same(genesis.hash??'',config.network.genesisHash))throw new Error('Sepolia genesis hash mismatches supplied anchor');
  if(!same(templateAddress,config.network.basicAccount)||!supportsErc165)throw new Error('Official factory/template wiring mismatch');
  const signerCode=await client.getCode({address:config.canonical.engineSigner,blockNumber:height});
  if(signerCode&&signerCode!=='0x')throw new Error('Supplied Engine signer has deployed code at observation block');
  return {chainId:11155111,genesisHash:genesis.hash,expectedGenesisConfigured:config.network.genesisHash!==null,
    blockNumber:height,blockHash:finalized.hash,timestamp:finalized.timestamp,finalizedBlockNumber:height,finalizedBlockHash:finalized.hash,
    feeBlockNumber:head.number,feeBlockHash:head.hash,feeBlockTimestamp:head.timestamp,
    baseFeeWei:head.baseFeePerGas,suggestedPriorityFeeWei:BigInt(priority),blockGasLimit:head.gasLimit,
    contracts:Object.fromEntries(contractRows),factoryImplementation:templateAddress,templateErc165:supportsErc165,poolManagerExtsload:poolRead,
    balances:Object.fromEntries(balances),source:'Sepolia JSON-RPC (read-only, URL omitted); code/state pinned to finalized observation block, base fee from head, tip is node fee suggestion'};
}

export async function prepareMints(client:PublicClient, config:Config, blockNumber:bigint, sdkGas:bigint) {
  const factory=new BasicFactory(client,undefined,config.network.basicFactory,sepolia,sdkGas);
  const result:Record<number,{address:Address;reusable:boolean;estimateGas:bigint|null;data:Hex;lineage:boolean;owner?:Address;recovery?:Address;broadcasters?:readonly Address[];timelock?:bigint;estimateError?:string}>= {};
  for(const a of config.agents) {
    if(!a.owner||!a.recovery||!config.roles.broadcaster) continue;
    const broadcaster=config.roles.broadcaster;
    const args=[a.owner,broadcaster,a.recovery,BigInt(a.timeLockPeriodSec),BigInt(a.mintIndex),a.mintSalt] as const;
    const data=encodeFunctionData({abi:ABIS.BasicFactory,functionName:'cloneBloxDeterministic',args});
    // Official SDK deterministic discovery. Factory/template are immutable and were checked at blockNumber.
    const predicted=await factory.predictClone({deployer:a.owner, initialOwner:a.owner,index:BigInt(a.mintIndex),salt:a.mintSalt});
    if(a.governedAccount&&!same(a.governedAccount,predicted))throw new Error('Configured Account differs from predicted mint at Seat '+a.seatIndex);
    const [lineage,code]=await Promise.all([
      client.readContract({address:config.network.basicFactory,abi:ABIS.BasicFactory,functionName:'isClone',args:[predicted],blockNumber}),
      client.getCode({address:predicted,blockNumber}),
    ]);
    if(lineage|| (code&&code!=='0x')){
      const expected=cloneRuntime(config.network.basicAccount);
      if(!lineage||code?.toLowerCase()!==expected)throw new Error('Predicted slot occupied by unexpected runtime at Seat '+a.seatIndex);
      const [owner,recovery,broadcasters,timelock]=await Promise.all([
        client.readContract({address:predicted,abi:readerAbi,functionName:'owner',blockNumber}),
        client.readContract({address:predicted,abi:readerAbi,functionName:'getRecovery',blockNumber}),
        client.readContract({address:predicted,abi:readerAbi,functionName:'getBroadcasters',blockNumber}),
        client.readContract({address:predicted,abi:readerAbi,functionName:'getTimeLockPeriodSec',blockNumber}),
      ]);
      if(!same(owner,a.owner)||!same(recovery,a.recovery)||broadcasters.length!==1||!same(broadcasters[0]!,broadcaster)||timelock!==BigInt(a.timeLockPeriodSec)){
        throw new Error('Existing factory clone mismatches approved roles/configuration at Seat '+a.seatIndex);
      }
      result[a.seatIndex]={address:predicted,reusable:true,estimateGas:null,data,lineage:true,owner,recovery,broadcasters,timelock};
    }else{
      let estimateGas:bigint|null=null;
      let estimateError:string|undefined;
      try {
        estimateGas=await client.estimateGas({account:a.owner,to:config.network.basicFactory,data,value:0n,gas:sdkGas,blockNumber});
      } catch {
        estimateError='RPC could not estimate official mint with actual owner, arguments and observation block';
      }
      if(estimateGas!==null&&estimateGas>sdkGas)throw new Error('Mint gas estimate exceeds official SDK limit at Seat '+a.seatIndex);
      result[a.seatIndex]={address:predicted,reusable:false,estimateGas,data,lineage:false,estimateError};
    }
  }
  return result;
}

export async function probeMint(client:PublicClient, factory:Address, blockNumber:bigint, sdkGas:bigint) {
  const owner:Address='0x000000000000000000000000000000000000c501';
  const broadcaster='0x000000000000000000000000000000000000c502';
  const recovery='0x000000000000000000000000000000000000c503';
  const data=encodeFunctionData({abi:ABIS.BasicFactory,functionName:'cloneBloxDeterministic',
    args:[owner,broadcaster,recovery,86400n,0n,keccak256(stringToHex('Utopia Sepolia ParticleCS direct read-only test'))]});
  const tx={from:owner,to:factory,data,gas:numberToHex(sdkGas)};
  const stateOverride={[owner]:{balance:numberToHex(10n**18n)}};
  const before=await client.getBlock({blockTag:'finalized'});
  if(before.number!==blockNumber)throw new Error('Finalized head moved since the infrastructure observation');
  // Verify that the exact call succeeds independently of any provider estimator gas cap.
  const simulation=await client.request({method:'eth_call',params:[tx,'finalized',stateOverride]});
  if(simulation.length!==66)throw new Error('Official mint eth_call did not return a clone address');
  let gas:bigint|null=null;
  let estimateStatus='AVAILABLE';
  try { gas=BigInt(await client.request({method:'eth_estimateGas',params:[tx,'finalized',stateOverride]})); }
  catch { estimateStatus='RPC_ESTIMATE_REVERTED_OR_UNAVAILABLE'; }
  const after=await client.getBlock({blockTag:'finalized'});
  if(!before.hash||before.hash!==after.hash)throw new Error('Finalized head changed during the mint probe');
  if(gas!==null&&gas>sdkGas)throw new Error('Synthetic mint exceeds Sepolia SDK limit');
  return {gas,estimateStatus,ethCallStatus:'SUCCESS',gasLimit:sdkGas,blockNumber,
    source:'Read-only eth_call and eth_estimateGas with synthetic roles and a sender balance override'};
}

function marketFunctions(abi:Abi) {
  return directionNames.map((name,i)=>{
    const fn=abi.find(x=>x.type==='function'&&x.name===name);
    if(fn?.type!=='function'||toFunctionSelector(fn)!==ids[i])throw new Error('Canonical selector mismatch: '+name);
    return {selector:toFunctionSelector(fn),signature:formatAbiItem(fn),name:'PARTICLECS_U2_'+name.toUpperCase()};
  });
}

export function permissionBatches(client:PublicClient, abi:Abi, adapter:Address, operator:Address, definitions:{guard:Address;rbac:Address}) {
  const funcs=marketFunctions(abi);
  const guard=guardConfigBatchExecutionParams(client,definitions.guard,funcs.flatMap(f=>[
    {actionType:GuardConfigActionType.REGISTER_FUNCTION,data:encodeRegisterFunction(client,definitions.guard,f.signature,f.name,[TxAction.SIGN_META_REQUEST_AND_APPROVE,TxAction.EXECUTE_META_REQUEST_AND_APPROVE])},
    {actionType:GuardConfigActionType.ADD_TARGET_TO_WHITELIST,data:encodeAddTargetToWhitelist(client,definitions.guard,f.selector,adapter)},
  ]));
  const add=(role:Hex,selector:Hex,bitmap:number)=>({actionType:RoleConfigActionType.ADD_FUNCTION_TO_ROLE,
    data:encodeAddFunctionToRole(client,definitions.rbac,role,{functionSelector:selector,grantedActionsBitmap:bitmap})});
  const rbac=roleConfigBatchExecutionParams(client,definitions.rbac,[
    {actionType:RoleConfigActionType.CREATE_ROLE,data:encodeCreateRole(client,definitions.rbac,'AGENT_U2_MARKET_OPERATOR',1n)},
    {actionType:RoleConfigActionType.ADD_WALLET,data:encodeAddWallet(client,definitions.rbac,operatorRole,operator)},
    add(operatorRole,Guard.REQUEST_AND_APPROVE_EXECUTION_SELECTOR,signBit),
    ...funcs.flatMap(f=>[add(operatorRole,f.selector,signBit),add(broadcasterRole,f.selector,executeBit)]),
  ]);
  return {
    guard:{executionParams:guard,handlerSelector:Guard.GUARD_CONFIG_BATCH_META_SELECTOR,
      executeSelector:Guard.GUARD_CONFIG_BATCH_EXECUTE_SELECTOR,operationType:GUARD_CONTROLLER_OPERATION_TYPES.CONTROLLER_CONFIG_BATCH},
    rbac:{executionParams:rbac,handlerSelector:Rbac.ROLE_CONFIG_BATCH_META_SELECTOR,
      executeSelector:Rbac.ROLE_CONFIG_BATCH_EXECUTE_SELECTOR,operationType:RUNTIME_RBAC_OPERATION_TYPES.ROLE_CONFIG_BATCH},
    operatorRole, broadcasterRole, marketHandler:Guard.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, legacySelectors:legacy,
  };
}

export async function canonicalReceipt(client:PublicClient, hash:Hex, finalizedRequired:boolean) {
  const receipt=await client.getTransactionReceipt({hash});
  const [canonical,head]=await Promise.all([
    client.getBlock({blockNumber:receipt.blockNumber}),
    client.getBlock({blockTag:finalizedRequired?'finalized':'latest'}),
  ]);
  if(canonical.hash!==receipt.blockHash || head.number===null || (finalizedRequired?head.number<receipt.blockNumber:head.number-receipt.blockNumber+1n<3n)){
    throw new Error(finalizedRequired?'Receipt not canonical/finalized':'Receipt lacks three canonical confirmations');
  }
  return {transactionHash:hash,from:receipt.from,to:receipt.to,blockHash:receipt.blockHash,blockNumber:receipt.blockNumber,status:receipt.status,
    gasUsed:receipt.gasUsed,effectiveGasPrice:receipt.effectiveGasPrice,explorer:'https://sepolia.etherscan.io/tx/'+hash};
}

export async function checkHistoricalMint(client:PublicClient, cfg:Config, hash:Hex) {
  const [ref,tx,receipt]=await Promise.all([canonicalReceipt(client,hash,true),client.getTransaction({hash}),client.getTransactionReceipt({hash})]);
  if(ref.status!=='success'||!ref.to||!same(ref.to,cfg.network.basicFactory)||ref.blockHash!==receipt.blockHash){
    throw new Error('Historical mint is not a finalized successful transaction to the official factory');
  }
  const mint=decodeFunctionData({abi:deterministicMintAbi,data:tx.input});
  const [expectedOwner,expectedBroadcaster,expectedRecovery,expectedTimelock]=mint.args;
  const events=parseEventLogs({abi:parseAbi(['event BloxCloned(address indexed original,address indexed clone,address indexed initialOwner)']),
    eventName:'BloxCloned',logs:receipt.logs}).filter(log=>same(log.address,cfg.network.basicFactory));
  const event=events[0];
  if(events.length!==1||!event||!same(event.args.original,cfg.network.basicAccount)||!same(event.args.initialOwner,expectedOwner)
    ||!same(tx.from,expectedOwner))throw new Error('Historical mint is missing exact official factory lineage evidence');
  const address=event.args.clone, blockNumber=ref.blockNumber;
  const [code,isClone,owner,broadcasters,recovery,timelock]=await Promise.all([
    client.getCode({address,blockNumber}),
    client.readContract({address:cfg.network.basicFactory,abi:ABIS.BasicFactory,functionName:'isClone',args:[address],blockNumber}),
    client.readContract({address,abi:readerAbi,functionName:'owner',blockNumber}),
    client.readContract({address,abi:readerAbi,functionName:'getBroadcasters',blockNumber}),
    client.readContract({address,abi:readerAbi,functionName:'getRecovery',blockNumber}),
    client.readContract({address,abi:readerAbi,functionName:'getTimeLockPeriodSec',blockNumber}),
  ]);
  if(!isClone||code?.toLowerCase()!==cloneRuntime(cfg.network.basicAccount)||!same(owner,expectedOwner)||
    broadcasters.length!==1||!same(broadcasters[0]!,expectedBroadcaster)||!same(recovery,expectedRecovery)||timelock!==expectedTimelock){
    throw new Error('Historical official clone does not show atomic initialization at the receipt block');
  }
  return {receipt:ref,clone:address,gasLimit:tx.gas,owner,broadcasters,recovery,timelock,factoryLineage:isClone,
    source:'Historical independent transaction on Sepolia; neither a team Account nor a present owner estimate'};
}

export async function verifySeat(client:PublicClient, cfg:Config, adapterAbi:Abi, authorityAbi:Abi, agent:Agent,
  mint:Awaited<ReturnType<typeof prepareMints>>[number], finalizedBlock:bigint) {
  const u=cfg.sharedU2;
  if(!agent.agentId||!agent.operator||!agent.owner||!agent.keylessSeat||!agent.governedAccount||!mint.reusable
    ||!same(mint.address,agent.governedAccount)||!u.authority||!u.adapter||!u.router||!u.attemptId||!u.bindingDigest
    ||!cfg.roles.broadcaster||!agent.configurationReceiptHashes?.length)throw new Error('Required finalized Account/Seat inputs are missing');
  const query=async<T>(address:Address,abi:Abi,name:string,args:readonly unknown[]=[],from?:Address)=>
    client.readContract({address,abi,functionName:name,args,account:from,blockNumber:finalizedBlock}) as Promise<T>;
  const adapter=u.adapter;
  const [attempt,anchor,assoc,reverse,keyless,block,code,lineage,owner,recovery,broadcasters,timelock,receiptRefs]=await Promise.all([
    query<{status:number;chainId:bigint;bindingDigest:Hex;swapOperator:Address;router:Address;poolManager:Address}>(u.authority,authorityAbi,'attempt',[u.attemptId]),
    query<Hex>(adapter,adapterAbi,'anchoredBinding',[u.attemptId]),
    query<{configured:boolean;seatAccount:Address;operator:Address}>(adapter,adapterAbi,'association',[u.attemptId,mint.address]),
    query<Address>(adapter,adapterAbi,'accountForSeat',[u.attemptId,agent.seatIndex]),
    query<Address>(u.router,readerAbi,'seatAccount',[agent.seatIndex]),
    client.getBlock({blockNumber:finalizedBlock}),
    client.getCode({address:mint.address,blockNumber:finalizedBlock}),
    query<boolean>(cfg.network.basicFactory,ABIS.BasicFactory,'isClone',[mint.address]),
    query<Address>(mint.address,readerAbi,'owner'),query<Address>(mint.address,readerAbi,'getRecovery'),
    query<Address[]>(mint.address,readerAbi,'getBroadcasters'),query<bigint>(mint.address,readerAbi,'getTimeLockPeriodSec'),
    Promise.all(agent.configurationReceiptHashes.map(async hash=>{
      const [ref,tx,receipt]=await Promise.all([canonicalReceipt(client,hash,true),client.getTransaction({hash}),client.getTransactionReceipt({hash})]);
      const selector=tx.input.slice(0,10);
      const outcomes=new GuardController(client,undefined,mint.address,sepolia).readInnerOutcomes(receipt,{address:mint.address});
      if(receipt.blockHash!==ref.blockHash||!ref.to||!same(ref.to,mint.address)||!same(ref.from,cfg.roles.broadcaster!)||
        ref.blockNumber>finalizedBlock||ref.status!=='success'||!outcomes.some(o=>o.statusName==='COMPLETED')||
        outcomes.some(o=>o.statusName==='FAILED'))throw new Error('Configuration receipt lacks a finalized successful Account outcome');
      return {...ref,selector};
    })),
  ]);
  if(!lineage||code?.toLowerCase()!==cloneRuntime(cfg.network.basicAccount)||!same(owner,agent.owner)||!agent.recovery||!same(recovery,agent.recovery)||
    broadcasters.length!==1||!same(broadcasters[0]!,cfg.roles.broadcaster)||timelock!==BigInt(agent.timeLockPeriodSec)||!block.hash||
    ![Guard.GUARD_CONFIG_BATCH_META_SELECTOR,Rbac.ROLE_CONFIG_BATCH_META_SELECTOR].every(selector=>receiptRefs.some(r=>r.selector===selector))){
    throw new Error('Finalized factory clone, roles, or configuration receipt references mismatch');
  }
  if(attempt.chainId!==11155111n||attempt.status<1||!same(attempt.bindingDigest,u.bindingDigest)||!same(anchor,u.bindingDigest)
    ||!same(attempt.swapOperator,adapter)||!same(attempt.poolManager,cfg.network.poolManager)||!same(attempt.router,u.router)||!assoc.configured||!same(assoc.operator,agent.operator)
    ||!same(reverse,mint.address)||!same(assoc.seatAccount,keyless)||!same(keyless,agent.keylessSeat)||receiptRefs.some(r=>r.status!=='success')){
    throw new Error('Finalized admitted binding, association or successful receipt mismatch at Seat '+agent.seatIndex);
  }
  type Grant={functionSelector:Hex;grantedActionsBitmap:number;handlerForSelectors:Hex[]};
  const rbacAbi=ABIS.RuntimeRBAC as Abi, guardAbi=ABIS.GuardController as Abi;
  const [members,operatorGrants,broadcasterGrants,gov,signer,epoch]=await Promise.all([
    query<Address[]>(mint.address,rbacAbi,'getAuthorizedWallets',[operatorRole],agent.owner),
    query<Grant[]>(mint.address,rbacAbi,'getActiveRolePermissions',[operatorRole],agent.owner),
    query<Grant[]>(mint.address,rbacAbi,'getActiveRolePermissions',[broadcasterRole],agent.owner),
    query<Address>(adapter,adapterAbi,'governanceAuthority'),query<Address>(adapter,adapterAbi,'epochSigner',[1n]),query<bigint>(adapter,adapterAbi,'currentEpoch'),
  ]);
  if(members.length!==1||!same(members[0]!,agent.operator)||!same(gov,cfg.canonical.governanceAuthority)||!same(signer,cfg.canonical.engineSigner)||epoch!==1n)
    throw new Error('Finalized operator or signer configuration mismatch');
  if(await query<boolean>(adapter,adapterAbi,'epochRevoked',[1n])) throw Error('Canonical epoch 1 is revoked');
  const funcs=marketFunctions(adapterAbi);
  const assertGrant=(grants:Grant[],selector:Hex,bitmap:number,exact:boolean)=>{
    const g=grants.find(p=>same(p.functionSelector,selector));
    if(!g||(exact?g.grantedActionsBitmap!==bitmap:(g.grantedActionsBitmap&bitmap)!==bitmap))throw new Error('Unexpected action bitmap at '+selector);
  };
  assertGrant(operatorGrants,Guard.REQUEST_AND_APPROVE_EXECUTION_SELECTOR,signBit,true);
  assertGrant(broadcasterGrants,Guard.REQUEST_AND_APPROVE_EXECUTION_SELECTOR,executeBit,false);
  if(operatorGrants.length!==5||[...operatorGrants,...broadcasterGrants].some(g=>legacy.some(l=>same(l,g.functionSelector))))throw new Error('Unexpected operator/legacy grants');
  for(const f of funcs){
    const [targets,schema]=await Promise.all([
      query<Address[]>(mint.address,guardAbi,'getFunctionWhitelistTargets',[f.selector],agent.owner),
      query<{functionSignature:string;operationType:Hex; supportedActionsBitmap:number}>(mint.address,rbacAbi,'getFunctionSchema',[f.selector],agent.owner),
    ]);
    if(targets.length!==1||!same(targets[0]!,adapter)||schema.functionSignature!==f.signature
      || schema.operationType!==keccak256(stringToHex(f.name))||schema.supportedActionsBitmap!==(signBit|executeBit))throw new Error('Unexpected market schema or target at '+f.selector);
    assertGrant(operatorGrants,f.selector,signBit,true);
    assertGrant(broadcasterGrants,f.selector,executeBit,true);
  }
  for(const selector of legacy){
    try {
      await query(mint.address,rbacAbi,'getFunctionSchema',[selector],agent.owner);
      throw new Error('Legacy selector is registered: '+selector);
    }catch(e){
      if(!(e instanceof Error)||(!e.message.includes(resourceNotFound)&&!e.message.includes('ResourceNotFound')))throw e;
    }
  }
  return {chainId:11155111,agentId:agent.agentId,seatIndex:agent.seatIndex,governedAccount:mint.address,seatAddress:keyless,
    operator:agent.operator,authority:u.authority,attemptId:u.attemptId,bindingDigest:u.bindingDigest,canonicalAdapter:adapter,
    verificationBlockNumber:finalizedBlock,verificationReference:{profile:'PRODUCER_READ_ONLY_RPC',blockHash:block.hash,receiptRefs,
      factoryLineage:lineage,owner,recovery,broadcasters,timelock}};
}
