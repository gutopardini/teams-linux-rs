//! Automatic endpoint activity; never writes manual forceavailability.
use crate::{auth::TeamsSession, i18n::tr, presence};
use std::{
    io::ErrorKind,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, backend::WaylandError, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{Event as IdleEvent, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols_plasma::idle::client::{
    org_kde_kwin_idle::OrgKdeKwinIdle,
    org_kde_kwin_idle_timeout::{Event as KWinIdleEvent, OrgKdeKwinIdleTimeout},
};

const IDLE_AFTER_MS: u32 = 300_000;
const PROBE_INTERVAL: Duration = Duration::from_secs(10);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(45);

pub struct Monitor {
    endpoint: String,
    stopped: Arc<AtomicBool>,
    // KWin measures inactivity from the creation of the subscription.
    wayland_idle: Arc<Mutex<Option<WaylandIdle>>>,
    registered: bool,
    active: Option<bool>,
    call_state: Option<presence::CallPresence>,
    attempted_call_state: Option<presence::CallPresence>,
    last_sent: Option<Instant>,
    last_probe: Option<Instant>,
    in_flight: bool,
    pub error: Option<String>,
    pub confirmation_pending: bool,
}
impl Default for Monitor {
    fn default() -> Self {
        Self { endpoint: presence::automatic_endpoint_id(), stopped: Arc::new(AtomicBool::new(false)),
            wayland_idle: Arc::default(), registered: false, active: None, call_state: None,
            attempted_call_state: None,
            last_sent: None, last_probe: None, in_flight: false, error: None, confirmation_pending: false }
    }
}
#[derive(Clone)]
pub struct Report {
    pub registered: bool,
    pub active: bool,
    pub call_state: Option<presence::CallPresence>,
    pub sent: bool,
}
pub struct Probe {
    endpoint: String,
    stopped: Arc<AtomicBool>,
    wayland_idle: Arc<Mutex<Option<WaylandIdle>>>,
    registered: bool,
    active: Option<bool>,
    previous_call_state: Option<presence::CallPresence>,
    call_state: Option<presence::CallPresence>,
    heartbeat_due: bool,
    keep_online: bool,
}
impl Monitor {
    pub fn begin(
        &mut self,
        now: Instant,
        keep_online: bool,
        call_state: Option<presence::CallPresence>,
    ) -> Option<Probe> {
        let call_changed = self.call_state != call_state;
        let urgent_change = self.attempted_call_state != call_state
            || (call_changed && self.error.is_none());
        if self.stopped.load(Ordering::Relaxed)
            || self.in_flight
            || (!urgent_change
                && self.last_probe.is_some_and(|last| {
                    now.duration_since(last)
                        < if self.error.is_some() { Duration::from_secs(60) } else { PROBE_INTERVAL }
                }))
        {
            return None;
        }
        self.in_flight = true;
        self.last_probe = Some(now);
        self.attempted_call_state = call_state;
        Some(Probe {
            endpoint: self.endpoint.clone(),
            stopped: self.stopped.clone(),
            wayland_idle: self.wayland_idle.clone(),
            registered: self.registered,
            active: self.active,
            previous_call_state: self.call_state,
            call_state,
            heartbeat_due: call_changed
                || self.last_sent.is_none_or(|last| now.duration_since(last) >= HEARTBEAT_INTERVAL),
            keep_online,
        })
    }
    pub fn force_next_probe(&mut self) {
        self.last_probe = None;
        self.last_sent = None;
        self.error = None;
    }
    pub fn stop(&mut self) -> String {
        self.stopped.store(true, Ordering::Relaxed);
        self.endpoint.clone()
    }
    pub fn complete(&mut self, result: Result<Report, String>, now: Instant) -> bool {
        self.in_flight = false;
        match result {
            Ok(report) => {
                self.registered = report.registered;
                self.active = Some(report.active);
                self.call_state = report.call_state;
                self.error = None;
                if report.sent { self.last_sent = Some(now); self.confirmation_pending = true; }
                report.sent
            }
            Err(error) => { self.registered = false; self.error = Some(error); false }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IdleSource {
    Gnome,
    PlasmaWayland,
    PlasmaX11,
}

fn idle_source(desktop: &str, wayland: bool) -> IdleSource {
    if desktop.split(':').any(|name| name.eq_ignore_ascii_case("KDE")) {
        if wayland { IdleSource::PlasmaWayland } else { IdleSource::PlasmaX11 }
    } else {
        IdleSource::Gnome
    }
}

#[derive(Default)]
struct WaylandIdleState {
    idle: bool,
}

impl Dispatch<ExtIdleNotificationV1, ()> for WaylandIdleState {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: IdleEvent,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            IdleEvent::Idled => state.idle = true,
            IdleEvent::Resumed => state.idle = false,
            _ => {}
        }
    }
}

delegate_noop!(WaylandIdleState: ignore ExtIdleNotifierV1);
delegate_noop!(WaylandIdleState: ignore OrgKdeKwinIdle);
delegate_noop!(WaylandIdleState: ignore WlSeat);

impl Dispatch<OrgKdeKwinIdleTimeout, ()> for WaylandIdleState {
    fn event(
        state: &mut Self,
        _: &OrgKdeKwinIdleTimeout,
        event: KWinIdleEvent,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            KWinIdleEvent::Idle => state.idle = true,
            KWinIdleEvent::Resumed => state.idle = false,
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for WaylandIdleState {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {}
}

struct WaylandIdle {
    queue: EventQueue<WaylandIdleState>,
    state: WaylandIdleState,
}

impl WaylandIdle {
    fn connect() -> Result<Self, String> {
        let unavailable = || tr("Could not subscribe to idle notifications from KWin.").to_owned();
        let connection = Connection::connect_to_env().map_err(|_| unavailable())?;
        let (globals, queue) = registry_queue_init(&connection).map_err(|_| unavailable())?;
        let handle = queue.handle();
        let seat: WlSeat = globals.bind(&handle, 1..=1, ()).map_err(|_| unavailable())?;
        if let Ok(notifier) = globals.bind::<ExtIdleNotifierV1, _, _>(&handle, 1..=2, ()) {
            if notifier.version() >= 2 {
                notifier.get_input_idle_notification(IDLE_AFTER_MS, &seat, &handle, ());
            } else {
                notifier.get_idle_notification(IDLE_AFTER_MS, &seat, &handle, ());
            }
            notifier.destroy();
        } else {
            let notifier: OrgKdeKwinIdle = globals.bind(&handle, 1..=1, ()).map_err(|_| unavailable())?;
            notifier.get_idle_timeout(&seat, IDLE_AFTER_MS, &handle, ());
        }
        Ok(Self { queue, state: WaylandIdleState::default() })
    }

    fn idle(&mut self) -> Result<bool, String> {
        let unavailable = || tr("Could not read idle notifications from KWin.").to_owned();
        self.queue.flush().map_err(|_| unavailable())?;
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => return Err(unavailable()),
            }
        }
        self.queue.dispatch_pending(&mut self.state).map_err(|_| unavailable())?;
        Ok(self.state.idle)
    }
}

fn machine_activity(wayland_idle: &Mutex<Option<WaylandIdle>>) -> Result<bool, String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|session| session == "wayland");
    let source = idle_source(&desktop, wayland);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| tr("Could not connect to the Linux session bus.").to_owned())?;
    runtime.block_on(async {
        let connection = tokio::time::timeout(Duration::from_secs(2), zbus::Connection::session())
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| tr("Could not connect to the Linux session bus.").to_owned())?;
        if source != IdleSource::Gnome {
            let lock_error = || tr("Could not read the KDE Plasma screen lock state.").to_owned();
            let screen_saver = tokio::time::timeout(
                Duration::from_secs(2),
                zbus::Proxy::new(
                    &connection,
                    "org.freedesktop.ScreenSaver",
                    "/ScreenSaver",
                    "org.freedesktop.ScreenSaver",
                ),
            ).await.ok().and_then(Result::ok).ok_or_else(lock_error)?;
            let locked = tokio::time::timeout(
                Duration::from_secs(2),
                screen_saver.call::<_, _, bool>("GetActive", &()),
            ).await.ok().and_then(Result::ok).ok_or_else(lock_error)?;
            let idle = if source == IdleSource::PlasmaWayland {
                let mut monitor = wayland_idle.lock()
                    .map_err(|_| tr("Could not read idle notifications from KWin.").to_owned())?;
                if monitor.is_none() {
                    *monitor = Some(WaylandIdle::connect()?);
                }
                let result = monitor.as_mut().unwrap().idle();
                if result.is_err() {
                    *monitor = None;
                }
                result?
            } else {
                tokio::time::timeout(
                    Duration::from_secs(2),
                    screen_saver.call::<_, _, u32>("GetSessionIdleTime", &()),
                )
                    .await.ok().and_then(Result::ok)
                    .ok_or_else(|| tr("Could not read idle time from KDE Plasma.").to_owned())?
                    >= IDLE_AFTER_MS
            };
            return Ok(!locked && !idle);
        }
        let idle = async {
            let proxy = zbus::Proxy::new(
                &connection,
                "org.gnome.Mutter.IdleMonitor",
                "/org/gnome/Mutter/IdleMonitor/Core",
                "org.gnome.Mutter.IdleMonitor",
            ).await?;
            proxy.call::<_, _, u64>("GetIdletime", &()).await
        };
        let locked = async {
            let proxy = zbus::Proxy::new(
                &connection,
                "org.gnome.ScreenSaver",
                "/org/gnome/ScreenSaver",
                "org.gnome.ScreenSaver",
            ).await?;
            proxy.call::<_, _, bool>("GetActive", &()).await
        };
        let idle = tokio::time::timeout(Duration::from_secs(2), idle)
            .await.ok().and_then(Result::ok)
            .ok_or_else(|| tr("Could not read idle time from GNOME Mutter.").to_owned())?;
        let locked = tokio::time::timeout(Duration::from_secs(2), locked)
            .await.ok().and_then(Result::ok)
            .ok_or_else(|| tr("Could not read the GNOME screen lock state.").to_owned())?;
        Ok(observed_activity(idle, locked))
    })
}

