//! Messages exchanged between the core process and its clients (the CLI
//! and the settings app) over a local named pipe.
//!
//! Framing is one JSON object per line. Each connection carries one
//! request and one response, which keeps the server trivial.

use serde::{Deserialize, Serialize};
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

/// Pipe name on Windows. Clients open it as a file.
pub const PIPE_NAME: &str = r"\\.\pipe\animashun";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum Request {
    /// Set a wallpaper on one monitor, or every monitor if `monitor` is `None`.
    Set {
        path: PathBuf,
        monitor: Option<String>,
    },
    /// Pause everything until `Resume`.
    Pause,
    Resume,
    /// Reload the config file from disk.
    Reload,
    Status,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorStatus {
    pub id: String,
    pub wallpaper: Option<PathBuf>,
    /// For example `play@30`, `pause` or `deep-sleep`.
    pub playback: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum Response {
    Ok,
    Status { monitors: Vec<MonitorStatus> },
    Error { message: String },
}

/// Largest message accepted, to bound memory on a bad client.
pub const MAX_MESSAGE_BYTES: u64 = 64 * 1024;

pub fn write_message<T: Serialize, W: Write>(w: &mut W, msg: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)?;
    w.flush()
}

pub fn read_message<T: for<'de> Deserialize<'de>, R: BufRead>(r: &mut R) -> std::io::Result<T> {
    let mut line = String::new();
    let n = r.by_ref().take(MAX_MESSAGE_BYTES).read_line(&mut line)?;
    if n == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    serde_json::from_str(line.trim_end()).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Send one request to the running core and wait for its answer.
/// Retries briefly if the pipe is busy with another client.
pub fn request(req: &Request) -> std::io::Result<Response> {
    let mut last = None;
    for _ in 0..20 {
        match std::fs::OpenOptions::new().read(true).write(true).open(PIPE_NAME) {
            Ok(mut pipe) => {
                write_message(&mut pipe, req)?;
                return read_message(&mut std::io::BufReader::new(pipe));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e),
            Err(e) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::ErrorKind::NotFound.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn request_round_trip() {
        let req = Request::Set { path: "C:/w/rain.mp4".into(), monitor: Some("DISPLAY1".into()) };
        let mut buf = Vec::new();
        write_message(&mut buf, &req).unwrap();
        assert!(buf.ends_with(b"\n"));
        let back: Request = read_message(&mut Cursor::new(buf)).unwrap();
        assert_eq!(back, req);
    }

    #[test]
    fn wire_format_is_stable() {
        let mut buf = Vec::new();
        write_message(&mut buf, &Request::Pause).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap(), "{\"cmd\":\"pause\"}\n");
    }

    #[test]
    fn rejects_garbage() {
        let r: std::io::Result<Request> = read_message(&mut Cursor::new(b"nope\n".to_vec()));
        assert!(r.is_err());
    }
}
