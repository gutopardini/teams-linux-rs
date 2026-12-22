//! Native GStreamer 1.0 video player for chat video attachments.
//!
//! Dynamically loads `libgstreamer-1.0.so.0`, `libgstapp-1.0.so.0`,
//! `libgobject-2.0.so.0`, and `libglib-2.0.so.0` (bundled in `org.gnome.Platform//50`
//! and standard Linux desktop installations) with zero compile-time C-crate
//! dependencies. Uses `playbin` with native PipeWire/PulseAudio output for A/V
//! sync and an RGBA `appsink` feeding GPU-rendered `iced::widget::image::Handle`
//! frames.

use crate::images::LoadedImage;
use iced::widget::image::Handle;
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

const GST_STATE_NULL: c_int = 1;
const GST_STATE_PAUSED: c_int = 3;
const GST_STATE_PLAYING: c_int = 4;
const GST_FORMAT_TIME: c_int = 3;
const GST_SEEK_FLAG_FLUSH: c_int = 1 << 0;
const GST_SEEK_FLAG_KEY_UNIT: c_int = 1 << 2;
const GST_MAP_READ: c_int = 1 << 0;
const GST_MESSAGE_EOS: c_uint = 1 << 0;
const GST_MESSAGE_ERROR: c_uint = 1 << 1;

pub fn is_video_file(name: &str) -> bool {
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mp4" | "webm" | "mov" | "m4v" | "mkv" | "avi" | "ogv"
    )
}

pub fn video_cache_key(file: &ost::api::ChatFileRef) -> String {
    file.share_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(file.object_url.trim())
        .to_owned()
}

pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".into();
    }
    let total = secs.floor() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn file_path_to_uri(path: &Path) -> Result<String, String> {
    let url = url::Url::from_file_path(path)
        .map_err(|()| "Caminho inválido para o vídeo.".to_owned())?;
    Ok(url.into())
}

#[derive(Clone, Default)]
pub struct VideoFrameSnapshot {
    pub frame: Option<Handle>,
    pub width: u32,
    pub height: u32,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub playing: bool,
    pub ended: bool,
    pub muted: bool,
    pub volume: f64,
    pub error: Option<String>,
    pub first_frame_thumbnail: Option<LoadedImage>,
}

enum PlayerCommand {
    Play,
    Pause,
    TogglePlayPause,
    Seek(f64),
    SetMuted(bool),
    SetVolume(f64),
    Stop,
}

#[derive(Default)]
struct PlayerShared {
    frame: Option<Handle>,
    width: u32,
    height: u32,
    position_secs: f64,
    duration_secs: f64,
    playing: bool,
    ended: bool,
    muted: bool,
    volume: f64,
    error: Option<String>,
    first_frame_thumbnail: Option<LoadedImage>,
    thumbnail_taken: bool,
}

pub struct VideoPlayerHandle {
    commands: mpsc::Sender<PlayerCommand>,
    shared: Arc<Mutex<PlayerShared>>,
}

