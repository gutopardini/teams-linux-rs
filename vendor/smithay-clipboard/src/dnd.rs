//! Wayland drag-and-drop file receiver hosted on smithay-clipboard's active `wl_data_device`.
//!
//! GNOME Mutter delivers `wl_data_device` events only to the client's most recently
//! bound `wl_data_device`, which in Iced/winit apps is the one created by
//! `smithay-clipboard`. Handling DnD offers here preserves clipboard copy/paste while
//! delivering live logical coordinates and dropped file paths (including Flatpak
//! `application/vnd.portal.filetransfer` and host `text/uri-list`).

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use sctk::data_device_manager::data_device::DataDeviceData;
use sctk::data_device_manager::data_offer::DragOffer;
use sctk::reexports::client::protocol::wl_data_device::WlDataDevice;
use sctk::reexports::client::protocol::wl_data_device_manager::DndAction;
use sctk::reexports::client::{Connection, Proxy};

const MIME_PORTAL_FILE_TRANSFER: &str = "application/vnd.portal.filetransfer";
const MIME_URI_LIST: &str = "text/uri-list";
const MIME_GNOME_COPIED_FILES: &str = "x-special/gnome-copied-files";
const PORTAL_FILE_TRANSFER_PREFIX: &str = "portal-filetransfer:";
const MAX_DND_PAYLOAD_BYTES: usize = 1024 * 1024;

/// Drag-and-drop file event emitted in surface-local logical coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum DndEvent {
    /// A file drag entered or moved over the window at logical `(x, y)`.
    Hover { x: f32, y: f32 },
    /// The file drag left the window or was cancelled.
    Leave,
    /// One or more files (or a `portal-filetransfer:<key>` token) were dropped at `(x, y)`.
    Drop { x: f32, y: f32, paths: Vec<PathBuf> },
}

type DndHandler = Arc<dyn Fn(DndEvent) + Send + Sync>;

fn handler_slot() -> &'static Mutex<Option<DndHandler>> {
    static HANDLER: OnceLock<Mutex<Option<DndHandler>>> = OnceLock::new();
    HANDLER.get_or_init(|| Mutex::new(None))
}

/// Register a callback that receives Wayland file drag-and-drop events.
pub fn set_dnd_handler<F>(handler: F)
where
    F: Fn(DndEvent) + Send + Sync + 'static,
{
    if let Ok(mut slot) = handler_slot().lock() {
        *slot = Some(Arc::new(handler));
    }
}

fn emit(event: DndEvent) {
    let handler = handler_slot().lock().ok().and_then(|slot| slot.clone());
    if let Some(handler) = handler {
        handler(event);
    }
}

#[derive(Debug, Clone)]
pub struct ActiveDnd {
    pub mime: String,
    pub serial: u32,
    pub x: f32,
    pub y: f32,
}

fn running_in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

