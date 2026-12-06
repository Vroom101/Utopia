// SPDX-License-Identifier: MIT
pragma solidity ^0.8.30;

/// @dev Local fixture token with explicit caller/from/to routes and no allowance API.
/// The Agent account has no mint, burn, approval, or arbitrary transfer permission.
contract FixedRouteToken {
    error Unauthorized();
    error ZeroAddress();
    error InsufficientBalance();
    error RouteDenied();

    address public immutable administrator;
    mapping(address => uint256) public balanceOf;
    mapping(bytes32 => bool) public routeAllowed;

    event Transfer(address indexed from, address indexed to, uint256 amount);
    event RouteSet(address indexed caller, address indexed from, address indexed to, bool allowed);

    constructor(address administrator_) {
        if (administrator_ == address(0)) revert ZeroAddress();
        administrator = administrator_;
    }

    function routeKey(address caller, address from, address to) public pure returns (bytes32) {
        return keccak256(abi.encode(caller, from, to));
    }

    function setRoute(address caller, address from, address to, bool allowed) external {
        if (msg.sender != administrator) revert Unauthorized();
        if (caller == address(0) || from == address(0) || to == address(0)) revert ZeroAddress();
        routeAllowed[routeKey(caller, from, to)] = allowed;
        emit RouteSet(caller, from, to, allowed);
    }

    function mint(address to, uint256 amount) external {
        if (msg.sender != administrator) revert Unauthorized();
        if (to == address(0)) revert ZeroAddress();
        balanceOf[to] += amount;
        emit Transfer(address(0), to, amount);
    }

    function routeMove(address from, address to, uint256 amount) external {
        if (!routeAllowed[routeKey(msg.sender, from, to)]) revert RouteDenied();
        uint256 balance = balanceOf[from];
        if (balance < amount) revert InsufficientBalance();
        unchecked {
            balanceOf[from] = balance - amount;
            balanceOf[to] += amount;
        }
        emit Transfer(from, to, amount);
    }
}
