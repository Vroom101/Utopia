//! The pinned P20 constants (Ruleset 0.9, digest `RULESET_SHA256`). Every value is cross-checked
//! against `fixtures/golden/retail/ruleset-0.9.p20.json` by `tests/wave3_rules.rs`.

pub const RULESET_SHA256: &str = "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb";
pub const TURNS: u16 = 60;
pub const ACTION_FEE: u128 = 1_000;
pub const START_CASH: u128 = 10_000_000;
pub const ATTEMPTS: [u128; 3] = [50, 100, 180];
pub const MAX_INTENTS: usize = 3;
pub const MAX_MESSAGES: usize = 8;
pub const MAX_MESSAGE_BYTES: usize = 4_678;
pub const MAX_TURN_BYTES: usize = 16_384;
pub const MAX_MATCH_BYTES: usize = 1_048_576;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Producer,
    Manufacturer,
    Trader,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Producer, Role::Manufacturer, Role::Trader];
    pub fn idx(self) -> usize {
        self as usize
    }
    pub fn name(self) -> &'static str {
        match self {
            Role::Producer => "Producer",
            Role::Manufacturer => "Manufacturer",
            Role::Trader => "Trader",
        }
    }
    pub fn rules(self) -> &'static RoleRules {
        &ROLE_RULES[self.idx()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Good {
    Raw,
    Part,
    Goods,
}

impl Good {
    pub fn idx(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RoleRules {
    pub fee_per_unit: u128,
    pub duration: u16,
    pub capacity: u128,
    pub in_flight: u128,
    pub facility_cost: u128,
    pub upkeep: u128,
    pub max_facilities: u128,
    pub raw_in: u128,
    pub part_in: u128,
}

pub const ROLE_RULES: [RoleRules; 3] = [
    RoleRules { fee_per_unit: 5_500, duration: 1, capacity: 40, in_flight: 40, facility_cost: 500_000,
        upkeep: 5_000, max_facilities: 3, raw_in: 0, part_in: 0 },
    RoleRules { fee_per_unit: 9_500, duration: 2, capacity: 24, in_flight: 48, facility_cost: 500_000,
        upkeep: 5_000, max_facilities: 3, raw_in: 2, part_in: 0 },
    RoleRules { fee_per_unit: 6_500, duration: 2, capacity: 12, in_flight: 24, facility_cost: 500_000,
        upkeep: 5_000, max_facilities: 3, raw_in: 0, part_in: 2 },
];

/// Holding mGC per completed unit per Turn, indexed RAW, PART, GOODS.
pub const HOLDING: [u128; 3] = [100, 125, 225];
/// Final-mark mGC per completed unit, indexed RAW, PART, GOODS. WIP, facilities and outlets mark zero.
pub const SALVAGE: [u128; 3] = [4_000, 10_000, 20_000];

#[derive(Clone, Copy, Debug)]
pub struct PoolRules {
    pub swap_qty_cap: u128,
    pub max_buy_input: u128,
    pub min_qty: u128,
    pub max_qty: u128,
    pub min_cash: u128,
    pub max_cash: u128,
}

pub const FEE_MULTIPLIER: u128 = 997;
pub const FEE_DENOMINATOR: u128 = 1_000;

/// RAW pool then PART pool.
pub const POOL_RULES: [PoolRules; 2] = [
    PoolRules { swap_qty_cap: 80, max_buy_input: 1_000_000, min_qty: 1_000, max_qty: 16_000,
        min_cash: 10_000_000, max_cash: 160_000_000 },
    PoolRules { swap_qty_cap: 40, max_buy_input: 2_000_000, min_qty: 375, max_qty: 6_000,
        min_cash: 10_800_000, max_cash: 172_800_000 },
];

pub const STORE_COST: u128 = 210_000;
pub const STORE_UPKEEP: u128 = 1_800;
pub const ONLINE_SETUP: u128 = 80_000;
pub const ONLINE_FULFILMENT: u128 = 4_000;
pub const ASK_MIN: u128 = 20_000;
pub const ASK_MAX: u128 = 200_000;
pub const ASK_TICK: u128 = 1_000;
pub const TARGET_MAX: u128 = 30;
pub const STORES_MAX: usize = 2;
pub const TRAVEL_LIMIT: u128 = 7;
