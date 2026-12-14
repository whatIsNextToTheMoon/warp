//! Opt-in, same-user access to local CLI panes. SSH supplies the login and terminal only.
mod client;
mod keys;
mod screen;
mod server;

use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, ensure};
use bincode::Options as _;
use nix::unistd::geteuid;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub(crate) use client::run;
pub(crate) use server::Server;

const MAX_REQUEST: usize = 128 * 1024;
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    fn viewport(cols: u16, rows: u16) -> Result<Self> {
        ensure!(cols >= 12 && rows >= 5, "终端过小，至少需要 12 列、5 行");
        Ok(Self {
            cols: cols.min(320),
            rows: (rows - 1).min(150),
        })
    }

    fn valid(self) -> bool {
        (12..=320).contains(&self.cols) && (4..=150).contains(&self.rows)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Session {
    id: u64,
    location: String,
    agent: String,
    status: String,
    title: String,
    directory: String,
}

#[derive(Debug, Serialize, Deserialize)]
enum Request {
    List,
    Open,
    KeepAlive,
    Select(Option<u64>),
    Sync { id: u64, size: Size, input: Vec<u8> },
    Close,
}

#[derive(Debug, Serialize, Deserialize)]
enum Reply {
    Sessions(Vec<Session>),
    Frame(screen::Frame),
    Ready,
    Busy,
    Gone,
}

fn encode<T: Serialize>(value: &T, limit: usize) -> Result<Vec<u8>> {
    let data = bincode::options()
        .with_limit(limit as u64)
        .serialize(value)?;
    let mut packet = Vec::with_capacity(4 + data.len());
    packet.extend_from_slice(&(data.len() as u32).to_be_bytes());
    packet.extend_from_slice(&data);
    Ok(packet)
}

fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    Ok(bincode::options()
        .with_limit(data.len() as u64)
        .deserialize(data)?)
}

fn socket_path(create: bool) -> Result<PathBuf> {
    let uid = geteuid().as_raw();
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
    let dir = if runtime.is_absolute() && runtime.is_dir() {
        runtime.join("warp-oss-attach")
    } else {
        PathBuf::from(format!("/tmp/warp-oss-attach-{uid}"))
    };
    if create {
        match DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
    }
    let meta = fs::symlink_metadata(&dir)?;
    ensure!(
        meta.is_dir() && meta.uid() == uid && meta.mode() & 0o077 == 0,
        "Warp 接入目录必须由当前用户独占"
    );
    Ok(dir.join("v1.sock"))
}

fn label(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(256).collect()
}

fn paste_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .collect()
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
