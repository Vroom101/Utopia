// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";

contract ControlledGameToken is ERC20 {
    error Unauthorized();
    error RouteDenied();

    event BootstrapFrozen(address indexed formerMinter, address indexed bootstrapMinter);

    address public bootstrapMinter;
    mapping(address => bool) public systemAddress;
    uint8 private immutable _gameDecimals;

    constructor(string memory name_, string memory symbol_, uint8 decimals_) ERC20(name_, symbol_) {
        _gameDecimals = decimals_;
        bootstrapMinter = msg.sender;
    }

    modifier onlyBootstrap() {
        if (msg.sender != bootstrapMinter) revert Unauthorized();
        _;
    }

    function decimals() public view override returns (uint8) {
        return _gameDecimals;
    }

    function setSystemAddress(address account, bool allowed) external onlyBootstrap {
        if (account == address(0)) revert RouteDenied();
        systemAddress[account] = allowed;
    }

    function mint(address recipient, uint256 amount) external onlyBootstrap {
        _mint(recipient, amount);
    }

    function freezeBootstrap() external onlyBootstrap {
        bootstrapMinter = address(0);
        emit BootstrapFrozen(msg.sender, bootstrapMinter);
    }

    function _update(address from, address to, uint256 amount) internal override {
        if (!systemAddress[to] || (from != address(0) && (!systemAddress[from] || !systemAddress[msg.sender]))) {
            revert RouteDenied();
        }
        super._update(from, to, amount);
    }

    function _approve(address owner, address spender, uint256 value, bool emitEvent) internal override {
        if (value != 0 && (!systemAddress[owner] || !systemAddress[spender])) revert RouteDenied();
        super._approve(owner, spender, value, emitEvent);
    }
}
