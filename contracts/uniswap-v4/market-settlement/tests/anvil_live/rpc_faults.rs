//! Perturb one read from a real Anvil without altering its state or broadcasting from the relay.
use super::*;
use std::io::{BufRead, BufReader, Read};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
enum Fault { Calldata, Deadline, Ordinal, Claims, ExtraBlockTransaction }

struct Relay {
    port: u16,
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<Option<Fault>>>,
    hits: Arc<AtomicUsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn read_body(stream: &mut TcpStream) -> Vec<u8> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut reader = BufReader::new(stream);
    let mut length = None;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0, "unexpected EOF in HTTP header");
        if line == "\r\n" { break; }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("content-length") { length = Some(value.trim().parse::<usize>().unwrap()); }
        }
    }
    let mut body = vec![0; length.expect("HTTP content length")];
    reader.read_exact(&mut body).unwrap();
    body
}

impl Relay {
    fn start(real_port: u16, hash: String, block: u64) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap_or_else(|err| live_environment_unavailable(&format!("bind RPC test relay: {err}")));
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let config = Arc::new(Mutex::new(None));
        let hits = Arc::new(AtomicUsize::new(0));
        let (stop_thread, config_thread, hits_thread) = (stop.clone(), config.clone(), hits.clone());
        let thread = std::thread::spawn(move || {
            let block_tag = format!("0x{block:x}");
            let selector = |signature: &str| format!("0x{}", hex::encode(&keccak256(signature.as_bytes())[..4]));
            let ordinal = selector("lastOrdinal()");
            let claims = selector("balanceOf(address,uint256)");
            for stream in listener.incoming() {
                let mut client = stream.unwrap();
                if stop_thread.load(Ordering::SeqCst) { break; }
                let request = read_body(&mut client);
                let value: Value = serde_json::from_slice(&request).unwrap();
                let method = value["method"].as_str().unwrap();
                assert!(matches!(method, "eth_call" | "eth_getBlockByNumber" | "eth_getTransactionByHash"
                    | "eth_getTransactionReceipt" | "eth_getLogs" | "eth_chainId" | "eth_blockNumber"),
                    "the read-only relay refuses {method}");
                let params = &value["params"];
                let mut real = TcpStream::connect((Ipv4Addr::LOCALHOST, real_port)).unwrap();
                write!(real, "POST / HTTP/1.1\r\nHost: 127.0.0.1:{real_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    request.len()).unwrap();
                real.write_all(&request).unwrap();
                let response = read_body(&mut real);
                let mut value: Value = serde_json::from_slice(&response).unwrap();
                let result = &mut value["result"];
                let fault = *config_thread.lock().unwrap();
                let changed = match fault {
                    Some(fault @ (Fault::Calldata | Fault::Deadline))
                        if method == "eth_getTransactionByHash" && params[0] == hash =>
                    {
                        let mut bytes = hex::decode(result["input"].as_str().unwrap().trim_start_matches("0x")).unwrap();
                        if matches!(fault, Fault::Calldata) {
                            bytes[4] ^= 1;
                        } else {
                            let i = 4 + 19 * 32;
                            bytes[i..i + 32].copy_from_slice(&identity::word_u64(block - 1));
                        }
                        result["input"] = json!(format!("0x{}", hex::encode(bytes)));
                        true
                    }
                    Some(fault @ (Fault::Ordinal | Fault::Claims))
                        if method == "eth_call" && params[1] == block_tag && params[0]["data"].as_str()
                            .is_some_and(|data| data.starts_with(if matches!(fault, Fault::Ordinal) { &ordinal } else { &claims })) =>
                    {
                        *result = json!(hex32(&[0; 32]));
                        true
                    }
                    Some(Fault::ExtraBlockTransaction) if method == "eth_getBlockByNumber" && params[0] == block_tag => {
                        result["transactions"].as_array_mut().unwrap().push(json!(hex32(&[0xab; 32])));
                        true
                    }
                    _ => false,
                };
                if changed { hits_thread.fetch_add(1, Ordering::SeqCst); }
                let response = value.to_string();
                write!(client, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()).unwrap();
            }
        });
        Self { port, stop, config, hits, thread: Some(thread) }
    }

