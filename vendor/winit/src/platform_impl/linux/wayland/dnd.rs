//! Wayland drag-and-drop file receiver (including Flatpak FileTransfer portal MIME).

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

use sctk::data_device_manager::data_device::{DataDeviceData, DataDeviceHandler};
use sctk::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use sctk::data_device_manager::data_source::DataSourceHandler;
use sctk::data_device_manager::WritePipe;
use sctk::reexports::calloop;
use sctk::reexports::client::protocol::wl_data_device::WlDataDevice;
use sctk::reexports::client::protocol::wl_data_device_manager::DndAction;
use sctk::reexports::client::protocol::wl_data_source::WlDataSource;
use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::{Connection, Proxy, QueueHandle};

use crate::event::WindowEvent;
use crate::platform_impl::wayland::state::WinitState;
use crate::platform_impl::wayland::WindowId;

const MIME_PORTAL_FILE_TRANSFER: &str = "application/vnd.portal.filetransfer";
const MIME_URI_LIST: &str = "text/uri-list";
const PORTAL_FILE_TRANSFER_PREFIX: &str = "portal-filetransfer:";
const MAX_DND_PAYLOAD_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ActiveDnd {
    pub window_id: WindowId,
    pub mime: String,
    pub serial: u32,
}

fn running_in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

pub(crate) fn select_dnd_mime(mimes: &[String], in_flatpak: bool) -> Option<&'static str> {
    let has_portal = mimes.iter().any(|mime| mime == MIME_PORTAL_FILE_TRANSFER);
    let has_uri_list = mimes.iter().any(|mime| mime == MIME_URI_LIST);
    if in_flatpak {
        if has_portal {
            Some(MIME_PORTAL_FILE_TRANSFER)
        } else if has_uri_list {
            Some(MIME_URI_LIST)
        } else {
            None
        }
    } else if has_uri_list {
        Some(MIME_URI_LIST)
    } else if has_portal {
        Some(MIME_PORTAL_FILE_TRANSFER)
    } else {
        None
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                decoded.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    decoded
}

pub(crate) fn parse_uri_list(payload: &[u8]) -> Vec<PathBuf> {
    let text = String::from_utf8_lossy(payload);
    let mut paths = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let path_part = if let Some(rest) = trimmed.strip_prefix("file://localhost/") {
            format!("/{rest}")
        } else if let Some(rest) = trimmed.strip_prefix("file:///") {
            format!("/{rest}")
        } else {
            continue;
        };
        let raw_bytes = percent_decode(&path_part);
        if raw_bytes.is_empty() || raw_bytes.contains(&0) {
            continue;
        }
        paths.push(PathBuf::from(OsString::from_vec(raw_bytes)));
    }
    paths
}

pub(crate) fn parse_portal_transfer_payload(payload: &[u8]) -> Option<PathBuf> {
    let text = std::str::from_utf8(payload).ok()?;
    let key = text.trim_matches(|ch: char| ch == '\0' || ch.is_whitespace());
    if key.is_empty() {
        None
    } else {
        Some(PathBuf::from(format!("{PORTAL_FILE_TRANSFER_PREFIX}{key}")))
    }
}

fn set_nonblocking(fd: std::os::unix::io::RawFd) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

fn finish_and_destroy_offer(offer: &DragOffer, conn: &Connection, can_finish: bool) {
    if can_finish {
        offer.finish();
    }
    offer.destroy();
    let _ = conn.flush();
}

