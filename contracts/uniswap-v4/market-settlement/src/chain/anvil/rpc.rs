use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{json, Value};

use crate::port::PortError;

const RPC_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(super) struct Rpc {
    pub address: SocketAddr,
}

#[derive(Debug)]
pub(super) enum RpcError {
    Transport(String),
    Remote(Value),
}

impl From<RpcError> for PortError {
    fn from(error: RpcError) -> Self {
        match error {
            RpcError::Transport(detail) => PortError::Unavailable(detail),
            RpcError::Remote(detail) => PortError::Rejected(detail.to_string()),
        }
    }
}

fn transport(error: impl std::fmt::Display) -> RpcError { RpcError::Transport(error.to_string()) }

impl Rpc {
    pub fn new(port: u16) -> Result<Self, PortError> {
        if port == 0 { return Err(PortError::Rejected("Anvil port must be nonzero".into())); }
        Ok(Self { address: SocketAddr::from((Ipv4Addr::LOCALHOST, port)) })
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let mut stream = TcpStream::connect_timeout(&self.address, RPC_TIMEOUT).map_err(transport)?;
        stream.set_read_timeout(Some(RPC_TIMEOUT)).map_err(transport)?;
        stream.set_write_timeout(Some(RPC_TIMEOUT)).map_err(transport)?;
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        write!(stream, "POST / HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.address, body.len(), body).map_err(transport)?;
        let mut response = Vec::new();
        stream.take(MAX_RESPONSE + 1).read_to_end(&mut response).map_err(transport)?;
        if response.len() as u64 > MAX_RESPONSE { return Err(transport("RPC response exceeds size limit")); }
        let separator = response.windows(4).position(|window| window == b"\r\n\r\n")
            .ok_or_else(|| transport("malformed RPC HTTP header"))?;
        let header = std::str::from_utf8(&response[..separator]).map_err(transport)?;
        if !header.lines().next().is_some_and(|line| line.starts_with("HTTP/1.1 200 ")) {
            return Err(transport("RPC HTTP status was not 200"));
        }
        let tail = &response[separator + 4..];
        let body = if header.lines().any(|line| line.eq_ignore_ascii_case("transfer-encoding: chunked")) {
            unchunk(tail)?
        } else {
            tail.to_vec()
        };
        let envelope: Value = serde_json::from_slice(&body).map_err(transport)?;
        if envelope["id"] != 1 || envelope["jsonrpc"] != "2.0" {
            return Err(transport("invalid JSON-RPC response envelope"));
        }
        if let Some(error) = envelope.get("error") { return Err(RpcError::Remote(error.clone())); }
        envelope.get("result").cloned().ok_or_else(|| transport("RPC response has no result"))
    }
}

fn unchunk(mut bytes: &[u8]) -> Result<Vec<u8>, RpcError> {
    let mut result = Vec::new();
    loop {
        let end = bytes.windows(2).position(|window| window == b"\r\n")
            .ok_or_else(|| transport("truncated RPC chunk header"))?;
        let size = usize::from_str_radix(std::str::from_utf8(&bytes[..end]).map_err(transport)?, 16)
            .map_err(transport)?;
        bytes = &bytes[end + 2..];
        if size == 0 { return Ok(result); }
        let next = size.checked_add(2).ok_or_else(|| transport("RPC chunk size overflow"))?;
        if bytes.get(size..next) != Some(b"\r\n") { return Err(transport("truncated RPC chunk")); }
        result.extend_from_slice(&bytes[..size]);
        bytes = &bytes[next..];
    }
}