pub(crate) fn select_dnd_mime(mimes: &[String], in_flatpak: bool) -> Option<&'static str> {
    let has_portal = mimes.iter().any(|mime| mime == MIME_PORTAL_FILE_TRANSFER);
    let has_uri_list = mimes.iter().any(|mime| mime == MIME_URI_LIST);
    let has_gnome = mimes.iter().any(|mime| mime == MIME_GNOME_COPIED_FILES);
    if in_flatpak {
        if has_portal {
            Some(MIME_PORTAL_FILE_TRANSFER)
        } else if has_uri_list {
            Some(MIME_URI_LIST)
        } else if has_gnome {
            Some(MIME_GNOME_COPIED_FILES)
        } else {
            None
        }
    } else if has_uri_list {
        Some(MIME_URI_LIST)
    } else if has_portal {
        Some(MIME_PORTAL_FILE_TRANSFER)
    } else if has_gnome {
        Some(MIME_GNOME_COPIED_FILES)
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
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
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

fn choose_actions(source: DndAction) -> (DndAction, DndAction) {
    let allowed = DndAction::Copy | DndAction::Move;
    let supported = if source.is_empty() { allowed } else { source & allowed };
    if supported.contains(DndAction::Copy) {
        (supported, DndAction::Copy)
    } else if supported.contains(DndAction::Move) {
        (supported, DndAction::Move)
    } else {
        (allowed, DndAction::Copy)
    }
}

pub(crate) fn handle_enter(
    active: &mut Option<ActiveDnd>,
    conn: &Connection,
    data_device: &WlDataDevice,
    x: f64,
    y: f64,
) {
    let Some(offer) = data_device.data::<DataDeviceData>().and_then(DataDeviceData::drag_offer)
    else {
        *active = None;
        return;
    };
    let in_flatpak = running_in_flatpak();
    let selected_mime = offer.with_mime_types(|mimes| select_dnd_mime(mimes, in_flatpak));
    if let Some(mime) = selected_mime {
        let (supported, preferred) = choose_actions(offer.source_actions);
        offer.set_actions(supported, preferred);
        offer.accept_mime_type(offer.serial, Some(mime.to_owned()));
        let _ = conn.flush();
        *active = Some(ActiveDnd {
            mime: mime.to_owned(),
            serial: offer.serial,
            x: x as f32,
            y: y as f32,
        });
        emit(DndEvent::Hover { x: x as f32, y: y as f32 });
    } else {
        offer.set_actions(DndAction::None, DndAction::None);
        offer.accept_mime_type(offer.serial, None);
        let _ = conn.flush();
        *active = None;
    }
}

pub(crate) fn handle_motion(
    active: &mut Option<ActiveDnd>,
    conn: &Connection,
    data_device: &WlDataDevice,
    x: f64,
    y: f64,
) {
    let Some(current) = active.as_mut() else {
        return;
    };
    let Some(offer) = data_device.data::<DataDeviceData>().and_then(DataDeviceData::drag_offer)
    else {
        return;
    };
    current.x = x as f32;
    current.y = y as f32;
    let (supported, preferred) = choose_actions(offer.source_actions);
    offer.set_actions(supported, preferred);
    offer.accept_mime_type(current.serial, Some(current.mime.clone()));
    let _ = conn.flush();
    emit(DndEvent::Hover { x: current.x, y: current.y });
}

pub(crate) fn handle_leave(active: &mut Option<ActiveDnd>) {
    if active.take().is_some() {
        emit(DndEvent::Leave);
    }
}

pub(crate) fn handle_source_actions(
    active: &Option<ActiveDnd>,
    conn: &Connection,
    offer: &DragOffer,
    actions: DndAction,
) {
    if active.is_some() {
        let (supported, preferred) = choose_actions(actions);
        offer.set_actions(supported, preferred);
        let _ = conn.flush();
    }
}

pub(crate) fn handle_drop(
    active: &mut Option<ActiveDnd>,
    conn: &Connection,
    data_device: &WlDataDevice,
) {
    let Some(current) = active.take() else {
        return;
    };
    let Some(offer) = data_device.data::<DataDeviceData>().and_then(DataDeviceData::drag_offer)
    else {
        emit(DndEvent::Leave);
        return;
    };

    let can_finish = matches!(offer.selected_action, DndAction::Copy | DndAction::Move);
    let mut pipe = match offer.receive(current.mime.clone()) {
        Ok(pipe) => pipe,
        Err(_) => {
            offer.destroy();
            let _ = conn.flush();
            emit(DndEvent::Leave);
            return;
        },
    };
    let _ = conn.flush();

    let conn = conn.clone();
    let mime = current.mime;
    let x = current.x;
    let y = current.y;
    let _ = std::thread::Builder::new().name("smithay-dnd-read".into()).spawn(move || {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 8192];
        let mut ok = true;
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    let remaining = MAX_DND_PAYLOAD_BYTES.saturating_sub(buffer.len());
                    if remaining == 0 {
                        ok = false;
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..read.min(remaining)]);
                },
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    ok = false;
                    break;
                },
            }
        }
        let paths = if !ok {
            Vec::new()
        } else if mime == MIME_PORTAL_FILE_TRANSFER {
            parse_portal_transfer_payload(&buffer).into_iter().collect()
        } else {
            parse_uri_list(&buffer)
        };
        if can_finish && !paths.is_empty() {
            offer.finish();
        }
        offer.destroy();
        let _ = conn.flush();
        if paths.is_empty() {
            emit(DndEvent::Leave);
        } else {
            emit(DndEvent::Drop { x, y, paths });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_percent_encoded_and_gnome_file_uris() {
        let payload = b"copy\n# comment\r\nfile:///home/user/Relat%C3%B3rio%20Final.pdf\r\nfile://localhost/tmp/planilha.xlsx\r\nhttps://example.com/ignored\r\n";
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
