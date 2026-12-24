//! Smithay Clipboard
//!
//! Provides access to the Wayland clipboard for gui applications. The user
//! should have surface around.

#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]
use std::ffi::c_void;
use std::io::{Error, ErrorKind, Result};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use sctk::reexports::calloop::channel::{self, Sender};
use sctk::reexports::client::Connection;
use sctk::reexports::client::backend::Backend;

mod dnd;
mod mime;
mod state;
mod worker;

pub use dnd::{DndEvent, set_dnd_handler};

const CLIPBOARD_REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

struct ActiveClipboard {
    id: u64,
    sender: Sender<worker::Command>,
}

fn active_slot() -> &'static Mutex<Option<ActiveClipboard>> {
    static ACTIVE: OnceLock<Mutex<Option<ActiveClipboard>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(None))
}

fn next_clipboard_id() -> u64 {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

fn active_sender() -> Option<Sender<worker::Command>> {
    active_slot().lock().ok().and_then(|slot| slot.as_ref().map(|entry| entry.sender.clone()))
}

/// Lists the MIME types offered by the active Wayland window's clipboard selection.
///
/// Returns `None` if no `smithay-clipboard` instance is currently running.
pub fn active_clipboard_mimes() -> Option<Result<Vec<String>>> {
    let sender = active_sender()?;
    let (reply_tx, reply_rx) = mpsc::channel();
    if sender.send(worker::Command::ListMimes(reply_tx)).is_err() {
        return Some(Err(Error::other("clipboard is dead.")));
    }
    Some(match reply_rx.recv_timeout(CLIPBOARD_REQUEST_TIMEOUT) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            Err(Error::new(ErrorKind::TimedOut, "clipboard mime query timed out"))
        },
        Err(RecvTimeoutError::Disconnected) => Err(Error::other("clipboard is dead.")),
    })
}

/// Reads raw bytes for `mime` from the active Wayland window's clipboard selection.
///
/// Reads at most `max_bytes + 1` bytes so callers can detect oversized payloads without
/// buffering unbounded data. Returns `None` if no `smithay-clipboard` instance is running.
pub fn read_active_clipboard_mime(mime: &str, max_bytes: usize) -> Option<Result<Vec<u8>>> {
    let sender = active_sender()?;
    let (reply_tx, reply_rx) = mpsc::channel();
    let command = worker::Command::LoadMime {
        mime: mime.to_owned(),
        max_bytes,
        reply_tx,
    };
    if sender.send(command).is_err() {
        return Some(Err(Error::other("clipboard is dead.")));
    }
    Some(match reply_rx.recv_timeout(CLIPBOARD_REQUEST_TIMEOUT) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            Err(Error::new(ErrorKind::TimedOut, "clipboard read timed out"))
        },
        Err(RecvTimeoutError::Disconnected) => Err(Error::other("clipboard is dead.")),
    })
}

/// Access to a Wayland clipboard.
pub struct Clipboard {
    id: u64,
    request_sender: Sender<worker::Command>,
    request_receiver: Receiver<Result<String>>,
    clipboard_thread: Option<std::thread::JoinHandle<()>>,
}

impl Clipboard {
    /// Creates new clipboard which will be running on its own thread with its
    /// own event queue to handle clipboard requests.
    ///
    /// # Safety
    ///
    /// `display` must be a valid `*mut wl_display` pointer, and it must remain
    /// valid for as long as `Clipboard` object is alive.
    pub unsafe fn new(display: *mut c_void) -> Self {
        let backend = unsafe { Backend::from_foreign_display(display.cast()) };
        let connection = Connection::from_backend(backend);

        // Create channel to send data to clipboard thread.
        let (request_sender, rx_chan) = channel::channel();
        // Create channel to get data from the clipboard thread.
        let (clipboard_reply_sender, request_receiver) = mpsc::channel();

        let name = String::from("smithay-clipboard");
        let clipboard_thread = worker::spawn(name, connection, rx_chan, clipboard_reply_sender);
        let id = next_clipboard_id();
        if let Ok(mut slot) = active_slot().lock() {
            *slot = Some(ActiveClipboard { id, sender: request_sender.clone() });
        }

        Self { id, request_receiver, request_sender, clipboard_thread }
    }

    /// Load clipboard data.
    ///
    /// Loads content from a clipboard on a last observed seat.
    pub fn load(&self) -> Result<String> {
        let _ = self.request_sender.send(worker::Command::Load);

        if let Ok(reply) = self.request_receiver.recv() {
            reply
        } else {
            // The clipboard thread is dead, however we shouldn't crash downstream, so
            // propogating an error.
            Err(std::io::Error::other("clipboard is dead."))
        }
    }

    /// Store to a clipboard.
    ///
    /// Stores to a clipboard on a last observed seat.
    pub fn store<T: Into<String>>(&self, text: T) {
        let request = worker::Command::Store(text.into());
        let _ = self.request_sender.send(request);
    }

    /// Load primary clipboard data.
    ///
    /// Loads content from a  primary clipboard on a last observed seat.
    pub fn load_primary(&self) -> Result<String> {
        let _ = self.request_sender.send(worker::Command::LoadPrimary);

        if let Ok(reply) = self.request_receiver.recv() {
            reply
        } else {
            // The clipboard thread is dead, however we shouldn't crash downstream, so
            // propogating an error.
            Err(std::io::Error::other("clipboard is dead."))
        }
    }

    /// Store to a primary clipboard.
    ///
    /// Stores to a primary clipboard on a last observed seat.
    pub fn store_primary<T: Into<String>>(&self, text: T) {
        let request = worker::Command::StorePrimary(text.into());
        let _ = self.request_sender.send(request);
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        if let Ok(mut slot) = active_slot().lock() {
            if slot.as_ref().is_some_and(|entry| entry.id == self.id) {
                *slot = None;
            }
        }
        // Shutdown smithay-clipboard.
        let _ = self.request_sender.send(worker::Command::Exit);
        if let Some(clipboard_thread) = self.clipboard_thread.take() {
            let _ = clipboard_thread.join();
        }
    }
}
