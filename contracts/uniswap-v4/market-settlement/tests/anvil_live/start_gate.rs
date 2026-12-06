//! U4 START gate on a real local chain: real PoolManager, hook and `executeShock`. `settle_start` settles and
//! reconciles each Turn's START (shock mined and journaled CONFIRMED_SUCCESS) before the Turn's frames exist,
//! then `run_turn` settles the Agents' swaps on the same dense ordinal sequence.
use super::*;
use market_settlement::journal::{verify_journal_dir, Journal, RecordKind, State};

/// The harness's `Node`, started on Worker C's isolated port range (Session 3 process rules: 8621-8629)
/// instead of 8545. Everything after the start (deploy, cast, evidence, `Drop` stopping the child) is the
/// unchanged harness.
fn start_node(name: &str) -> Node {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let bin = std::env::var_os("U2_FOUNDRY_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DEFAULT_BIN));
    for tool in ["anvil", "forge", "cast"] {
        if !bin.join(executable(tool)).is_file() {
            live_environment_unavailable(&format!("{tool} not found in {}", bin.display()));
        }
    }
    let port = (8621..=8629).find(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok())
        .unwrap_or_else(|| live_environment_unavailable("no free loopback port in 8621-8629"));
    let evidence = project.join(format!("../../docs/integrations/uniswap/evidence/U2_C4B_evidence/run-{}/{name}", std::process::id()));
    fs::create_dir_all(&evidence).unwrap();
    let mut command = Command::new(bin.join(executable("anvil")));
    command.args(["--host", "127.0.0.1", "--port", &port.to_string(), "--chain-id", "31337", "--silent"])
        .stdout(Stdio::null()).stderr(fs::File::create(evidence.join("anvil.stderr.log")).unwrap());
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let process = command.spawn().unwrap_or_else(|error| live_environment_unavailable(&format!("start Anvil: {error}")));
    let mut node = Node { process, port, project, bin, evidence };
    node.record("anvil-process", &json!({"pid": node.process.id(), "port": port, "chainId": 31337}));
    for _ in 0..50 {
        if let Some(status) = node.process.try_wait().unwrap() {
            live_environment_unavailable(&format!("Anvil exited {status}"));
        }
        if std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
            assert_eq!(node.cast(&["chain-id"]), "31337");
            assert_eq!(node.cast(&["block-number"]), "0");
            return node;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    live_environment_unavailable(&format!("Anvil failed to listen on 127.0.0.1:{port}"));
}

fn seq_of(journal: &Journal, test: impl Fn(&market_settlement::journal::Record) -> bool) -> u64 {
    journal.records().iter().find(|record| test(record)).map(|record| record.seq).expect("record present")
}

fn block_of(receipt: &Value) -> u64 {
    receipt["blockNumber"].as_str().unwrap().parse().unwrap()
}

#[test]
fn live_start_gate_settles_and_reconciles_the_shock_before_frames_then_swaps() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let node = start_node("start-gate");
    let base = p20_genesis_request().unwrap();
    // Turn 1 scheduled (inject 10 %), Turn 2 unscheduled, Turn 3 scheduled (drain 10 %); swaps in every Turn.
    let plan: [(&[Value], Option<(&str, u64)>); 3] = [
        (&[swap("RAW", "buy", 100_400, 1), swap("PART", "buy", 1_000_000, 1)], Some(("inject", 10))),
        (&[swap("RAW", "sell", 5, 0), swap("PART", "sell", 7, 0)], None),
        (&[swap("RAW", "buy", 150_000, 1)], Some(("drain", 10))),
    ];
    let first = turn_request(&base, None, &[plan[0].0.to_vec()], plan[0].1);
    let (port, start, schedule, _, _) = node.deploy("start-gate", 811, &first, &[], &[(1, true, 10), (3, false, 10)]);
    let tmp = TempDir::new("u4-live-start-gate");
    let mut orch = orchestrator(&port, start, schedule, &tmp);
    orch.require_start_gate();

    let mut prior: Option<Value> = None;
    let mut ordinal = 0_u64;
    let mut rows = Vec::new();
    for (index, (intents, shock)) in plan.iter().enumerate() {
        let turn = index as u32 + 1;
        let dry = turn_request(&base, prior.as_ref(), &[], *shock);
        let real = turn_request(&base, prior.as_ref(), &[intents.to_vec()], *shock);
        let dry_out = native(&dry);
        let expected = native(&real);

        // The gate: no START, no real step (nothing journaled, nothing signed).
        let head = port.head_block().unwrap();
        let refused = orch.run_turn(&real).unwrap_err();
        assert!(matches!(refused, SettleError::ExecutionAuthorization(ref d) if d.contains("START_SEALED")), "{refused:?}");
        assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (head, ordinal));

        let settled = orch.settle_start(&dry).unwrap_or_else(|error| panic!("Turn {turn} START: {error:?}"));
        assert_eq!(settled.turn, turn);
        // Reconciled: the chain's books are the dry step's pools (the post-START pools) before any frame exists.
        let books = port.backing().unwrap();
        assert_eq!(books["reserves"], dry_out["state"]["pools"], "Turn {turn} post-START chain books");
        assert_eq!([port.reserves(Pool::Raw).unwrap(), port.reserves(Pool::Part).unwrap()], settled.post_start);
        assert_eq!(books["reserves"]["PART"], prior.as_ref().map_or(&first["prevState"], |p| &p["state"])["pools"]["PART"],
            "START never moves PART");
        let logs = port.shock_logs(turn..turn + 1).unwrap();
        let journal = orch.journal().unwrap();
        assert!(journal.turn_record(RecordKind::StartSealed, turn).is_some());
        assert!(journal.turn_record(RecordKind::FramesSealed, turn).is_none(), "START precedes the Turn's frames");
        let mut row = json!({"turn": turn, "dryOutputPools": dry_out["state"]["pools"], "postStartChain": books});
        match shock {
            Some(_) => {
                let id = settled.shock_op.unwrap();
                let tx = settled.shock_tx.unwrap();
                let view = journal.op_view(&id).unwrap();
                assert_eq!(view.state, State::ConfirmedSuccess);
                let receipt: Value = serde_json::from_str(&node.cast(&["rpc", "eth_getTransactionReceipt", &hex32(&tx)])).unwrap();
                assert_eq!(receipt["status"], "0x1", "the shock transaction is mined before any observation");
                ordinal += 1;
                assert_eq!(port.last_ordinal().unwrap(), ordinal, "the shock consumed exactly the next shared ordinal");
                assert_eq!(logs.len(), 1, "G1: exactly one ShockApplied log");
                assert_eq!(port.head_block().unwrap(), head + 1, "exactly one START transaction");
                row["shockOp"] = json!(id.hex());
                row["shockTx"] = json!(hex32(&tx));
                row["shockReceiptStatus"] = receipt["status"].clone();
                row["shockBlock"] = receipt["blockNumber"].clone();
                row["shockLogPosition"] = json!(logs[0].position.to_string());
            }
            None => {
                assert_eq!((settled.shock_op, settled.shock_tx), (None, None));
                assert!(logs.is_empty(), "an unscheduled Turn has no shock log");
                assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (head, ordinal), "no START transaction");
                assert_eq!(books["reserves"], prior.as_ref().unwrap()["state"]["pools"], "nothing moves at START");
            }
        }

        let committed = orch.run_turn(&real).unwrap_or_else(|error| panic!("Turn {turn}: {error:?}"));
        assert_eq!(committed.output, expected, "byte-identical to the native step");
        assert_eq!(port.backing().unwrap()["reserves"], expected["state"]["pools"]);
        let journal = orch.journal().unwrap();
        let frames = seq_of(journal, |r| r.kind == RecordKind::FramesSealed && r.turn == Some(turn));
        let start_seq = seq_of(journal, |r| r.kind == RecordKind::StartSealed && r.turn == Some(turn));
        assert!(start_seq < frames);
        let swaps = count_events(&expected, "SWAP_EXECUTED");
        assert_eq!(committed.op_ids.len(), swaps + usize::from(shock.is_some()));
        if let Some(id) = settled.shock_op {
            assert_eq!(committed.op_ids[0], id, "the real plan derives the identical shock, first");
            let confirmed = seq_of(journal, |r| r.op_id.as_deref() == Some(id.hex().as_str()) && r.to == Some(State::ConfirmedSuccess));
            assert!(start_seq < confirmed && confirmed < frames, "shock CONFIRMED_SUCCESS is journaled before FRAMES_SEALED");
            let view = journal.op_view(&id).unwrap();
            assert_eq!(view.history.iter().filter(|s| **s == State::Submitted).count(), 1, "never resubmitted");
            assert_eq!(view.state, State::Applied);
            let shock_block = block_of(view.receipt.as_ref().unwrap());
            for swap in &committed.op_ids[1..] {
                assert!(shock_block < block_of(journal.op_view(swap).unwrap().receipt.as_ref().unwrap()),
                    "the shock is mined before the Turn's swaps");
            }
        }
        // One dense ordinal sequence shared by START shocks and swaps.
        for key in committed.op_ids.iter().skip(usize::from(shock.is_some())) {
            ordinal += 1;
            assert_eq!(port.operation_evidence(key).unwrap()["ordinal"], ordinal.to_string());
        }
        for key in &committed.op_ids {
            let evidence = port.operation_evidence(key).unwrap();
            assert_eq!(evidence["receiptStatus"], "0x1");
            assert_eq!(evidence["ordinal"], journal.records().iter().find(|r| r.to == Some(State::Reserved)
                && r.op_id.as_deref() == Some(key.hex().as_str())).unwrap().body["ordinal"]);
        }
        assert_eq!(port.last_ordinal().unwrap(), ordinal);
        row["frameSeq"] = json!(frames);
        row["startSeq"] = json!(start_seq);
        row["opIds"] = json!(committed.op_ids.iter().map(|id| id.hex()).collect::<Vec<_>>());
        row["committedPools"] = expected["state"]["pools"].clone();
        rows.push(row);
        prior = Some(expected);
    }
    let reserved: Vec<String> = orch.journal().unwrap().records().iter().filter(|r| r.to == Some(State::Reserved))
        .map(|r| r.body["ordinal"].as_str().unwrap().to_string()).collect();
    assert_eq!(reserved, (1..=ordinal).map(|n| n.to_string()).collect::<Vec<_>>(), "dense from 1, no gap or repeat");
    let report = orch.finish().unwrap();
    assert_eq!(report.shock_logs, 2);
    verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
    node.record("start-gate-turns", &json!({"turns": rows, "ordinals": reserved,
        "journal": orch.journal().unwrap().records().iter().map(|r| r.to_json()).collect::<Vec<_>>()}));
}
