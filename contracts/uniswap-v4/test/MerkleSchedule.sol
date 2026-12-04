// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

/// @notice Test-side builder for the sorted-pair Merkle tree documented in OPERATION_IDENTITY.md.
/// Adjacent nodes pair left to right. An unpaired last node moves up a level unchanged.
library MerkleSchedule {
    function root(bytes32[] memory leaves) internal pure returns (bytes32) {
        require(leaves.length != 0, "empty");
        bytes32[] memory level = leaves;
        while (level.length > 1) level = _parent(level);
        return level[0];
    }

    function proof(bytes32[] memory leaves, uint256 index) internal pure returns (bytes32[] memory out) {
        require(index < leaves.length, "index");
        bytes32[] memory scratch = new bytes32[](_depth(leaves.length));
        uint256 count;
        bytes32[] memory level = leaves;
        while (level.length > 1) {
            uint256 sibling = index ^ 1;
            if (sibling < level.length) scratch[count++] = level[sibling];
            index >>= 1;
            level = _parent(level);
        }
        out = new bytes32[](count);
        for (uint256 i; i < count; ++i) out[i] = scratch[i];
    }

    function pair(bytes32 a, bytes32 b) internal pure returns (bytes32 h) {
        (bytes32 low, bytes32 high) = a < b ? (a, b) : (b, a);
        assembly ("memory-safe") {
            mstore(0x00, low)
            mstore(0x20, high)
            h := keccak256(0x00, 0x40)
        }
    }

    function _parent(bytes32[] memory level) private pure returns (bytes32[] memory next) {
        next = new bytes32[]((level.length + 1) / 2);
        for (uint256 i; i < level.length; i += 2) {
            next[i / 2] = i + 1 < level.length ? pair(level[i], level[i + 1]) : level[i];
        }
    }

    function _depth(uint256 count) private pure returns (uint256 depth) {
        while (count > 1) {
            count = (count + 1) / 2;
            ++depth;
        }
    }
}
