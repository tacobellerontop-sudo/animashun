//! Named-pipe server for the CLI and the settings app.
//!
//! A dedicated thread blocks in `ConnectNamedPipe`. Each request is
//! handed to the UI thread (which owns all state) and the thread waits
//! for its answer, so no state is shared across threads.

use crate::log;
use animashun_core::ipc::{PIPE_NAME, Request, Response, read_message, write_message};
use animashun_platform_win::{SendHwnd, wide};
use std::fs::File;
use std::io::BufReader;
use std::os::windows::io::FromRawHandle;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::PCWSTR;

/// Posted to the core window when a request is waiting.
pub const WM_IPC_REQUEST: u32 = WM_APP + 2;

pub type Envelope = (Request, Sender<Response>);

pub fn spawn(to_ui: Sender<Envelope>, ui: SendHwnd) {
    std::thread::Builder::new()
        .name("ipc".into())
        .stack_size(128 * 1024)
        .spawn(move || serve_forever(to_ui, ui))
        .expect("spawn ipc thread");
}

fn serve_forever(to_ui: Sender<Envelope>, ui: SendHwnd) {
    let name = wide(PIPE_NAME);
    loop {
        let pipe = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                None,
            )
        };
        if pipe.is_invalid() {
            log!("CreateNamedPipe failed: {:?}", unsafe { GetLastError() });
            std::thread::sleep(Duration::from_secs(5));
            continue;
        }
        let connected =
            unsafe { ConnectNamedPipe(pipe, None) }.is_ok() || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        // From here the File owns the handle and closes it on drop.
        let file = unsafe { File::from_raw_handle(pipe.0) };
        if connected {
            if let Err(e) = handle(&file, &to_ui, ui) {
                log!("ipc client error: {e}");
            }
            let _ = file.sync_all(); // FlushFileBuffers: let the client read the reply.
            unsafe {
                let _ = DisconnectNamedPipe(pipe);
            }
        }
    }
}

fn handle(file: &File, to_ui: &Sender<Envelope>, ui: SendHwnd) -> std::io::Result<()> {
    let request: Request = read_message(&mut BufReader::new(file))?;
    let (tx, rx) = channel();
    let response = if to_ui.send((request, tx)).is_ok() {
        unsafe {
            let _ = PostMessageW(Some(ui.hwnd()), WM_IPC_REQUEST, WPARAM(0), LPARAM(0));
        }
        rx.recv_timeout(Duration::from_secs(10))
            .unwrap_or(Response::Error { message: "core did not answer in time".into() })
    } else {
        Response::Error { message: "core is shutting down".into() }
    };
    let mut w = file;
    write_message(&mut w, &response)
}
