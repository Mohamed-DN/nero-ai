//! Pure-Rust async Tokio RESP client for Valkey 9 (BSD-3-Clause; zero `redis` crate deps).
//!
//! Supports Valkey 9 native commands used by NERO AI v4:
//! - `PING`
//! - `HSET` + `HEXPIRE <key> <ttl> FIELDS 1 <field>` (per-field grant TTLs)
//! - `HDEL` (sub-millisecond grant revocation)
//! - `SET <key> <val> NX EX <ttl>` (distributed idempotency keys)
//! - `XADD <stream> * k1 v1 ...` (Valkey Streams event bus)

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[derive(Debug, Error)]
pub enum ValkeyError {
    #[error("valkey io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("valkey protocol error: {0}")]
    Protocol(String),
    #[error("valkey server error: {0}")]
    Server(String),
    #[error("valkey timeout")]
    Timeout,
}

/// Decoded minimal RESP reply subset required for Valkey 9 hot-state operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RespValue {
    Simple(String),
    Integer(i64),
    Bulk(Option<String>),
    Array(Vec<RespValue>),
}

/// Lightweight async Valkey 9 client operating directly over Tokio TCP (zero C/Redis deps).
#[derive(Debug, Clone)]
pub struct ValkeyClient {
    addr: String,
    timeout: Duration,
}

impl ValkeyClient {
    /// Creates a client targeting `host:port` (strips optional `valkey://` URI prefix).
    #[must_use]
    pub fn new(addr: impl Into<String>) -> Self {
        let raw = addr.into();
        let cleaned = raw
            .strip_prefix("valkey://")
            .unwrap_or(&raw)
            .split('/')
            .next()
            .unwrap_or("127.0.0.1:6379")
            .to_string();
        Self {
            addr: cleaned,
            timeout: Duration::from_secs(3),
        }
    }

    /// Returns the resolved `host:port` target.
    #[must_use]
    pub fn addr(&self) -> &str {
        &self.addr
    }

    /// Sends a single RESP command and parses the server reply.
    pub async fn command(&self, args: &[&str]) -> Result<RespValue, ValkeyError> {
        let stream = tokio::time::timeout(self.timeout, TcpStream::connect(&self.addr))
            .await
            .map_err(|_| ValkeyError::Timeout)??;
        let (read_half, mut write_half) = stream.into_split();

        let encoded = encode_resp_command(args);
        tokio::time::timeout(self.timeout, write_half.write_all(&encoded))
            .await
            .map_err(|_| ValkeyError::Timeout)??;
        write_half.flush().await?;

        let mut reader = BufReader::new(read_half);
        tokio::time::timeout(self.timeout, read_resp_value(&mut reader))
            .await
            .map_err(|_| ValkeyError::Timeout)?
    }

    /// Verifies live Valkey 9 connectivity (`PING` -> `PONG`).
    pub async fn ping(&self) -> Result<String, ValkeyError> {
        match self.command(&["PING"]).await? {
            RespValue::Simple(s) => Ok(s),
            other => Err(ValkeyError::Protocol(format!("unexpected PING: {other:?}"))),
        }
    }

    /// Stores a grant JSON payload in `nero:grants` with Valkey 9 per-field TTL (`HEXPIRE`).
    pub async fn cache_grant_hexpire(
        &self,
        grant_id: &str,
        payload_json: &str,
        ttl_secs: u64,
    ) -> Result<(), ValkeyError> {
        let _ = self
            .command(&["HSET", "nero:grants", grant_id, payload_json])
            .await?;
        let ttl_str = ttl_secs.max(1).to_string();
        let _ = self
            .command(&["HEXPIRE", "nero:grants", &ttl_str, "FIELDS", "1", grant_id])
            .await?;
        Ok(())
    }

    /// Immediately evicts a revoked grant from `nero:grants`.
    pub async fn revoke_grant_hdel(&self, grant_id: &str) -> Result<(), ValkeyError> {
        let _ = self.command(&["HDEL", "nero:grants", grant_id]).await?;
        Ok(())
    }

    /// Records a distributed idempotency key with `SET ... NX EX`; returns `true` if newly inserted.
    pub async fn set_idempotency_nx(
        &self,
        key: &str,
        value: &str,
        ttl_secs: u64,
    ) -> Result<bool, ValkeyError> {
        let namespaced = format!("nero:idem:{key}");
        let ttl_str = ttl_secs.max(1).to_string();
        let reply = self
            .command(&["SET", &namespaced, value, "NX", "EX", &ttl_str])
            .await?;
        Ok(matches!(reply, RespValue::Simple(ref s) if s == "OK"))
    }

