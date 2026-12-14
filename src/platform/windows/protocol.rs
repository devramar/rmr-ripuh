//! The local W3 broker contract. Only typed application operations cross the boundary.
//! No arbitrary execution, shell command, service name or caller-selected host root is accepted.
//! Registration passes an app definition, which is revalidated against fixed paths on the host.
use crate::app::RawAppConfig;
use crate::error::{Result, RipuhError};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub const MAX_FRAME: usize = 32 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub operation: Operation,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Operation {
    Ping,
    Register(Box<RawAppConfig>),
    Remove(String),
    Start(String),
    Stop(String),
    Restart(String),
    Deploy {
        app: String,
        artifact: String,
        checksum: String,
        ticket: uuid::Uuid,
    },
    Rollback {
        app: String,
        release: Option<String>,
    },
    SetVersion {
        app: String,
        release: String,
        restart_now: bool,
    },
    Prune(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u32,
    pub error: Option<String>,
}

impl Request {
    pub fn new(operation: Operation) -> Self {
        Self {
            version: VERSION,
            operation,
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let request: Self = decode(bytes)?;
        if request.version != VERSION {
            return Err(RipuhError::Message(
                "incompatible RIPUH broker protocol version; reinstall matching binaries".into(),
            ));
        }
        Ok(request)
    }
}

impl Response {
    pub fn from_result(result: Result<()>) -> Self {
        Self {
            version: VERSION,
            error: result
                .err()
                .map(|e| e.to_string().chars().take(2048).collect()),
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<()> {
        let response: Self = decode(bytes)?;
        if response.version != VERSION {
            return Err(RipuhError::Message(
                "incompatible RIPUH broker response version".into(),
            ));
        }
        match response.error {
            None => Ok(()),
            Some(error) => Err(RipuhError::Message(format!("Windows broker: {error}"))),
        }
    }
}

pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(value)
        .map_err(|e| RipuhError::Message(format!("broker encode: {e}")))?;
    if bytes.len() >= MAX_FRAME {
        return Err(RipuhError::Message("broker frame exceeds limit".into()));
    }
    bytes.push(b'\n');
    Ok(bytes)
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    if bytes.len() >= MAX_FRAME {
        return Err(RipuhError::Message("broker frame exceeds limit".into()));
    }
    serde_json::from_slice(bytes)
        .map_err(|e| RipuhError::Message(format!("invalid broker frame: {e}")))
}
