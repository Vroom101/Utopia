//! Minimal JSON-RPC over HTTP/1.1 to a node on IPv4 loopback, using only `std::net`.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE: u64 = 64 << 20;

pub(crate) struct Rpc {
    address: SocketAddr,
    pub calls: u64,
}

impl Rpc {
    pub(crate) fn loopback(port: u16) -> Result<Self, String> {
        if port == 0 {
            return Err("RPC port must be nonzero".into());
        }
        Ok(Self { address: SocketAddr::from((Ipv4Addr::LOCALHOST, port)), calls: 0 })
    }

    pub(crate) fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls += 1;
        let mut stream = TcpStream::connect_timeout(&self.address, TIMEOUT).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        write!(stream, "POST / HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.address, body.len(), body).map_err(|e| e.to_string())?;
        let mut response = Vec::new();
        stream.take(MAX_RESPONSE + 1).read_to_end(&mut response).map_err(|e| e.to_string())?;
        if response.len() as u64 > MAX_RESPONSE {
            return Err("RPC response exceeds the size limit".into());
        }
        let split = response.windows(4).position(|window| window == b"\r\n\r\n")
            .ok_or("malformed RPC HTTP response")?;
        let header = std::str::from_utf8(&response[..split]).map_err(|e| e.to_string())?;
        if !header.lines().next().is_some_and(|line| line.starts_with("HTTP/1.1 200")) {
            return Err("RPC HTTP status was not 200".into());
        }
        let tail = &response[split + 4..];
        let body = if header.lines().any(|line| line.to_ascii_lowercase().replace(' ', "") == "transfer-encoding:chunked") {
            unchunk(tail)?
        } else {
            tail.to_vec()
        };
        let envelope: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        if envelope["jsonrpc"] != "2.0" || envelope["id"] != 1 {
            return Err("invalid JSON-RPC envelope".into());
        }
        if let Some(error) = envelope.get("error") {
            return Err(format!("{method}: {error}"));
        }
        envelope.get("result").cloned().ok_or_else(|| format!("{method}: no result"))
    }
}

fn unchunk(mut bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let end = bytes.windows(2).position(|window| window == b"\r\n").ok_or("truncated chunk header")?;
        let size_text = std::str::from_utf8(&bytes[..end]).map_err(|e| e.to_string())?;
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16).map_err(|e| e.to_string())?;
        bytes = &bytes[end + 2..];
        if size == 0 {
            return Ok(out);
        }
        let next = size.checked_add(2).ok_or("chunk size overflow")?;
        if bytes.get(size..next) != Some(b"\r\n") {
            return Err("truncated chunk".into());
        }
        out.extend_from_slice(&bytes[..size]);
        bytes = &bytes[next..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchunks_and_rejects_truncation() {
        assert_eq!(unchunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap(), b"abcde");
        assert!(unchunk(b"5\r\nabc\r\n").is_err());
        assert!(Rpc::loopback(0).is_err());
    }

    #[test]
    fn refused_connection_is_an_error_not_a_result() {
        // Port 1 on loopback has no JSON-RPC server.
        let mut rpc = Rpc::loopback(1).unwrap();
        assert!(rpc.call("eth_chainId", json!([])).is_err());
    }
}
