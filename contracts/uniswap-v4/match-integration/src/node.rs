//! Local processes. The Match run CONNECTS to an already-running loopback Anvil (chain 31337) and never starts or
//! stops it: the chain must stay available until the independent verifier has captured it. `start_detached` is the
//! separate helper (`agentcapital-match start-node`) that starts Anvil detached, so it survives this process, and
//! records its PID; whoever owns the run stops it later by that PID. Every process this crate starts is appended to
//! the process ledger with its PID.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::{Error, Result};

/// Append-only process ledger (one line per event).
#[derive(Clone, Debug, Default)]
pub struct ProcLog(pub Option<PathBuf>);

impl ProcLog {
    pub fn record(&self, line: &str) {
        let Some(path) = &self.0 else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "unix={}.{:03} agentcapital-match(pid={}) {line}", now.as_secs(), now.subsec_millis(),
                std::process::id());
        }
    }
}

pub fn executable(bin: &Path, name: &str) -> PathBuf {
    bin.join(if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() })
}

fn hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Run a short-lived tool to completion, recording its PID.
pub fn run_recorded(log: &ProcLog, label: &str, mut command: Command) -> Result<Output> {
    hidden(&mut command);
    let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|e| Error::new("PROCESS", format!("start {label}: {e}")))?;
    let pid = child.id();
    log.record(&format!("START {label} pid={pid}"));
    let output = child.wait_with_output().map_err(|e| Error::new("PROCESS", format!("wait {label}: {e}")))?;
    log.record(&format!("EXIT {label} pid={pid} status={}", output.status));
    Ok(output)
}

fn listening(port: u16) -> bool {
    TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(300)).is_ok()
}

/// A detached Anvil started by [`start_detached`].
#[derive(Debug)]
pub struct Detached {
    pub pid: u32,
    pub port: u16,
    pub child: std::process::Child,
}

/// Start a fresh Anvil on `127.0.0.1:port` (chain id 31337) DETACHED from this process, wait until it answers, and
/// record its PID. Refuses an occupied port (a running node is never reused or replaced).
pub fn start_detached(bin: &Path, port: u16, stderr_log: &Path, log: &ProcLog) -> Result<Detached> {
    if listening(port) {
        return Err(Error::new("PORT_IN_USE", format!("127.0.0.1:{port} already accepts connections")));
    }
    let anvil = executable(bin, "anvil");
    if !anvil.is_file() {
        return Err(Error::new("ANVIL_UNAVAILABLE", format!("Anvil not found at {}", anvil.display())));
    }
    fs::create_dir_all(stderr_log.parent().expect("log folder"))?;
    let spawn = |flags: u32| {
        let mut command = Command::new(&anvil);
        command.args(["--host", "127.0.0.1", "--port", &port.to_string(), "--chain-id", "31337", "--silent"])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(fs::File::create(stderr_log)?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(flags);
        }
        #[cfg(not(windows))]
        let _ = flags;
        command.spawn()
    };
    // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP, and break away from an enclosing job if the job allows it.
    let child = spawn(0x0000_0008 | 0x0000_0200 | 0x0100_0000).or_else(|_| spawn(0x0000_0008 | 0x0000_0200))
        .map_err(|e| Error::new("ANVIL_UNAVAILABLE", format!("start Anvil: {e}")))?;
    let pid = child.id();
    log.record(&format!("START anvil (detached) pid={pid} port={port} chainId=31337"));
    let mut detached = Detached { pid, port, child };
    let started = Instant::now();
    while !listening(port) {
        if let Some(status) = detached.child.try_wait()? {
            return Err(Error::new("ANVIL_UNAVAILABLE", format!("Anvil exited {status}: {}", fs::read_to_string(stderr_log).unwrap_or_default())));
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err(Error::new("ANVIL_UNAVAILABLE", format!("Anvil pid {pid} did not listen on 127.0.0.1:{port}")));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(detached)
}

/// A connection to an already-running loopback Anvil. This type never starts or stops the node.
pub struct Node {
    pub port: u16,
    log: ProcLog,
    bin: PathBuf,
}

impl Node {
    /// Connect to `127.0.0.1:port`; the node must report chain id 31337 and, for a new attempt, block 0.
    pub fn connect(bin: &Path, port: u16, log: &ProcLog, require_fresh: bool) -> Result<Self> {
        if !listening(port) {
            return Err(Error::new("ANVIL_UNAVAILABLE", format!("no node listens on 127.0.0.1:{port} (start one with start-node)")));
        }
        let node = Self { port, log: log.clone(), bin: bin.to_owned() };
        let chain = node.cast(&["chain-id"])?;
        if chain != "31337" {
            return Err(Error::new("WRONG_CHAIN", format!("node on port {port} reports chain {chain}")));
        }
        if require_fresh {
            let block = node.cast(&["block-number"])?;
            if block != "0" {
                return Err(Error::new("NODE_NOT_FRESH", format!("node on port {port} is at block {block}; a new attempt needs a fresh chain")));
            }
        }
        Ok(node)
    }

    pub fn rpc_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// `cast <args> --rpc-url <this node>`; trimmed stdout.
    pub fn cast(&self, args: &[&str]) -> Result<String> {
        let mut command = Command::new(executable(&self.bin, "cast"));
        command.args(args).args(["--rpc-url", &self.rpc_url()]);
        let output = run_recorded(&self.log, &format!("cast {}", args.first().copied().unwrap_or("")), command)?;
        if !output.status.success() {
            return Err(Error::new("CAST", format!("cast {args:?}: {}", String::from_utf8_lossy(&output.stderr))));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}
