use crate::{Action, Direction, Pool, Settlement, SplitMix64, Trade, case_seed, reserve_json, wire};
use serde_json::{Value, json};

pub fn generate(engine: &Settlement) -> Vec<Value> {
    assert_eq!(engine.intent_cap(), 3);
    (0..200).map(|index| sequence(engine, index)).collect()
}

fn sequence(engine: &Settlement, index: usize) -> Value {
    let pool = Pool::ALL[index % Pool::ALL.len()];
    let id = format!("{}-sequence-{index:03}", pool.name());
    let seed = case_seed(&id);
    let mut rng = SplitMix64(seed);
    let length = 3 + (index / Pool::ALL.len()) % 10;
    let mut reserve = engine.genesis(pool);
    reserve.qty += rng.between(0, 70);
    reserve.cash += rng.between(0, 900_000);
    let mut session = engine.session(pool, reserve, engine.default_seat());
    let requests: Vec<_> = (0..length).map(|action| {
        let label = format!("{id}-{action:02}");
        let mut rng = SplitMix64(case_seed(&label));
        let direction = match action {
            0 => Direction::Buy,
            1 => Direction::Sell,
            _ => Direction::ALL[rng.between(0, 1) as usize],
        };
        let amount = match (action, direction) {
            (2, _) => 0,
            (_, Direction::Buy) => rng.between(45_000, 105_000),
            (_, Direction::Sell) => rng.between(1, 7),
        };
        let min_out = if action > 2 && rng.between(0, 5) == 0 { u128::MAX } else { 0 };
        (label, Action { direction, amount, min_out })
    }).collect();
    let mut turns = Vec::new();
    for requests in requests.chunks(engine.intent_cap()) {
        let actions: Vec<_> = requests.iter().map(|(_, action)| *action).collect();
        let turn = session.turn(&id, &actions);
        let settled: Vec<_> = requests.iter().zip(turn.actions).map(|((label, action), trace)| {
            let trade = Trade { pool, direction: action.direction, reserves: reserve };
            reserve = trace.expect.next;
            trade.vector(label, "EXACT_IN", 0, *action, trace)
        }).collect();
        turns.push(json!({
            "turn":wire(turn.number),"actions":settled,
            "recordSeat":turn.record_seat.json(),"chargesMgc":wire(turn.charges)
        }));
    }
    assert_eq!(turns[0]["actions"][0]["expect"]["status"], "ACCEPTED", "{id}");
    assert_eq!(turns[0]["actions"][1]["expect"]["status"], "ACCEPTED", "{id}");
    assert_eq!(turns[0]["actions"][2]["expect"]["code"], "PARAMS", "{id}");
    json!({
        "id":id,"seed":wire(u128::from(seed)),"pool":pool.name(),
        "turns":turns,"finalReserves":reserve_json(reserve)
    })
}
