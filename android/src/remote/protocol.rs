//! Wire format for the SupBoost Remote Protocol v1.
//!
//! Every message is a 4-byte big-endian length followed by a UTF-8 JSON
//! document. Requests carry an `id`, a `method` and optional `params`;
//! responses echo the `id` and set `ok` plus either `result` or `error`.
//!
//! See `docs/remote-protocol.md` for the method list and security model.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Hard ceiling for a single frame. Settings snapshots are the largest normal
/// payload; anything above this is treated as a broken or hostile peer.
pub const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct ClientFrame {
    #[serde(default)]
    pub id: Value,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize)]
pub struct ServerFrame {
    pub id: Value,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

impl ErrorBody {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl ServerFrame {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            id,
            kind: "response",
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, error: ErrorBody) -> Self {
        Self {
            id,
            kind: "response",
            ok: false,
            result: None,
            error: Some(error),
        }
    }
}

/// Reads one length-prefixed JSON frame. `Ok(None)` means the peer closed the
/// connection cleanly between frames.
pub async fn read_frame<R>(reader: &mut R) -> Result<Option<Value>, String>
where
    R: AsyncRead + Unpin,
{
    let mut len = [0_u8; 4];
    if let Err(error) = reader.read_exact(&mut len).await {
        if error.kind() == std::io::ErrorKind::UnexpectedEof {
            return Ok(None);
        }
        return Err(format!("read length: {error}"));
    }
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 {
        return Err("empty frame".to_string());
    }
    if len > MAX_FRAME {
        return Err(format!("frame too large ({len} bytes)"));
    }
    let mut body = vec![0_u8; len];
    reader
        .read_exact(&mut body)
        .await
        .map_err(|error| format!("read body: {error}"))?;
    let value = serde_json::from_slice(&body).map_err(|error| format!("json: {error}"))?;
    Ok(Some(value))
}

/// Writes one length-prefixed JSON frame.
pub async fn write_frame<W>(writer: &mut W, value: &Value) -> Result<(), String>
where
    W: AsyncWrite + Unpin,
{
    let body = serde_json::to_vec(value).map_err(|error| format!("encode: {error}"))?;
    if body.len() > MAX_FRAME {
        return Err(format!("response too large ({} bytes)", body.len()));
    }
    writer
        .write_all(&(body.len() as u32).to_be_bytes())
        .await
        .map_err(|error| format!("write length: {error}"))?;
    writer
        .write_all(&body)
        .await
        .map_err(|error| format!("write body: {error}"))?;
    writer
        .flush()
        .await
        .map_err(|error| format!("flush: {error}"))?;
    Ok(())
}
