"""Standard-library Ethereum Keccak-256 for the scheduler fixture generator."""

from struct import pack, unpack_from


MASK = (1 << 64) - 1
RATE = 136
ROTATIONS = (
    0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43,
    25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14,
)
ROUND_CONSTANTS = (
    0x0000000000000001, 0x0000000000008082, 0x800000000000808A, 0x8000000080008000,
    0x000000000000808B, 0x0000000080000001, 0x8000000080008081, 0x8000000000008009,
    0x000000000000008A, 0x0000000000000088, 0x0000000080008009, 0x000000008000000A,
    0x000000008000808B, 0x800000000000008B, 0x8000000000008089, 0x8000000000008003,
    0x8000000000008002, 0x8000000000000080, 0x000000000000800A, 0x800000008000000A,
    0x8000000080008081, 0x8000000000008080, 0x0000000080000001, 0x8000000080008008,
)


def rotate(lane, bits):
    return ((lane << bits) | (lane >> (64 - bits))) & MASK


def permute(state):
    for constant in ROUND_CONSTANTS:
        columns = [
            state[x] ^ state[x + 5] ^ state[x + 10] ^ state[x + 15] ^ state[x + 20]
            for x in range(5)
        ]
        deltas = [columns[(x - 1) % 5] ^ rotate(columns[(x + 1) % 5], 1) for x in range(5)]
        moved = [0] * 25
        for index, bits in enumerate(ROTATIONS):
            x, y = index % 5, index // 5
            moved[y + 5 * ((2 * x + 3 * y) % 5)] = rotate(state[index] ^ deltas[x], bits)
        for start in range(0, 25, 5):
            for x in range(5):
                state[start + x] = moved[start + x] ^ (
                    ~moved[start + (x + 1) % 5] & moved[start + (x + 2) % 5]
                )
        state[0] ^= constant


def keccak256(data):
    padded = bytearray(data)
    padded.append(1)
    padded.extend(bytes((-len(padded)) % RATE))
    padded[-1] |= 128
    state = [0] * 25
    for start in range(0, len(padded), RATE):
        for index, word in enumerate(unpack_from("<17Q", padded, start)):
            state[index] ^= word
        permute(state)
    return pack("<4Q", *state[:4])
