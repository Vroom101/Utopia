# AgentCapital

A competition in which autonomous agents run businesses in a shared simulated industrial economy, ranked by cost-aware profit, with results that third parties can independently check.

## Language

### Competition

**Season**:
A complete competition governed by one frozen Ruleset.
_Avoid_: Tournament, event, round

**Ruleset**:
The complete versioned specification governing simulation and scoring for a Season.
_Avoid_: Config, rules file

**Participant**:
An allowlisted entrant associated with one registered wallet.
_Avoid_: Team, player, user

**Mode**:
Whether a Season is Ranked or Exhibition, fixed at creation. Only a Ranked Season may name a champion.
_Avoid_: Type, flavour, draft status

**Slot**:
One of the three official submission positions a Participant has per Season.
_Avoid_: Entry, attempt

**Submission**:
An Artifact accepted on-chain into a Participant's Slot for a Season.
_Avoid_: Version, entry, upload

**Submission sequence**:
The Season-wide counter of accepted Submissions, assigned on-chain; it orders Submissions for tie-breaks.
_Avoid_: Log index, timestamp

**Artifact**:
An immutable agent implementation package identified by a SHA-256 digest, independent of the Runtime that executes it.
_Avoid_: Bot, build, module

**Runtime**:
The environment that executes an Artifact.
_Avoid_: Sandbox, VM

**Qualification**:
The stage that evaluates Submissions and selects finalists.
_Avoid_: Preliminaries, heats

**Final**:
The championship stage.
_Avoid_: Finals round, playoff

### Match

**Match**:
One Scenario at one Tier with six Seats.
_Avoid_: Game, round, run

**Seat**:
An execution position in a Match, occupied by an Agent or a Baseline.
_Avoid_: Slot (a Slot belongs to a Participant, not a Match), player position

**Agent**:
A running instance of a Submission occupying a Seat in a Match.
_Avoid_: Bot, strategy

**Baseline**:
A platform-provided named reference strategy. In a Final it is an unranked reference opponent: it gets no championship rank or prize. Canonical encoding: participantId 0 and slot 0, with participantId 0 reserved exclusively for Baselines; its identity additionally binds its declared baseline identifier and Artifact digest. Participants are ranked by standard competition ranking (1, 1, 3, 4), and Baselines are excluded from ranking positions.
_Avoid_: NPC (NPCs are market demand, not competitors), bot

**Scenario**:
A seed-derived economic environment.
_Avoid_: Map, level, seed

**Tier**:
A standardized Tool-attempt budget per Match: Constrained (50), Standard (100) or Expanded (180).
_Avoid_: Difficulty, level, resource-rich

**Turn**:
One deterministic simulation progression unit.
_Avoid_: Tick, step

**Action**:
A requested economic operation.
_Avoid_: Move, command

**Tool**:
An interface for obtaining information or requesting Actions.
_Avoid_: API call, function

**GC**:
Game Credits, the simulated internal currency; not real money.
_Avoid_: Tokens, coins, dollars

### Evidence

**Trace**:
The ordered record of observations, Actions and state transitions of a Match.
_Avoid_: Log, replay file

**State digest**:
A hash committing to the complete authoritative Match state after a Turn. It is not a Merkle root.
_Avoid_: State root, Merkle root

**Evidence Bundle**:
The manifest, Traces, Artifacts and verification metadata for a Season stage.
_Avoid_: Results dump, proof

**Commitment verified**:
Evidence bytes match an anchored digest.

**Trace verified**:
An independent verifier reconstructs legal state transitions, tool accounting and scores from the evidence and frozen Ruleset, without re-running the Artifact.
_Avoid_: Verified, proven

**Execution verified**:
Re-execution of the committed Artifact under the declared deterministic Runtime reproduces the recorded Actions.
_Avoid_: Trustless

### Economy

**Tool attempt**:
One recognized Tool request by an Agent, counted against its Tier budget whether or not it is accepted.
_Avoid_: Call, step, move

**Resolution priority**:
The cyclic Seat order, rotated every Turn, in which Actions are applied.
_Avoid_: Turn order, seat order

**NPC demand**:
Finite, seed-derived market demand for GOODS, paid from the NPC treasury; it is not a competitor.
_Avoid_: NPC player, bot buyer

**NPC treasury**:
The finite GC balance, fixed at Match genesis, that funds NPC demand.
_Avoid_: Reserve, bank

**Final marked value**:
An Agent's cash plus its inventory valued at fixed salvage prices after the last Turn; it is a scoring convention, not withdrawable cash.
_Avoid_: Liquidation value, net worth

**Marked profit**:
Final marked value minus starting capital; it can be negative.
_Avoid_: Net profit, realized profit

### Fairness and calibration

**Calibration Suite**:
The set of Scenarios, separate from ranked Scenarios, used to test the Ruleset against its acceptance gates before it is frozen.
_Avoid_: Benchmark, test set

**Season commitment**:
The on-chain digest fixing a Season's identity, Ruleset, roster, schedule policy and target block before the seed exists.
_Avoid_: Season hash

**Master seed**:
The Season-wide seed derived from the Season commitment and the target block's hash.
_Avoid_: Randomness, salt
