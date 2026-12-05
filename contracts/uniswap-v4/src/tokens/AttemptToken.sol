// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

/// @notice Per-attempt, route-restricted, born-finalized game token (U2-C section 4.1).
/// There is no mint, burn, allowance or allow-list setter. The only authorization is a fixed route table
/// `(caller, from, to)` stored by the one-shot `finalize`. `transfer` is the route `(from, from, to)` and
/// `transferFrom` is the route `(msg.sender, from, to)`. `transferFrom` never reads an allowance.
contract AttemptToken {
    error Unauthorized();
    error AlreadyFinalized();
    error NotFinalized();
    error RouteDenied();
    error ApprovalsDisabled();
    error LengthMismatch();
    error ZeroAddress();
    error InsufficientBalance();

    struct Route {
        address caller;
        address from;
        address to;
    }

    event Transfer(address indexed from, address indexed to, uint256 value);
    event Finalized(bytes32 routesHash, bytes32 genesisHash, uint256 totalSupply);

    string public name;
    string public symbol;
    uint8 public immutable decimals;
    uint256 public totalSupply;
    bool public finalized;
    /// @dev Zero after `finalize`: nobody can ever change supply or routes.
    address public deployer;
    bytes32 public routesHash;
    bytes32 public genesisHash;
    mapping(address => uint256) public balanceOf;
    mapping(bytes32 => bool) private _route;

    constructor(string memory name_, string memory symbol_, uint8 decimals_) {
        name = name_;
        symbol = symbol_;
        decimals = decimals_;
        deployer = msg.sender;
    }

    /// @notice One-shot. Stores the route table and the genesis allocation, then clears the deployer.
    function finalize(Route[] calldata routes, address[] calldata holders, uint256[] calldata amounts) external {
        if (finalized) revert AlreadyFinalized();
        if (msg.sender != deployer) revert Unauthorized();
        if (holders.length != amounts.length) revert LengthMismatch();
        finalized = true;
        deployer = address(0);
        for (uint256 i; i < routes.length; ++i) {
            _route[_routeId(routes[i].caller, routes[i].from, routes[i].to)] = true;
        }
        uint256 supply;
        for (uint256 i; i < holders.length; ++i) {
            if (holders[i] == address(0)) revert ZeroAddress();
            balanceOf[holders[i]] += amounts[i];
            supply += amounts[i];
            emit Transfer(address(0), holders[i], amounts[i]);
        }
        totalSupply = supply;
        routesHash = keccak256(abi.encode(routes));
        genesisHash = keccak256(abi.encode(holders, amounts));
        emit Finalized(routesHash, genesisHash, supply);
    }

    function allowance(address, address) external pure returns (uint256) {
        return 0;
    }

    function approve(address, uint256) external pure returns (bool) {
        revert ApprovalsDisabled();
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        _move(msg.sender, msg.sender, to, amount);
        return true;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        _move(msg.sender, from, to, amount);
        return true;
    }

    function isRoute(address caller, address from, address to) external view returns (bool) {
        return _route[_routeId(caller, from, to)];
    }

    function _move(address caller, address from, address to, uint256 amount) private {
        if (!_route[_routeId(caller, from, to)]) revert RouteDenied();
        uint256 balance = balanceOf[from];
        if (balance < amount) revert InsufficientBalance();
        unchecked {
            balanceOf[from] = balance - amount;
            // The supply is fixed, so a balance can never overflow.
            balanceOf[to] += amount;
        }
        emit Transfer(from, to, amount);
    }

    function _routeId(address caller, address from, address to) private pure returns (bytes32) {
        return keccak256(abi.encode(caller, from, to));
    }
}