impl VideoPlayerHandle {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        // Ensure GStreamer libraries are loadable before spawning the worker.
        let _ = gst_api()?;
        let uri = file_path_to_uri(&path)?;
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(PlayerShared {
            playing: true,
            volume: 1.0,
            ..Default::default()
        }));
        let worker_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("teams-video-player".into())
            .spawn(move || run_gst_player(uri, rx, worker_shared))
            .map_err(|_| "Não foi possível iniciar o player de vídeo.".to_owned())?;
        Ok(Self {
            commands: tx,
            shared,
        })
    }

    pub fn toggle_play_pause(&self) {
        let _ = self.commands.send(PlayerCommand::TogglePlayPause);
    }

    pub fn play(&self) {
        let _ = self.commands.send(PlayerCommand::Play);
    }

    pub fn pause(&self) {
        let _ = self.commands.send(PlayerCommand::Pause);
    }

    pub fn seek(&self, seconds: f64) {
        let _ = self.commands.send(PlayerCommand::Seek(seconds.max(0.0)));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.commands.send(PlayerCommand::SetMuted(muted));
    }

    pub fn set_volume(&self, volume: f64) {
        let _ = self
            .commands
            .send(PlayerCommand::SetVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn snapshot(&self) -> VideoFrameSnapshot {
        let Ok(mut guard) = self.shared.lock() else {
            return VideoFrameSnapshot::default();
        };
        let thumb = if !guard.thumbnail_taken {
            let taken = guard.first_frame_thumbnail.take();
            if taken.is_some() {
                guard.thumbnail_taken = true;
            }
            taken
        } else {
            None
        };
        VideoFrameSnapshot {
            frame: guard.frame.clone(),
            width: guard.width,
            height: guard.height,
            position_secs: guard.position_secs,
            duration_secs: guard.duration_secs,
            playing: guard.playing,
            ended: guard.ended,
            muted: guard.muted,
            volume: guard.volume,
            error: guard.error.clone(),
            first_frame_thumbnail: thumb,
        }
    }
}

impl Drop for VideoPlayerHandle {
    fn drop(&mut self) {
        let _ = self.commands.send(PlayerCommand::Stop);
    }
}

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

#[repr(C)]
struct GstMapInfo {
    memory: *mut c_void,
    flags: c_int,
    data: *mut u8,
    size: usize,
    maxsize: usize,
    user_data: [*mut c_void; 4],
    _gst_reserved: [*mut c_void; 4],
}

impl Default for GstMapInfo {
    fn default() -> Self {
        Self {
            memory: ptr::null_mut(),
            flags: 0,
            data: ptr::null_mut(),
            size: 0,
            maxsize: 0,
            user_data: [ptr::null_mut(); 4],
            _gst_reserved: [ptr::null_mut(); 4],
        }
    }
}

#[repr(C)]
struct GstMessageHeader {
    _mini_object_pad: [usize; 8],
    _lock: *mut c_void,
    _cond: *mut c_void,
    msg_type: c_uint,
}

#[allow(non_snake_case)]
struct GstApi {
    _lib_gst: Library,
    _lib_app: Library,
    _lib_gobject: Library,
    _lib_glib: Library,
    gst_init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char, *mut *mut GError) -> c_int,
    gst_element_factory_make: unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_void,
    gst_parse_bin_from_description:
        unsafe extern "C" fn(*const c_char, c_int, *mut *mut GError) -> *mut c_void,
    gst_bin_get_by_name: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    gst_element_set_state: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    gst_element_seek_simple: unsafe extern "C" fn(*mut c_void, c_int, c_int, i64) -> c_int,
    gst_element_query_position: unsafe extern "C" fn(*mut c_void, c_int, *mut i64) -> c_int,
    gst_element_query_duration: unsafe extern "C" fn(*mut c_void, c_int, *mut i64) -> c_int,
    gst_element_get_bus: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    gst_bus_pop: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    gst_message_parse_error:
        unsafe extern "C" fn(*mut c_void, *mut *mut GError, *mut *mut c_char),
    gst_object_unref: unsafe extern "C" fn(*mut c_void),
    gst_mini_object_unref: unsafe extern "C" fn(*mut c_void),
    gst_sample_get_caps: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    gst_sample_get_buffer: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    gst_caps_get_structure: unsafe extern "C" fn(*mut c_void, c_uint) -> *mut c_void,
    gst_structure_get_int: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_int) -> c_int,
    gst_buffer_map: unsafe extern "C" fn(*mut c_void, *mut GstMapInfo, c_int) -> c_int,
    gst_buffer_unmap: unsafe extern "C" fn(*mut c_void, *mut GstMapInfo),
    gst_app_sink_try_pull_sample: unsafe extern "C" fn(*mut c_void, u64) -> *mut c_void,
    g_object_set_str: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *const c_void),
    g_object_set_ptr: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *const c_void),
    g_object_set_int: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *const c_void),
    g_object_set_f64: unsafe extern "C" fn(*mut c_void, *const c_char, f64, *const c_void),
    g_error_free: unsafe extern "C" fn(*mut GError),
    g_free: unsafe extern "C" fn(*mut c_void),
}