fn observed_activity(idle_ms: u64, locked: bool) -> bool {
    !locked && idle_ms < u64::from(IDLE_AFTER_MS)
}

pub async fn probe(session: TeamsSession, request: Probe) -> Result<Report, String> {
    crate::background::run(move || {
        let active = if request.keep_online || request.call_state.is_some() {
            true
        } else {
            machine_activity(&request.wayland_idle)?
        };
        let register = !request.registered
            || request.active != Some(active)
            || request.previous_call_state != request.call_state;
        let sent = register || request.heartbeat_due;
        if request.stopped.load(Ordering::Relaxed) { return Err("Presença encerrada.".into()); }
        if sent {
            presence::report_automatic_activity(
                session.clone(),
                &request.endpoint,
                register,
                active,
                request.call_state,
            )?;
        }
        if request.stopped.load(Ordering::Relaxed) {
            let _ = presence::delete_automatic_endpoint(session, &request.endpoint);
            return Err("Presença encerrada.".into());
        }
        Ok(Report { registered: true, active, call_state: request.call_state, sent })
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plasma_uses_native_idle_source_for_each_session_type() {
        assert_eq!(idle_source("KDE", true), IdleSource::PlasmaWayland);
        assert_eq!(idle_source("X-Custom:kde", false), IdleSource::PlasmaX11);
        assert_eq!(idle_source("ubuntu:GNOME", true), IdleSource::Gnome);
    }

    #[test]
    fn machine_activity_and_lock_are_independent_of_window_focus() {
        assert!(observed_activity(900, false));
        assert!(!observed_activity(900, true));
        assert!(observed_activity(299_999, false));
        assert!(!observed_activity(300_000, false));
    }
    #[test]
    fn stopping_invalidates_a_pending_probe_and_prevents_new_ones() {
        let mut monitor = Monitor::default();
        let probe = monitor.begin(Instant::now(), false, None).unwrap();
        let endpoint = monitor.stop();
        assert_eq!(endpoint, probe.endpoint);
        assert!(probe.stopped.load(Ordering::Relaxed));
        assert!(monitor.begin(Instant::now() + Duration::from_secs(60), false, None).is_none());
    }
    #[test]
    fn monitor_bounds_inflight_and_refreshes_after_activity_changes() {
        let mut monitor = Monitor::default(); let now = Instant::now();
        assert!(monitor.begin(now, false, None).is_some()); assert!(monitor.begin(now, false, None).is_none());
        assert!(monitor.complete(Ok(Report { registered: true, active: true, call_state: None, sent: true }), now));
        assert!(monitor.begin(now + Duration::from_secs(5), false, None).is_none());
        let probe = monitor.begin(now + Duration::from_secs(10), false, None).unwrap();
        assert!(probe.registered); assert!(!probe.heartbeat_due); assert_eq!(probe.active, Some(true));
        monitor.complete(Err("fixture".into()), now);
        assert!(!monitor.registered);
        assert!(monitor.error.is_some());
    }
    #[test]
    fn keep_online_flag_and_force_next_probe_trigger_immediate_heartbeat() {
        let mut monitor = Monitor::default();
        let now = Instant::now();
        assert!(monitor.begin(now, false, None).is_some());
        assert!(monitor.complete(Ok(Report { registered: true, active: false, call_state: None, sent: true }), now));
        assert!(monitor.begin(now + Duration::from_secs(2), true, None).is_none());
        monitor.force_next_probe();
        let probe = monitor.begin(now + Duration::from_secs(2), true, None).unwrap();
        assert!(probe.keep_online);
        assert!(probe.heartbeat_due);
    }
    #[test]
    fn call_state_change_bypasses_probe_interval() {
        let mut monitor = Monitor::default();
        let now = Instant::now();
        assert!(monitor.begin(now, false, None).is_some());
        assert!(monitor.complete(Ok(Report { registered: true, active: true, call_state: None, sent: true }), now));
        assert!(monitor.begin(now + Duration::from_secs(2), false, None).is_none());
        let probe = monitor.begin(now + Duration::from_secs(2), false, Some(presence::CallPresence::InAMeeting)).unwrap();
        assert_eq!(probe.call_state, Some(presence::CallPresence::InAMeeting));
        assert!(probe.heartbeat_due);
    }
    #[test]
    fn failed_call_state_probe_respects_error_backoff_until_state_changes() {
        let mut monitor = Monitor::default();
        let now = Instant::now();
        assert!(monitor.begin(now, false, Some(presence::CallPresence::InAMeeting)).is_some());
        assert!(!monitor.complete(Err("http 400".into()), now));
        // Same call state must wait for the 60s error backoff instead of hammering every 5s.
        assert!(monitor.begin(now + Duration::from_secs(5), false, Some(presence::CallPresence::InAMeeting)).is_none());
        assert!(monitor.begin(now + Duration::from_secs(59), false, Some(presence::CallPresence::InAMeeting)).is_none());
        // A different call state (e.g. leaving the call) may still probe immediately.
        assert!(monitor.begin(now + Duration::from_secs(10), false, None).is_some());
    }
}

pub async fn stop(session: TeamsSession, endpoint: String) -> Result<(), String> {
    crate::background::run(move || presence::delete_automatic_endpoint(session, &endpoint)).await
}