    /// Reads a cached idempotency record JSON string from Valkey 9 (`GET nero:idem:<key>`).
    pub async fn get_idempotency(&self, key: &str) -> Result<Option<String>, ValkeyError> {
        let namespaced = format!("nero:idem:{key}");
        match self.command(&["GET", &namespaced]).await? {
            RespValue::Bulk(val) => Ok(val),
            other => Err(ValkeyError::Protocol(format!("unexpected GET: {other:?}"))),
        }
    }

    /// Persists a committed idempotency response JSON string in Valkey 9 with TTL (`SET ... EX`).
    pub async fn set_idempotency_ex(
        &self,
        key: &str,
        value: &str,
        ttl_secs: u64,
    ) -> Result<(), ValkeyError> {
        let namespaced = format!("nero:idem:{key}");
        let ttl_str = ttl_secs.max(1).to_string();
        let _ = self
            .command(&["SET", &namespaced, value, "EX", &ttl_str])
            .await?;
        Ok(())
    }

    /// Publishes an event entry to a Valkey Stream (`XADD <stream> * k v ...`).
    pub async fn publish_stream_event(
        &self,
        stream: &str,
        fields: &[(&str, &str)],
    ) -> Result<String, ValkeyError> {
        let mut args: Vec<&str> = Vec::with_capacity(3 + fields.len() * 2);
        args.push("XADD");
        args.push(stream);
        args.push("*");
        for (k, v) in fields {
            args.push(k);
            args.push(v);
        }
        match self.command(&args).await? {
            RespValue::Bulk(Some(id)) => Ok(id),
            RespValue::Simple(id) => Ok(id),
            other => Err(ValkeyError::Protocol(format!("unexpected XADD: {other:?}"))),
        }
    }
}

/// Encodes a RESP multibulk array command (`*N\r\n$len\r\narg\r\n...`).
#[must_use]
pub fn encode_resp_command(args: &[&str]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(format!("*{}\r\n", args.len()).as_bytes());
    for arg in args {
        out.extend_from_slice(format!("${}\r\n", arg.len()).as_bytes());
        out.extend_from_slice(arg.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out
}

async fn read_line<R: AsyncBufReadExt + Unpin>(reader: &mut R) -> Result<String, ValkeyError> {
    let mut line = String::new();
    let n = reader.read_line(&mut line).await?;
    if n == 0 {
        return Err(ValkeyError::Protocol("unexpected EOF".to_string()));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn read_resp_value<'a, R: AsyncBufReadExt + AsyncReadExt + Unpin + Send>(
    reader: &'a mut R,
) -> Pin<Box<dyn Future<Output = Result<RespValue, ValkeyError>> + Send + 'a>> {
    Box::pin(async move {
        let header = read_line(reader).await?;
        let mut chars = header.chars();
        let prefix = chars
            .next()
            .ok_or_else(|| ValkeyError::Protocol("empty header".to_string()))?;
        let rest = chars.as_str();

        match prefix {
            '+' => Ok(RespValue::Simple(rest.to_string())),
            '-' => Err(ValkeyError::Server(rest.to_string())),
            ':' => {
                let n = rest
                    .parse::<i64>()
                    .map_err(|e| ValkeyError::Protocol(e.to_string()))?;
                Ok(RespValue::Integer(n))
            }
            '$' => {
                let len = rest
                    .parse::<isize>()
                    .map_err(|e| ValkeyError::Protocol(e.to_string()))?;
                if len < 0 {
                    return Ok(RespValue::Bulk(None));
                }
                let mut buf = vec![0u8; len as usize];
                reader.read_exact(&mut buf).await?;
                let mut crlf = [0u8; 2];
                reader.read_exact(&mut crlf).await?;
                let text =
                    String::from_utf8(buf).map_err(|e| ValkeyError::Protocol(e.to_string()))?;
                Ok(RespValue::Bulk(Some(text)))
            }
            '*' => {
                let count = rest
                    .parse::<isize>()
                    .map_err(|e| ValkeyError::Protocol(e.to_string()))?;
                if count <= 0 {
                    return Ok(RespValue::Array(Vec::new()));
                }
                let mut items = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    items.push(read_resp_value(reader).await?);
                }
                Ok(RespValue::Array(items))
            }
            _ => Err(ValkeyError::Protocol(format!(
                "unsupported RESP prefix '{prefix}'"
            ))),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valkey9_hexpire_command_accurately() {
        let bytes = encode_resp_command(&["HEXPIRE", "nero:grants", "120", "FIELDS", "1", "g1"]);
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(text.starts_with("*6\r\n$7\r\nHEXPIRE\r\n"));
        assert!(text.ends_with("$2\r\ng1\r\n"));
    }

    #[test]
    fn normalizes_valkey_uri_format() {
        let c = ValkeyClient::new("valkey://127.0.0.1:6379/0");
        assert_eq!(c.addr(), "127.0.0.1:6379");
    }
}
