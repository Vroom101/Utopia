import {createHash} from 'node:crypto';
import {mkdirSync,readFileSync,writeFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {basicFactorySendGasLimit,getOfficialAddress,getOfficialBasicMint,resolveOfficialNetwork} from '@bloxchain/sdk';
import type {OfficialAddressesFile} from '@bloxchain/sdk';
import official from '@bloxchain/contracts/official-deployed-addresses.json' with {type:'json'};
import {createPublicClient,encodeDeployData,http,keccak256,toHex} from 'viem';
import type {Abi,Hex,PublicClient} from 'viem';
import {sepolia} from 'viem/chains';
import {addressesIn,makePlan,validateConfig,type Config} from './sepolia-plan.js';
import {checkHistoricalMint,observe,permissionBatches,prepareMints,probeMint,verifySeat} from './sepolia-readback.js';

const root=new URL('../../../',import.meta.url);
const json=(_key:string,value:unknown)=>typeof value==='bigint'?value.toString():value;
const stringify=(value:unknown)=>JSON.stringify(value,json,2)+'\n';
const sha256=(value:string)=>createHash('sha256').update(value).digest('hex');
const load=(file:string)=>JSON.parse(readFileSync(new URL(file,root),'utf8'));
const readConfig=()=>{
  const override=process.env.PARTICLECS_SEPOLIA_CONFIG;
  return (override?JSON.parse(readFileSync(override,'utf8')):load('integrations/particlecs/sepolia.config.example.json')) as Config;
};
function sanitized(e:unknown){
  return e instanceof Error ? e.message.split('\n')[0]!.replace(/https?:\/\/\S+/g,'[RPC URL hidden]') : 'Unknown read-only RPC failure';
}

async function main(){
  const c=readConfig();
  validateConfig(c);
  if(c.network.poolManager.toLowerCase()!=='0xe03a1074c86cfedd5c142c4f04f1a1536e203543')throw Error('Uniswap Sepolia PoolManager mismatch');
  const network=resolveOfficialNetwork(official as unknown as OfficialAddressesFile,11155111);
  const mint=getOfficialBasicMint(network);
  if(mint.factory.toLowerCase()!==c.network.basicFactory.toLowerCase()||mint.implementation.toLowerCase()!==c.network.basicAccount.toLowerCase())
    throw Error('Configuration does not match pinned official Bloxchain catalog');
  const sdkLimit=basicFactorySendGasLimit(network);
  const catalogGas=official.networks.sepolia.gas.BasicFactory;
  if(sdkLimit!==BigInt(catalogGas.sendWithGasLimit)) throw Error('SDK and catalog mint gas limits differ');
  const related={
    GuardControllerDefinitions:getOfficialAddress(network,'GuardControllerDefinitions'),
    RuntimeRBACDefinitions:getOfficialAddress(network,'RuntimeRBACDefinitions'),
    SecureOwnableDefinitions:getOfficialAddress(network,'SecureOwnableDefinitions'),
    EngineBlox:getOfficialAddress(network,'EngineBlox'),
  };
  const addressCatalog={poolManager:c.network.poolManager,basicFactory:mint.factory,basicAccount:mint.implementation,...related};
  const artifact=load('evidence/particlecs/canonical-local/canonical-adapter-abi.json') as {abi:Abi};
  if(keccak256(toHex(JSON.stringify(artifact.abi)))!==c.canonical.abiArrayKeccak256)throw Error('Canonical ABI array hash mismatch');
  const vector=readFileSync(new URL('evidence/particlecs/canonical-local/canonical-authorization-vectors.json',root),'utf8');
  if(sha256(vector)!==c.canonical.vectorSha256)throw Error('Canonical vector hash mismatch');
  const local=load('evidence/particlecs/canonical-local/governance-evidence.json');
  const swapGas=local.receiptVerification.reduce((m:bigint,x:{gasUsed:string})=>BigInt(x.gasUsed)>m?BigInt(x.gasUsed):m,0n);
  const refusalGas=BigInt(local.targetedDenials.find((x:{kind:string})=>x.kind==='failedSettlement').gasUsed);
  const rpc=process.env.PARTICLECS_SEPOLIA_RPC_URL;
  if(rpc&&new URL(rpc).protocol!=='https:')throw Error('Set PARTICLECS_SEPOLIA_RPC_URL to HTTPS');
  const client:PublicClient|undefined=rpc?createPublicClient({chain:sepolia,transport:http(rpc,{timeout:15_000,retryCount:2})}):undefined;
  let observation:Awaited<ReturnType<typeof observe>>|null=null;
  let mintReadback:Awaited<ReturnType<typeof prepareMints>>={};
  let mintProbe:Awaited<ReturnType<typeof probeMint>>|null=null;
  let historicalMint:Awaited<ReturnType<typeof checkHistoricalMint>>|null=null;
  let adapterEstimate:bigint|undefined;
  const adapterConstructorArgs=[c.roles.deploymentOwner,c.sharedU2.authority,c.canonical.governanceAuthority,c.canonical.engineSigner] as const;
  const simulationLimits:string[]=[];
  const blockers:string[]=[];
  if(client){
    try{observation=await observe(client,c,addressCatalog,addressesIn(c));}
    catch(e){blockers.push('Sepolia infrastructure readback: '+sanitized(e));}
  } else blockers.push('Sepolia RPC endpoint not supplied');
  if(observation&&client){
    try{mintReadback=await prepareMints(client,c,observation.blockNumber,sdkLimit);}
    catch(e){blockers.push('Account mint reconciliation: '+sanitized(e));}
    try{
      mintProbe=await probeMint(client,c.network.basicFactory,observation.blockNumber,sdkLimit);
      if(mintProbe.gas===null)simulationLimits.push('Synthetic official mint eth_call succeeded; provider did not return an eth_estimateGas result.');
    }
    catch(e){simulationLimits.push('Synthetic official mint estimate: '+sanitized(e));}
    try{historicalMint=await checkHistoricalMint(client,c,'0x70e8ba6d207af95f4dfd95e4f1492a4ac867700b3dbf73b421ac028c6667b7d8');}
    catch(e){simulationLimits.push('Historical official mint readback: '+sanitized(e));}
    if(c.roles.adapterDeployer&&adapterConstructorArgs.every(a=>a!==null)){
      try {
        const compiled=load('contracts/particlecs/out-u2/GovernedU2MarketAdapter.sol/GovernedU2MarketAdapter.json') as {bytecode:{object:Hex};abi:Abi};
        if(keccak256(toHex(JSON.stringify(compiled.abi)))!==c.canonical.abiArrayKeccak256)throw Error('Compiled adapter ABI hash mismatch');
        const data=encodeDeployData({abi:compiled.abi,bytecode:compiled.bytecode.object,args:adapterConstructorArgs});
        adapterEstimate=await client.estimateGas({account:c.roles.adapterDeployer,data,blockNumber:observation.blockNumber});
      } catch(e){simulationLimits.push('Adapter deployment estimate: '+sanitized(e));}
    }
  }
  if(adapterEstimate===undefined) simulationLimits.push('Adapter creation needs the actual deployer, owner, approved bytecode and deployed Authority.');
  simulationLimits.push('Public setup and demos need Person A’s approved manifest, actual targets and calldata. Local gas excludes Sepolia state creation repricing.');
  const names=Object.entries(c.roles).filter(([,value])=>value===null).map(([k])=>'roles.'+k);
  const shared=Object.entries(c.sharedU2).filter(([,value])=>value===null).map(([k])=>'sharedU2.'+k);
  const agents=c.agents.flatMap(a=>Object.entries(a).filter(([,value])=>value===null).map(([k])=>'agents['+a.seatIndex+'].'+k));
  const unresolved=[...names,...shared,...agents,...(c.budget.fundingTransfers===null?['budget.fundingTransfers']:[]),
    ...['authorizedOperationReference','refusalOperationReference','selectedSeatIndex'].filter(k=>c.demonstration[k as keyof Config['demonstration']]===null).map(k=>'demonstration.'+k)];
  if(!c.roles.fundingWallets?.length)blockers.push('Funding wallet address missing; reported balance has not been verified');
  if(unresolved.length) blockers.push('Owner deployment manifest and role inputs are incomplete');
  const plan=makePlan(c,observation,observation?.balances??{}, {observed:BigInt(catalogGas.cloneBloxObserved),sdkLimit,probe:mintProbe?.gas??undefined},
    swapGas,refusalGas,mintReadback,adapterEstimate);
  const mapRows=[];
  // Publish complete verified rosters only, never predictions or partial Account addresses.
  if(client && observation?.finalizedBlockNumber!==null && observation?.finalizedBlockNumber!==undefined
    && c.sharedU2.adapter && c.agents.every(a=>a.governedAccount&&a.configurationReceiptHashes?.length&&mintReadback[a.seatIndex]?.reusable)){
    try {
      const auth=load('docs/integrations/particlecs/authorization-abi.provisional.json').qualifiedAuthority as Abi;
      // The historical interface lacks the attempt getter; use the compiled approved source artifact.
      const authorityAbi=auth.some(i=>i.type==='function'&&i.name==='attempt')?auth:
        load('contracts/particlecs/out-u2/DeploymentAuthority.sol/DeploymentAuthority.json').abi as Abi;
      for(const a of c.agents)mapRows.push(await verifySeat(client,c,artifact.abi,authorityAbi,a,mintReadback[a.seatIndex]!,observation.finalizedBlockNumber));
    }catch(e){blockers.push('Finalized roster verification: '+sanitized(e));}
  }
  const ens={format:'particlecs-sepolia-seat-mapping/v1',status:mapRows.length===6?'FINALIZED_PRODUCER_READBACK':'PENDING_PUBLIC_DEPLOYMENT',
    slots:mapRows.length===6?mapRows:c.agents.map(a=>({chainId:11155111,agentId:a.agentId,seatIndex:a.seatIndex,governedAccount:null,seatAddress:null,
      operator:null,authority:null,attemptId:null,bindingDigest:null,canonicalAdapter:null,verificationBlockNumber:null,verificationReference:null}))};
  let permissionInputs:object[]=[];
  const {adapter,attemptId,bindingDigest}=c.sharedU2;
  if(client&&observation&&adapter&&attemptId&&bindingDigest){
    try {
      const anchor=await client.readContract({address:adapter,abi:artifact.abi,functionName:'anchoredBinding',args:[attemptId],
        blockNumber:observation.blockNumber});
      if(typeof anchor!=='string'||anchor.toLowerCase()!==bindingDigest.toLowerCase()||BigInt(bindingDigest)===0n) throw Error('Actual adapter has no matching admission anchor');
      permissionInputs=c.agents.flatMap(a=>a.operator&&mintReadback[a.seatIndex]?.reusable?
        [{seatIndex:a.seatIndex,account:mintReadback[a.seatIndex]!.address,usage:'Fresh-permission payload only. Read current schema, target and grant state before requesting owner approval.',
          ...permissionBatches(client,artifact.abi,adapter,a.operator,{guard:related.GuardControllerDefinitions,rbac:related.RuntimeRBACDefinitions})}]:[]);
    }catch(e){blockers.push('Unsigned permission inputs: '+sanitized(e));}
  }
  const information={
    format:'particlecs-sepolia-preparation/v1',publicBroadcast:'PUBLIC_BROADCAST_NOT_AUTHORIZED',abiStatus:'ABI_PENDING',
    status:plan.budget.A.feeCeilingResult==='OVER_CEILING_AT_PROPOSED_FEE_CAP'?'SEPOLIA_PREPARATION_BLOCKED_BY_BUDGET':
      !observation?'SEPOLIA_PREPARATION_BLOCKED_BY_RPC':
        'SEPOLIA_PREPARATION_BLOCKED_BY_UNRESOLVED_APPROVAL_INPUTS',
    configSha256:sha256(stringify(c)),unresolved,blockers,
    dependencies:{'@bloxchain/contracts':'2.0.0','@bloxchain/sdk':'2.0.2',viem:'2.58.10'},
    sources:{bloxchain:'https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/official-deployed-addresses.json',
      uniswap:'https://developers.uniswap.org/docs/protocols/v4/deployments'},
    addressCatalog,officialMint:{function:'cloneBloxDeterministic(address,address,address,uint256,uint256,bytes32)',
      sender:'initialOwner',initialization:'Atomic; constructor implementation pinned by official factory',catalogObservedGas:catalogGas.cloneBloxObserved,
      sdkSendGasLimit:sdkLimit,estimateReadySeats:Object.keys(mintReadback)},
    configuration:{roles:c.roles,canonical:c.canonical,
      sharedU2:{manifestSupplied:c.sharedU2.manifestReference!==null,executionConfigSupplied:c.sharedU2.approvedExecutionConfig!==null,
        bindingSupplied:c.sharedU2.binding!==null,logicalMatchId:c.sharedU2.logicalMatchId,attemptId:c.sharedU2.attemptId,
        bindingDigest:c.sharedU2.bindingDigest,scenarioId:c.sharedU2.scenarioId,rulesetSha256:c.sharedU2.rulesetSha256,
        authority:c.sharedU2.authority,adapter:c.sharedU2.adapter,controller:c.sharedU2.controller,custodian:c.sharedU2.custodian,
        router:c.sharedU2.router,hook:c.sharedU2.hook,gc:c.sharedU2.gc,raw:c.sharedU2.raw,part:c.sharedU2.part},
      agents:c.agents,executionEnabled:false},
    observation,historicalMint,mintProbe,mintReadback,adapterConstructorArgs,adapterEstimate:adapterEstimate??null,permissionInputs,simulationLimits,
  };
  const publication={format:'particlecs-sepolia-publication-template/v1',status:'PENDING_PUBLIC_DEPLOYMENT',
    provenance:'PRODUCER_READ_ONLY_RPC',chainId:11155111,factory:mint.factory,poolManager:c.network.poolManager,
    compiledAbiArrayKeccak256:c.canonical.abiArrayKeccak256,canonicalVectorSha256:c.canonical.vectorSha256,
    adapter:{address:null,deploymentReceipt:null,runtimeCodeHash:null,governanceAuthorityReadback:null,initialSignerReadback:null},
    accounts:c.agents.map(a=>({seatIndex:a.seatIndex,account:null,mintReceipt:null,permissionReceipts:null,seatAssociation:null})),
    admission:null,settlement:null,refusal:null,totalActualGasFeeWei:null,finalizedBlock:null,
    receiptRequirements:['canonical transaction hash','block number and hash','status and confirmations','effective gas price and gas used','explorer URL'],
    broadcast:'PUBLIC_BROADCAST_NOT_AUTHORIZED',
  };
  const folder=process.env.PARTICLECS_SEPOLIA_OUTPUT_DIR;
  if(folder){
    mkdirSync(folder,{recursive:true});
    for(const [name,value] of Object.entries({'readiness':information,'unsigned-plan':plan,'ens-mapping':ens,'publication-evidence.template':publication})){
      writeFileSync(resolve(folder,name+'.json'),stringify(value));
    }
  }
  console.log(stringify({status:information.status,blockers,observation,budget:plan.budget,unresolved:unresolved.length,
    verifiedSeatCount:mapRows.length===6?6:0}));
}
main().catch(e=>{console.error(sanitized(e));process.exitCode=1});
