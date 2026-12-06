import { mainnet, sepolia } from 'viem/chains';

// Official ENS deployment table, checked 2026-12-06. Every live planner also
// validates chain ID and deployed bytecode before producing actionable calls.
export const ENS_DEPLOYMENTS = {
  1: { chain: mainnet, name: 'Ethereum Mainnet', registry: '0xf60aba43e1f7f3dab1186ff03b561401c9df85e2',
    registrar: '0xd6d8369e55c94ae8afa714e6cf7ab5be54d5cc81', paymentToken: '0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48', tokenSymbol: 'USDC',
    explorer: 'https://etherscan.io', rpcVariable: 'UTOPIA_MAINNET_RPC_URL', defaultRpc: 'https://ethereum-rpc.publicnode.com' },
  11155111: { chain: sepolia, name: 'Sepolia', registry: '0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4',
    registrar: '0xf633e7fc17e2bbe0d0965d18ec1821dcb754a3d3', paymentToken: '0x240b0316df57887dbbe58b586508b19e633a14aa', tokenSymbol: 'MockUSDC',
    explorer: 'https://sepolia.etherscan.io', rpcVariable: 'UTOPIA_SEPOLIA_RPC_URL', defaultRpc: 'https://ethereum-sepolia-rpc.publicnode.com' },
};
export function ensDeployment(chainId) {
  const deployment = ENS_DEPLOYMENTS[chainId];
  if (!deployment) throw new Error('ENS provisioning only supports Mainnet (1) or Sepolia (11155111).');
  return deployment;
}
export const deploymentSource = 'https://docs.ens.domains/learn/deployments/';