impl DataDeviceHandler for WinitState {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        data_device: &WlDataDevice,
        _x: f64,
        _y: f64,
        wl_surface: &WlSurface,
    ) {
        let window_id = super::make_wid(wl_surface);
        if !self.windows.borrow().contains_key(&window_id) {
            self.active_dnd = None;
            return;
        }
        let Some(data) = data_device.data::<DataDeviceData>() else {
            self.active_dnd = None;
            return;
        };
        let Some(offer) = data.drag_offer() else {
            self.active_dnd = None;
            return;
        };
        let in_flatpak = running_in_flatpak();
        let selected_mime = offer.with_mime_types(|mimes| select_dnd_mime(mimes, in_flatpak));
        if let Some(mime) = selected_mime {
            offer.set_actions(DndAction::Copy, DndAction::Copy);
            offer.accept_mime_type(offer.serial, Some(mime.to_owned()));
            self.active_dnd =
                Some(ActiveDnd { window_id, mime: mime.to_owned(), serial: offer.serial });
            self.events_sink.push_window_event(WindowEvent::HoveredFile(PathBuf::new()), window_id);
            self.dispatched_events = true;
        } else {
            offer.set_actions(DndAction::None, DndAction::None);
            offer.accept_mime_type(offer.serial, None);
            self.active_dnd = None;
        }
    }

    fn leave(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _data_device: &WlDataDevice) {
        if let Some(active) = self.active_dnd.take() {
            self.events_sink
                .push_window_event(WindowEvent::HoveredFileCancelled, active.window_id);
            self.dispatched_events = true;
        }
    }

    fn motion(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        data_device: &WlDataDevice,
        _x: f64,
        _y: f64,
    ) {
        let Some(active) = self.active_dnd.as_ref() else {
            return;
        };
        let Some(offer) = data_device.data::<DataDeviceData>().and_then(DataDeviceData::drag_offer)
        else {
            return;
        };
        offer.set_actions(DndAction::Copy, DndAction::Copy);
        offer.accept_mime_type(active.serial, Some(active.mime.clone()));
    }

    fn selection(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _data_device: &WlDataDevice,
    ) {
    }

    fn drop_performed(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        data_device: &WlDataDevice,
    ) {
        let Some(active) = self.active_dnd.take() else {
            return;
        };
        let Some(offer) = data_device.data::<DataDeviceData>().and_then(DataDeviceData::drag_offer)
        else {
            self.events_sink
                .push_window_event(WindowEvent::HoveredFileCancelled, active.window_id);
            self.dispatched_events = true;
            return;
        };

        let can_finish = matches!(offer.selected_action, DndAction::Copy | DndAction::Move);
        let read_pipe = match offer.receive(active.mime.clone()) {
            Ok(pipe) => pipe,
            Err(_) => {
                finish_and_destroy_offer(&offer, conn, false);
                self.events_sink
                    .push_window_event(WindowEvent::HoveredFileCancelled, active.window_id);
                self.dispatched_events = true;
                return;
            },
        };

        // Flush immediately so the compositor forwards wl_data_source.send to
        // the drag source before we wait for pipe readability.
        let _ = conn.flush();
        set_nonblocking(read_pipe.as_raw_fd());

        let conn = conn.clone();
        let window_id = active.window_id;
        let mime = active.mime;
        let mut buffer = Vec::new();
        let mut finished = false;

        let insert_result = self.loop_handle.insert_source(read_pipe, move |_, file, state| {
            if finished {
                return calloop::PostAction::Remove;
            }
            let mut chunk = [0_u8; 8192];
            loop {
                match (&**file).read(&mut chunk) {
                    Ok(0) => {
                        finished = true;
                        let paths = if mime == MIME_PORTAL_FILE_TRANSFER {
                            parse_portal_transfer_payload(&buffer).into_iter().collect()
                        } else {
                            parse_uri_list(&buffer)
                        };
                        finish_and_destroy_offer(&offer, &conn, can_finish && !paths.is_empty());
                        if paths.is_empty() {
                            state.events_sink.push_window_event(
                                WindowEvent::HoveredFileCancelled,
                                window_id,
                            );
                        } else {
                            for path in paths {
                                state
                                    .events_sink
                                    .push_window_event(WindowEvent::DroppedFile(path), window_id);
                            }
                        }
                        state.dispatched_events = true;
                        return calloop::PostAction::Remove;
                    },
                    Ok(read) => {
                        let remaining = MAX_DND_PAYLOAD_BYTES.saturating_sub(buffer.len());
                        if remaining == 0 {
                            finished = true;
                            finish_and_destroy_offer(&offer, &conn, false);
                            state.events_sink.push_window_event(
                                WindowEvent::HoveredFileCancelled,
                                window_id,
                            );
                            state.dispatched_events = true;
                            return calloop::PostAction::Remove;
                        }
                        buffer.extend_from_slice(&chunk[..read.min(remaining)]);
                    },
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        return calloop::PostAction::Continue;
                    },
                    Err(_) => {
                        finished = true;
                        finish_and_destroy_offer(&offer, &conn, false);
                        state
                            .events_sink
                            .push_window_event(WindowEvent::HoveredFileCancelled, window_id);
                        state.dispatched_events = true;
                        return calloop::PostAction::Remove;
                    },
                }
            }
        });

        if insert_result.is_err() {
            self.events_sink
                .push_window_event(WindowEvent::HoveredFileCancelled, window_id);
            self.dispatched_events = true;
        }
    }
}

impl DataOfferHandler for WinitState {
    fn source_actions(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        offer: &mut DragOffer,
        actions: DndAction,
    ) {
        if self.active_dnd.is_some() && actions.contains(DndAction::Copy) {
            offer.set_actions(DndAction::Copy, DndAction::Copy);
        }
    }

    fn selected_action(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _offer: &mut DragOffer,
        _actions: DndAction,
    ) {
    }
}

impl DataSourceHandler for WinitState {
    fn accept_mime(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _source: &WlDataSource,
        _mime: Option<String>,
    ) {
    }

    fn send_request(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _source: &WlDataSource,
        _mime: String,
        _fd: WritePipe,
    ) {
    }

    fn cancelled(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        source: &WlDataSource,
    ) {
        source.destroy();
    }

    fn dnd_dropped(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _source: &WlDataSource,
    ) {
    }

    fn dnd_finished(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        source: &WlDataSource,
    ) {
        source.destroy();
    }

    fn action(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _source: &WlDataSource,
        _action: DndAction,
    ) {
    }
}

sctk::delegate_data_device!(WinitState);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_percent_encoded_file_uris() {
        let payload = b"# comment\r\nfile:///home/user/Relat%C3%B3rio%20Final.pdf\r\nfile://localhost/tmp/planilha.xlsx\r\nhttps://example.com/ignored\r\n";
        let paths = parse_uri_list(payload);
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/home/user/Relatório Final.pdf"),
                PathBuf::from("/tmp/planilha.xlsx"),
            ]
        );
    }

    #[test]
    fn prefers_portal_mime_in_flatpak_and_uri_list_outside() {
        let mimes = vec![
            "text/uri-list".to_owned(),
            "application/vnd.portal.filetransfer".to_owned(),
        ];
        assert_eq!(select_dnd_mime(&mimes, true), Some("application/vnd.portal.filetransfer"));
        assert_eq!(select_dnd_mime(&mimes, false), Some("text/uri-list"));
    }

    #[test]
    fn parses_portal_transfer_key_payload() {
        assert_eq!(
            parse_portal_transfer_payload(b"4294967295\0"),
            Some(PathBuf::from("portal-filetransfer:4294967295"))
        );
        assert_eq!(parse_portal_transfer_payload(b"   \0"), None);
    }
}