    fn set(&self, fault: Fault) {
        self.hits.store(0, Ordering::SeqCst);
        *self.config.lock().unwrap() = Some(fault);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        let result = self.thread.take().unwrap().join();
        if !std::thread::panicking() { result.unwrap(); }
    }
}

#[test]
fn live_mutation_receipt_guards_refuse_inconsistent_readbacks_and_unspent_nonce() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("mutation-rpc-guards") else { return; };
    let base = p20_genesis_request().unwrap();
    let request = turn_request(&base, None, &[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let (port, _, schedule, auth, _) = node.deploy("rpc-guards", 857, &request, &[], &[]);
    let op = external_op(&port, &schedule, &request);
    let call = ExecutionCall::for_operation(port.identity(), &schedule, &op, port.head_block().unwrap() + 16).unwrap();
    let tx = port.sign(&op, &call).unwrap();
    port.track_operation(&op).unwrap();
    port.track_submission(&op.id, &tx).unwrap();
    let head = port.head_block().unwrap();
    assert!(matches!(port.lookup(&op.id).unwrap(), Lookup::NotSeen),
        "M21: no receipt and an unspent nonce leave this transaction executable");
    assert_eq!(port.head_block().unwrap(), head);
    assert_eq!(port.last_ordinal().unwrap(), 0);
    port.broadcast(&tx, &op).unwrap();
    // Anvil automine seals the block after eth_sendRawTransaction has returned. Wait (bounded) until the port's own
    // chain lookup confirms the settlement; only Pending/NotSeen are waited on, anything else fails the test here.
    let mut confirmed = false;
    for _ in 0..100 {
        match port.lookup(&op.id).unwrap() {
            Lookup::Confirmed(_) => { confirmed = true; break; }
            Lookup::Pending | Lookup::NotSeen => std::thread::sleep(Duration::from_millis(50)),
            _ => panic!("unexpected lookup outcome right after broadcast"),
        }
    }
    assert!(confirmed, "settlement not confirmed within the bounded 100 x 50 ms wait");
    let operation = port.operation_evidence(&op.id).unwrap();
    let head = port.head_block().unwrap();
    let hash = hex32(&tx.tx_hash);
    assert_eq!(operation["txHash"], hash);
    assert_eq!(operation["receiptStatus"], "0x1");

    let relay = Relay::start(node.port, hash.clone(), head);
    let perturbed = AnvilPort::connect(relay.port, node.bin.join(executable("cast")),
        port.identity().clone(), schedule, &auth).unwrap();
    perturbed.track_operation(&op).unwrap();
    assert!(matches!(perturbed.lookup(&op.id).unwrap(), Lookup::Confirmed(_)));
    let mut results = Vec::new();
    for (fault, reason) in [
        (Fault::Calldata, "mined calldata or signer differs"),
        (Fault::Deadline, "mined calldata or signer differs"),
        (Fault::Ordinal, "did not consume exactly the next ordinal"),
        (Fault::Claims, "ERC-20 balances and ERC-6909 claims do not reconcile"),
        (Fault::ExtraBlockTransaction, "was not isolated in a canonical local Anvil block"),
    ] {
        relay.set(fault);
        let lookup = perturbed.lookup(&op.id).unwrap();
        assert!(relay.hits.load(Ordering::SeqCst) > 0, "{fault:?} did not reach the target read");
        assert!(matches!(lookup, Lookup::Inconsistent(ref detail) if detail.contains(reason)), "{fault:?}: {lookup:?}");
        results.push(json!({"fault": format!("{fault:?}"), "result": format!("{lookup:?}")}));
        assert_eq!(port.head_block().unwrap(), head);
        assert_eq!(port.last_ordinal().unwrap(), 1);
    }
    node.record("rpc-refusals", &json!({"operation": operation, "faults": results, "head": head, "ordinal": 1}));
}