// SAFETY: GStreamer API function pointers are process-global immutable symbols.
unsafe impl Send for GstApi {}
unsafe impl Sync for GstApi {}

fn load_symbol<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, String> {
    unsafe {
        lib.get::<T>(name)
            .map(|sym| *sym)
            .map_err(|_| format!("Símbolo GStreamer ausente: {}", String::from_utf8_lossy(name)))
    }
}

fn gst_api() -> Result<&'static GstApi, String> {
    static API: OnceLock<Result<GstApi, String>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib_gst = Library::new("libgstreamer-1.0.so.0")
            .map_err(|_| "GStreamer não está disponível neste ambiente.".to_owned())?;
        let lib_app = Library::new("libgstapp-1.0.so.0")
            .map_err(|_| "GStreamer app plugin não está disponível.".to_owned())?;
        let lib_gobject = Library::new("libgobject-2.0.so.0")
            .map_err(|_| "libgobject não está disponível.".to_owned())?;
        let lib_glib = Library::new("libglib-2.0.so.0")
            .map_err(|_| "libglib não está disponível.".to_owned())?;

        let api = GstApi {
            gst_init_check: load_symbol(&lib_gst, b"gst_init_check\0")?,
            gst_element_factory_make: load_symbol(&lib_gst, b"gst_element_factory_make\0")?,
            gst_parse_bin_from_description: load_symbol(
                &lib_gst,
                b"gst_parse_bin_from_description\0",
            )?,
            gst_bin_get_by_name: load_symbol(&lib_gst, b"gst_bin_get_by_name\0")?,
            gst_element_set_state: load_symbol(&lib_gst, b"gst_element_set_state\0")?,
            gst_element_seek_simple: load_symbol(&lib_gst, b"gst_element_seek_simple\0")?,
            gst_element_query_position: load_symbol(&lib_gst, b"gst_element_query_position\0")?,
            gst_element_query_duration: load_symbol(&lib_gst, b"gst_element_query_duration\0")?,
            gst_element_get_bus: load_symbol(&lib_gst, b"gst_element_get_bus\0")?,
            gst_bus_pop: load_symbol(&lib_gst, b"gst_bus_pop\0")?,
            gst_message_parse_error: load_symbol(&lib_gst, b"gst_message_parse_error\0")?,
            gst_object_unref: load_symbol(&lib_gst, b"gst_object_unref\0")?,
            gst_mini_object_unref: load_symbol(&lib_gst, b"gst_mini_object_unref\0")?,
            gst_sample_get_caps: load_symbol(&lib_gst, b"gst_sample_get_caps\0")?,
            gst_sample_get_buffer: load_symbol(&lib_gst, b"gst_sample_get_buffer\0")?,
            gst_caps_get_structure: load_symbol(&lib_gst, b"gst_caps_get_structure\0")?,
            gst_structure_get_int: load_symbol(&lib_gst, b"gst_structure_get_int\0")?,
            gst_buffer_map: load_symbol(&lib_gst, b"gst_buffer_map\0")?,
            gst_buffer_unmap: load_symbol(&lib_gst, b"gst_buffer_unmap\0")?,
            gst_app_sink_try_pull_sample: load_symbol(
                &lib_app,
                b"gst_app_sink_try_pull_sample\0",
            )?,
            g_object_set_str: load_symbol(&lib_gobject, b"g_object_set\0")?,
            g_object_set_ptr: load_symbol(&lib_gobject, b"g_object_set\0")?,
            g_object_set_int: load_symbol(&lib_gobject, b"g_object_set\0")?,
            g_object_set_f64: load_symbol(&lib_gobject, b"g_object_set\0")?,
            g_error_free: load_symbol(&lib_glib, b"g_error_free\0")?,
            g_free: load_symbol(&lib_glib, b"g_free\0")?,
            _lib_gst: lib_gst,
            _lib_app: lib_app,
            _lib_gobject: lib_gobject,
            _lib_glib: lib_glib,
        };

        let mut err: *mut GError = ptr::null_mut();
        let ok = (api.gst_init_check)(ptr::null_mut(), ptr::null_mut(), &mut err);
        if !err.is_null() {
            (api.g_error_free)(err);
        }
        if ok == 0 {
            return Err("Falha ao inicializar GStreamer.".into());
        }
        Ok(api)
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn set_error(shared: &Arc<Mutex<PlayerShared>>, msg: impl Into<String>) {
    if let Ok(mut guard) = shared.lock() {
        guard.error = Some(msg.into());
        guard.playing = false;
    }
}

