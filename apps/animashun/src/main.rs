//! `animashun`: control the running core from a terminal or a script.
//!
//! ```text
//! animashun set <path> [--monitor <id>]
//! animashun pause | resume | reload | status | quit
//! ```

use animashun_core::ipc::{PIPE_NAME, Request, Response, read_message, write_message};
use std::io::BufReader;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage:
  animashun set <path> [--monitor <id>]   set a wallpaper file or package folder
  animashun pause                         pause on every monitor
  animashun resume                        undo pause
  animashun reload                        re-read the config file
  animashun status                        show what each monitor is doing
  animashun quit                          stop the background process";

fn parse(args: &[String]) -> Result<Request, String> {
    let mut it = args.iter();
    let cmd = it.next().ok_or(USAGE)?;
    let req = match cmd.as_str() {
        "set" => {
            let path = it.next().ok_or("set needs a path")?;
            let path = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
            let monitor = match (it.next().map(String::as_str), it.next()) {
                (Some("--monitor"), Some(id)) => Some(id.clone()),
                (None, None) => None,
                _ => return Err(USAGE.into()),
            };
            Request::Set { path: strip_verbatim(path), monitor }
        }
        "pause" => Request::Pause,
        "resume" => Request::Resume,
        "reload" => Request::Reload,
        "status" => Request::Status,
        "quit" => Request::Quit,
        "-h" | "--help" | "help" => return Err(USAGE.into()),
        other => return Err(format!("unknown command: {other}\n\n{USAGE}")),
    };
    if it.next().is_some() {
        return Err(USAGE.into());
    }
    Ok(req)
}

/// `canonicalize` on Windows returns `\\?\C:\...`; store the plain form.
fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => p,
    }
}

fn send(req: &Request) -> std::io::Result<Response> {
    // The server serves one client at a time; retry briefly if busy.
    let mut last = None;
    for _ in 0..20 {
        match std::fs::OpenOptions::new().read(true).write(true).open(PIPE_NAME) {
            Ok(mut pipe) => {
                write_message(&mut pipe, req)?;
                return read_message(&mut BufReader::new(pipe));
            }
            Err(e) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::ErrorKind::NotFound.into()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let req = match parse(&args) {
        Ok(r) => r,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    match send(&req) {
        Ok(Response::Ok) => ExitCode::SUCCESS,
        Ok(Response::Status { monitors }) => {
            for m in monitors {
                let wp = m.wallpaper.map(|p| p.display().to_string()).unwrap_or_else(|| "(none)".into());
                println!("{:<16} {:<12} {:<20} {}", m.id, m.playback, m.reason, wp);
            }
            ExitCode::SUCCESS
        }
        Ok(Response::Error { message }) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("could not reach animashund ({e}). Is it running?");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn parses_simple_commands() {
        assert_eq!(parse(&args("pause")).unwrap(), Request::Pause);
        assert_eq!(parse(&args("status")).unwrap(), Request::Status);
    }

    #[test]
    fn set_with_monitor() {
        let dir = std::env::temp_dir();
        let a = vec!["set".into(), dir.to_string_lossy().into_owned(), "--monitor".into(), "DISPLAY2".into()];
        match parse(&a).unwrap() {
            Request::Set { monitor, .. } => assert_eq!(monitor.as_deref(), Some("DISPLAY2")),
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn rejects_extra_args() {
        assert!(parse(&args("pause now")).is_err());
        assert!(parse(&args("frobnicate")).is_err());
    }

    #[test]
    fn strips_verbatim_prefix() {
        assert_eq!(strip_verbatim(r"\\?\C:\walls\a.png".into()), PathBuf::from(r"C:\walls\a.png"));
    }
}
