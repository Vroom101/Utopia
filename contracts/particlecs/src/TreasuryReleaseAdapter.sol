// SPDX-License-Identifier: MIT
pragma solidity ^0.8.30;

import {FixedRouteToken} from "./FixedRouteToken.sol";

/// @dev Local test-treasury release target. Funds are minted separately from
/// competition backing and can move only through an authorized Account call.
contract TreasuryReleaseAdapter {
    error Unauthorized();
    error InvalidRelease();
    error AlreadyReleased();

    struct ReleaseAuthorization {
        address recipient;
        uint256 amount;
        bool released;
    }

    address public immutable account;
    address public immutable authorizer;
    address public immutable treasury;
    FixedRouteToken public immutable token;
    mapping(bytes32 releaseId => ReleaseAuthorization) public releaseAuthorization;

    event ReleaseAuthorized(bytes32 indexed releaseId, address indexed recipient, uint256 amount);
    event TreasuryReleased(bytes32 indexed releaseId, address indexed recipient, uint256 amount);

    constructor(address account_, address authorizer_, address treasury_, FixedRouteToken token_) {
        if (
            account_ == address(0) || authorizer_ == address(0) || treasury_ == address(0)
                || address(token_) == address(0)
        ) revert Unauthorized();
        account = account_;
        authorizer = authorizer_;
        treasury = treasury_;
        token = token_;
    }

    /// @notice Admin setup is intentionally done before the Account's delayed request.
    function authorizeRelease(bytes32 releaseId, address recipient, uint256 amount) external {
        if (msg.sender != authorizer) revert Unauthorized();
        if (releaseId == bytes32(0) || recipient == address(0) || amount == 0) revert InvalidRelease();
        if (releaseAuthorization[releaseId].recipient != address(0)) revert InvalidRelease();
        releaseAuthorization[releaseId] = ReleaseAuthorization(recipient, amount, false);
        emit ReleaseAuthorized(releaseId, recipient, amount);
    }

    function release(bytes32 releaseId, address recipient, uint256 amount) external {
        if (msg.sender != account) revert Unauthorized();
        ReleaseAuthorization storage authorization = releaseAuthorization[releaseId];
        if (authorization.recipient != recipient || authorization.amount != amount) revert InvalidRelease();
        if (authorization.released) revert AlreadyReleased();
        authorization.released = true;
        token.routeMove(treasury, recipient, amount);
        emit TreasuryReleased(releaseId, recipient, amount);
    }
}
