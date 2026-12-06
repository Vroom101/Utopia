// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Script} from "@uniswap/v4-core/lib/forge-std/src/Script.sol";
import {DeploymentAuthority} from "@agentcapital/u2/DeploymentAuthority.sol";
import {GovernedU2MarketAdapter} from "../src/GovernedU2MarketAdapter.sol";

contract DeployGovernedU2Adapter is Script {
    function run() external {
        address deployer = vm.envAddress("U2_DEPLOYER");
        address owner = vm.envAddress("U2_OWNER");
        address engineTestSigner = vm.envAddress("U2_ENGINE_TEST_SIGNER");
        vm.startBroadcast(deployer);
        DeploymentAuthority authority = new DeploymentAuthority(owner);
        GovernedU2MarketAdapter adapter = new GovernedU2MarketAdapter(owner, authority, engineTestSigner);
        vm.stopBroadcast();
        vm.writeJson(vm.toString(address(authority)), "./u2/deployment-authority.address.json");
        vm.writeJson(vm.toString(address(adapter)), "./u2/governed-adapter.address.json");
    }
}