fn run_gst_player(
    uri: String,
    rx: mpsc::Receiver<PlayerCommand>,
    shared: Arc<Mutex<PlayerShared>>,
) {
    let api = match gst_api() {
        Ok(api) => api,
        Err(err) => {
            set_error(&shared, err);
            return;
        }
    };

    unsafe {
        let playbin_name = CString::new("playbin").unwrap();
        let elem_name = CString::new("teams-video-player").unwrap();
        let playbin = (api.gst_element_factory_make)(playbin_name.as_ptr(), elem_name.as_ptr());
        if playbin.is_null() {
            set_error(&shared, "Plugin playbin do GStreamer indisponível.");
            return;
        }

        let sink_desc = CString::new(
            "videoconvert ! video/x-raw,format=RGBA ! appsink name=vsink sync=true drop=true max-buffers=2",
        )
        .unwrap();
        let mut parse_err: *mut GError = ptr::null_mut();
        let video_bin = (api.gst_parse_bin_from_description)(sink_desc.as_ptr(), 1, &mut parse_err);
        if !parse_err.is_null() {
            let msg = if !(*parse_err).message.is_null() {
                CStr::from_ptr((*parse_err).message)
                    .to_string_lossy()
                    .into_owned()
            } else {
                "Erro ao criar saída de vídeo.".into()
            };
            (api.g_error_free)(parse_err);
            (api.gst_object_unref)(playbin);
            set_error(&shared, msg);
            return;
        }
        if video_bin.is_null() {
            (api.gst_object_unref)(playbin);
            set_error(&shared, "Não foi possível criar o pipeline de vídeo.");
            return;
        }

        let vsink_name = CString::new("vsink").unwrap();
        let appsink = (api.gst_bin_get_by_name)(video_bin, vsink_name.as_ptr());
        if appsink.is_null() {
            (api.gst_object_unref)(video_bin);
            (api.gst_object_unref)(playbin);
            set_error(&shared, "appsink de vídeo não encontrado.");
            return;
        }

        let prop_video_sink = CString::new("video-sink").unwrap();
        (api.g_object_set_ptr)(playbin, prop_video_sink.as_ptr(), video_bin, ptr::null());

        let prop_uri = CString::new("uri").unwrap();
        let c_uri = match CString::new(uri) {
            Ok(v) => v,
            Err(_) => {
                (api.gst_object_unref)(appsink);
                (api.gst_object_unref)(playbin);
                set_error(&shared, "Endereço de vídeo inválido.");
                return;
            }
        };
        (api.g_object_set_str)(playbin, prop_uri.as_ptr(), c_uri.as_ptr(), ptr::null());

        let bus = (api.gst_element_get_bus)(playbin);
        (api.gst_element_set_state)(playbin, GST_STATE_PLAYING);

        let prop_mute = CString::new("mute").unwrap();
        let prop_volume = CString::new("volume").unwrap();
        let field_width = CString::new("width").unwrap();
        let field_height = CString::new("height").unwrap();

        let mut is_playing = true;
        let mut is_ended = false;
        let mut last_query = Instant::now();

        'loop_main: loop {
            loop {
                match rx.try_recv() {
                    Ok(PlayerCommand::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                        break 'loop_main;
                    }
                    Ok(PlayerCommand::Play) => {
                        if is_ended {
                            (api.gst_element_seek_simple)(
                                playbin,
                                GST_FORMAT_TIME,
                                GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_KEY_UNIT,
                                0,
                            );
                            is_ended = false;
                        }
                        (api.gst_element_set_state)(playbin, GST_STATE_PLAYING);
                        is_playing = true;
                        if let Ok(mut g) = shared.lock() {
                            g.playing = true;
                            g.ended = false;
                        }
                    }
                    Ok(PlayerCommand::Pause) => {
                        (api.gst_element_set_state)(playbin, GST_STATE_PAUSED);
                        is_playing = false;
                        if let Ok(mut g) = shared.lock() {
                            g.playing = false;
                        }
                    }
                    Ok(PlayerCommand::TogglePlayPause) => {
                        if is_playing {
                            (api.gst_element_set_state)(playbin, GST_STATE_PAUSED);
                            is_playing = false;
                            if let Ok(mut g) = shared.lock() {
                                g.playing = false;
                            }
                        } else {
                            if is_ended {
                                (api.gst_element_seek_simple)(
                                    playbin,
                                    GST_FORMAT_TIME,
                                    GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_KEY_UNIT,
                                    0,
                                );
                                is_ended = false;
                            }
                            (api.gst_element_set_state)(playbin, GST_STATE_PLAYING);
                            is_playing = true;
                            if let Ok(mut g) = shared.lock() {
                                g.playing = true;
                                g.ended = false;
                            }
                        }
                    }
                    Ok(PlayerCommand::Seek(secs)) => {
                        let ns = (secs.max(0.0) * 1_000_000_000.0) as i64;
                        (api.gst_element_seek_simple)(
                            playbin,
                            GST_FORMAT_TIME,
                            GST_SEEK_FLAG_FLUSH | GST_SEEK_FLAG_KEY_UNIT,
                            ns,
                        );
                        is_ended = false;
                        if let Ok(mut g) = shared.lock() {
                            g.position_secs = secs.max(0.0);
                            g.ended = false;
                        }
                    }
                    Ok(PlayerCommand::SetMuted(muted)) => {
                        (api.g_object_set_int)(
                            playbin,
                            prop_mute.as_ptr(),
                            if muted { 1 } else { 0 },
                            ptr::null(),
                        );
                        if let Ok(mut g) = shared.lock() {
                            g.muted = muted;
                        }
                    }
                    Ok(PlayerCommand::SetVolume(vol)) => {
                        let vol = vol.clamp(0.0, 1.0);
                        (api.g_object_set_f64)(playbin, prop_volume.as_ptr(), vol, ptr::null());
                        if let Ok(mut g) = shared.lock() {
                            g.volume = vol;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }

            if !bus.is_null() {
                loop {
                    let msg = (api.gst_bus_pop)(bus);
                    if msg.is_null() {
                        break;
                    }
                    let msg_type = (*(msg as *const GstMessageHeader)).msg_type;
                    if (msg_type & GST_MESSAGE_EOS) != 0 {
                        is_playing = false;
                        is_ended = true;
                        (api.gst_element_set_state)(playbin, GST_STATE_PAUSED);
                        if let Ok(mut g) = shared.lock() {
                            g.playing = false;
                            g.ended = true;
                            if g.duration_secs > 0.0 {
                                g.position_secs = g.duration_secs;
                            }
                        }
                    } else if (msg_type & GST_MESSAGE_ERROR) != 0 {
                        let mut err: *mut GError = ptr::null_mut();
                        let mut debug: *mut c_char = ptr::null_mut();
                        (api.gst_message_parse_error)(msg, &mut err, &mut debug);
                        let text = if !err.is_null() && !(*err).message.is_null() {
                            CStr::from_ptr((*err).message)
                                .to_string_lossy()
                                .into_owned()
                        } else {
                            "Não foi possível reproduzir este vídeo.".into()
                        };
                        if !err.is_null() {
                            (api.g_error_free)(err);
                        }
                        if !debug.is_null() {
                            (api.g_free)(debug as *mut c_void);
                        }
                        set_error(&shared, text);
                        is_playing = false;
                    }
                    (api.gst_mini_object_unref)(msg);
                }
            }

            let sample = (api.gst_app_sink_try_pull_sample)(appsink, 25_000_000);
            if !sample.is_null() {
                let caps = (api.gst_sample_get_caps)(sample);
                let buffer = (api.gst_sample_get_buffer)(sample);
                if !caps.is_null() && !buffer.is_null() {
                    let structure = (api.gst_caps_get_structure)(caps, 0);
                    let mut w: c_int = 0;
                    let mut h: c_int = 0;
                    if !structure.is_null()
                        && (api.gst_structure_get_int)(structure, field_width.as_ptr(), &mut w) != 0
                        && (api.gst_structure_get_int)(structure, field_height.as_ptr(), &mut h) != 0
                        && w > 0
                        && h > 0
                        && w <= 8192
                        && h <= 8192
                    {
                        let width = w as u32;
                        let height = h as u32;
                        let mut map = GstMapInfo::default();
                        if (api.gst_buffer_map)(buffer, &mut map, GST_MAP_READ) != 0 {
                            let row_bytes = (width as usize) * 4;
                            let expected = row_bytes.saturating_mul(height as usize);
                            if !map.data.is_null() && map.size >= expected && expected > 0 {
                                let src = std::slice::from_raw_parts(map.data, map.size);
                                let rgba = if map.size == expected {
                                    src.to_vec()
                                } else {
                                    let stride = map.size / (height as usize);
                                    let mut packed = Vec::with_capacity(expected);
                                    for row in 0..(height as usize) {
                                        let start = row * stride;
                                        if start + row_bytes <= src.len() {
                                            packed.extend_from_slice(&src[start..start + row_bytes]);
                                        }
                                    }
                                    packed
                                };
                                if rgba.len() == expected {
                                    let handle = Handle::from_rgba(width, height, rgba);
                                    if let Ok(mut g) = shared.lock() {
                                        if !g.thumbnail_taken && g.first_frame_thumbnail.is_none() {
                                            g.first_frame_thumbnail = Some(LoadedImage {
                                                handle: handle.clone(),
                                                width,
                                                height,
                                                estimated_bytes: expected,
                                                animation: None,
                                            });
                                        }
                                        g.frame = Some(handle);
                                        g.width = width;
                                        g.height = height;
                                    }
                                }
                            }
                            (api.gst_buffer_unmap)(buffer, &mut map);
                        }
                    }
                }
                (api.gst_mini_object_unref)(sample);
            }

            if last_query.elapsed().as_millis() >= 120 {
                last_query = Instant::now();
                let mut pos: i64 = 0;
                let mut dur: i64 = 0;
                let got_pos =
                    (api.gst_element_query_position)(playbin, GST_FORMAT_TIME, &mut pos) != 0;
                let got_dur =
                    (api.gst_element_query_duration)(playbin, GST_FORMAT_TIME, &mut dur) != 0;
                if let Ok(mut g) = shared.lock() {
                    if got_pos && pos >= 0 {
                        g.position_secs = (pos as f64) / 1_000_000_000.0;
                    }
                    if got_dur && dur > 0 {
                        g.duration_secs = (dur as f64) / 1_000_000_000.0;
                    }
                }
            }
        }

        (api.gst_element_set_state)(playbin, GST_STATE_NULL);
        if !bus.is_null() {
            (api.gst_object_unref)(bus);
        }
        (api.gst_object_unref)(appsink);
        (api.gst_object_unref)(playbin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_common_video_extensions_only() {
        assert!(is_video_file("Screencast From 2026-12-22 15-26-18.mp4"));
        assert!(is_video_file("demo.WEBM"));
        assert!(is_video_file("clip.mov"));
        assert!(is_video_file("recording.mkv"));
        assert!(!is_video_file("report.pdf"));
        assert!(!is_video_file("photo.png"));
        assert!(!is_video_file("archive.zip"));
    }

    #[test]
    fn formats_video_timestamps_cleanly() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(9.4), "0:09");
        assert_eq!(format_duration(75.0), "1:15");
        assert_eq!(format_duration(3665.0), "1:01:05");
        assert_eq!(format_duration(-1.0), "0:00");
    }

    #[test]
    fn encodes_file_paths_with_spaces_to_valid_file_uris() {
        let uri = file_path_to_uri(Path::new("/tmp/Screencast From 2026.mp4")).unwrap();
        assert_eq!(uri, "file:///tmp/Screencast%20From%202026.mp4");
    }
}
