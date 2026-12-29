//! Read-only live roster observer for active calls in chats.
//!
//! Matches Microsoft Teams's `subscribeToCall` (`joinCallWithoutModality`):
//! posts a roster-only `conversationRequest` (no `callInvitation`, no SDP, no
//! audio/video devices) to the active call's `conversationUrl` (or regional
//! `epconv`), reads the initial `roster`, streams Trouter `rosterUpdate` and
//! `conversationEnd` callbacks through `CallHub::subscribe_observer`, and sends
//! `POST` to `links.leave` (`leaveConversation` with `participantId`) when the
//! chat is closed or the user joins.

use crate::{
    auth::TeamsSession,
    call_context::{CallCallbacks, CallbackKind, native_id},
    call_hub::{CallHub, CallStop, CallSubscription, StopReason},
    call_lifecycle::CallKey,
    call_roster::{Roster, RosterFace},
    call_session::{CallResources, CallSession, CallTransport, project_control_update},
    call_session::LocalParticipant,
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::watch;

const MAX_OBSERVED_PARTICIPANTS: usize = 64;
const LEAVE_TIMEOUT: Duration = Duration::from_secs(4);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, PartialEq, Eq)]
pub struct ObservedParticipant {
    pub mri: String,
    pub display_name: String,
    pub person_id: Option<String>,
}

impl std::fmt::Debug for ObservedParticipant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObservedParticipant")
            .field("has_name", &!self.display_name.is_empty())
            .field("has_person_id", &self.person_id.is_some())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObserverPhase {
    Connecting,
    Active,
    Ended,
    Failed,
}

impl ObserverPhase {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Ended | Self::Failed)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ObserverSnapshot {
    pub thread_id: String,
    pub call_id: Option<String>,
    pub participants: Vec<ObservedParticipant>,
    pub recording: bool,
    pub phase: ObserverPhase,
    pub rate_limited: bool,
}

impl std::fmt::Debug for ObserverSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObserverSnapshot")
            .field("participant_count", &self.participants.len())
            .field("recording", &self.recording)
            .field("phase", &self.phase)
            .field("rate_limited", &self.rate_limited)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ObserveTarget {
    pub thread_id: String,
    pub call_id: Option<String>,
    pub conversation_url: Option<String>,
    pub is_meeting: bool,
    pub tenant_id: Option<String>,
    pub organizer_id: Option<String>,
    pub reply_chain_message_id: Option<String>,
}

pub struct Client {
    pub generation: u64,
    pub thread_id: String,
    pub call_id: Option<String>,
    stop: CallStop,
    receiver: watch::Receiver<ObserverSnapshot>,
    done: watch::Receiver<bool>,
}

impl Client {
    pub fn start(
        session: TeamsSession,
        hub: CallHub,
        generation: u64,
        target: ObserveTarget,
        user_id: &str,
        user_name: &str,
    ) -> Result<Self, &'static str> {
        let context = hub.context().ok_or("trouter-not-ready")?;
        let person = crate::avatars::person_id(user_id).ok_or("identity")?;
        let display_name = if user_name.trim().is_empty() {
            "Teams User"
        } else {
            user_name.trim()
        };
        let identity = LocalParticipant {
            id: format!("8:orgid:{person}"),
            display_name: display_name.to_owned(),
            endpoint_id: hub.agent_endpoint(),
            participant_id: native_id(),
            language_id: "pt-BR".into(),
        };
        identity.validate().map_err(|_| "identity")?;

        let (endpoint, transport) = if let Some(url) = target.conversation_url.as_deref() {
            let transport = session
                .calling_transport_for_url(url)
                .map_err(|_| "transport")?;
            (url.to_owned(), transport)
        } else {
            let (route, transport) = session
                .native_meeting_transport()
                .map_err(|_| "route")?;
            (route.endpoint().to_owned(), transport)
        };

        let key = CallKey {
            generation,
            id: format!("observe:{}", native_id()),
        };
        let callbacks = context
            .prepare_callbacks(key.clone())
            .ok_or("callbacks")?;
        let subscription = hub
            .subscribe_observer(key.clone(), callbacks.clone())
            .map_err(|_| "subscribe")?;
        let stop = subscription.stop.clone();

        let initial = ObserverSnapshot {
            thread_id: target.thread_id.clone(),
            call_id: target.call_id.clone(),
            participants: Vec::new(),
            recording: false,
            phase: ObserverPhase::Connecting,
            rate_limited: false,
        };
        let (tx, receiver) = watch::channel(initial);
        let (done_tx, done) = watch::channel(false);
        let thread_id = target.thread_id.clone();
        let call_id = target.call_id.clone();

        let runtime = crate::graph::runtime().map_err(|_| "runtime")?;
        runtime.spawn(async move {
            run_observer(
                endpoint,
                transport,
                subscription,
                key,
                callbacks,
                identity,
                target,
                tx,
                done_tx,
            )
            .await;
        });

        Ok(Self {
            generation,
            thread_id,
            call_id,
            stop,
            receiver,
            done,
        })
    }

    pub fn snapshot(&self) -> ObserverSnapshot {
        self.receiver.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<ObserverSnapshot> {
        self.receiver.clone()
    }

    pub fn done(&self) -> watch::Receiver<bool> {
        self.done.clone()
    }

    pub fn stop(&self) {
        self.stop.cancel();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

fn build_subscribe_payload(
    callbacks: &CallCallbacks,
    identity: &LocalParticipant,
    target: &ObserveTarget,
) -> Value {
    let cb = |kind| callbacks.link(kind);
    let message_id: Value = if let Some(reply) = target.reply_chain_message_id.as_deref() {
        json!(reply)
    } else if target.is_meeting {
        json!("0")
    } else {
        Value::Null
    };
    let mut payload = json!({
        "conversationRequest": {
            "subject": null,
            "roster": {
                "type": "Delta",
                "rosterUpdate": cb(CallbackKind::RosterUpdate)
            },
            "properties": {
                "allowConversationWithoutHost": true,
                "enableGroupCallEventMessages": true,
                "enableGroupCallUpgradeMessage": false,
                "enableGroupCallMeetupGeneration": false
            },
            "links": {
                "conversationEnd": cb(CallbackKind::ConversationEnd),
                "conversationUpdate": cb(CallbackKind::ConversationUpdate),
                "localParticipantUpdate": cb(CallbackKind::LocalParticipantUpdate),
                "addParticipantSuccess": cb(CallbackKind::AddParticipantSuccess),
                "addParticipantFailure": cb(CallbackKind::AddParticipantFailure),
                "receiveMessage": cb(CallbackKind::ReceiveMessage)
            }
        },
        "participants": {
            "from": identity
        },
        "capabilities": null,
        "endpointCapabilities": 1 | 4 | 64 | 1024,
        "clientEndpointCapabilities": null,
        "endpointMetadata": null,
        "groupContext": null,
        "groupChat": {
            "threadId": target.thread_id,
            "messageId": message_id
        }
    });
    if let (Some(tenant), Some(organizer)) = (&target.tenant_id, &target.organizer_id) {
        let mut info = json!({
            "tenantId": tenant,
            "organizerId": organizer
        });
        if let Some(reply) = &target.reply_chain_message_id {
            info["replyChainMessageId"] = json!(reply);
        }
        payload["meetingInfo"] = info;
    }
    payload
}

fn is_recorder_service(face: &RosterFace) -> bool {
    if !face.service {
        return false;
    }
    let label = face.label.trim().to_ascii_lowercase();
    let id = face.participant_id.to_ascii_lowercase();
    label == "recording" || label == "gravação" || label == "gravacao" || id.contains("record")
}

/// Project active call participants from a roster-only observer.
/// Excludes bots/services, waiting lobby users, self (since we are only
/// observing without media), and other roster-only observers that have no
/// active `call` endpoint.
pub(crate) fn extract_active_participants(roster: &Roster) -> (Vec<ObservedParticipant>, bool) {
    let faces = roster.faces();
    let recording = faces.iter().any(is_recorder_service);
    let any_admitted = faces
        .iter()
        .any(|face| !face.service && !face.is_self && face.admission_known && !face.is_waiting);
    let mut participants = Vec::new();
    for face in faces {
        if face.service || face.is_self || face.is_waiting {
            continue;
        }
        if any_admitted {
            if !face.admission_known {
                continue;
            }
        } else if !face.has_endpoints && face.label.trim().is_empty() {
            continue;
        }
        let person_id = crate::avatars::person_id(&face.participant_id);
        let display_name = face.label.trim().to_owned();
        if display_name.is_empty() && person_id.is_none() {
            continue;
        }
        if participants.iter().any(|existing: &ObservedParticipant| {
            existing
                .mri
                .eq_ignore_ascii_case(&face.participant_id)
                || (person_id.is_some() && existing.person_id == person_id)
        }) {
            continue;
        }
        participants.push(ObservedParticipant {
            mri: face.participant_id,
            display_name,
            person_id,
        });
        if participants.len() >= MAX_OBSERVED_PARTICIPANTS {
            break;
        }
    }
    (participants, recording)
}

async fn stop_requested(cancel: &mut watch::Receiver<bool>) {
    loop {
        if *cancel.borrow() {
            return;
        }
        if cancel.changed().await.is_err() {
            return;
        }
    }
}

struct DoneGuard(watch::Sender<bool>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let _ = self.0.send(true);
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_observer(
    endpoint: String,
    transport: CallTransport,
    mut subscription: CallSubscription,
    key: CallKey,
    callbacks: CallCallbacks,
    identity: LocalParticipant,
    target: ObserveTarget,
    tx: watch::Sender<ObserverSnapshot>,
    done_tx: watch::Sender<bool>,
) {
    let _done = DoneGuard(done_tx);
    crate::live_trace::record("call_observer_start", 0, 0, 0);
    let mut cancel = subscription.cancellation();
    let payload = build_subscribe_payload(&callbacks, &identity, &target);
    let (response, cancelled) = {
        let post = tokio::time::timeout(CONNECT_TIMEOUT, transport.post_json(&endpoint, &payload));
        tokio::pin!(post);
        tokio::select! {
            biased;
            _ = stop_requested(&mut cancel) => {
                let late = tokio::time::timeout(LEAVE_TIMEOUT, &mut post)
                    .await
                    .ok();
                (late, true)
            }
            res = &mut post => (Some(res), false),
        }
    };
    if cancelled || subscription.stop.reason() != StopReason::Running {
        if let Some(Ok(Ok(body))) = response
            && let Ok(mut session) = CallSession::new(
                key.clone(),
                identity.clone(),
                transport,
                CallResources::default(),
            )
        {
            let control = project_control_update(&body);
            if let Ok(bytes) = serde_json::to_vec(&control) {
                let _ = session.apply_conversation_update_detailed(&key, &bytes);
            }
            let _ = tokio::time::timeout(LEAVE_TIMEOUT, session.terminate(&key)).await;
        }
        return;
    }
    let body = match response {
        Some(Ok(Ok(body))) => body,
        other => {
            let mut rate_limited = false;
            if let Some(Ok(Err(crate::call_session::ControlError::Http(status)))) = other {
                crate::live_trace::record("call_observer_http_error", 0, usize::from(status), 0);
                rate_limited = status == 429;
            }
            let _ = tx.send(ObserverSnapshot {
                thread_id: target.thread_id,
                call_id: target.call_id,
                participants: Vec::new(),
                recording: false,
                phase: ObserverPhase::Failed,
                rate_limited,
            });
            return;
        }
    };

    let mut session = CallSession::new(
        key.clone(),
        identity.clone(),
        transport,
        CallResources::default(),
    )
    .ok();
    if let Some(session) = session.as_mut() {
        let control = project_control_update(&body);
        if let Ok(bytes) = serde_json::to_vec(&control) {
            let _ = session.apply_conversation_update_detailed(&key, &bytes);
        }
    }

    let mut roster = Roster::new(identity.id.clone());
    roster.apply(&body);
    let (participants, recording) = extract_active_participants(&roster);
    let _ = tx.send(ObserverSnapshot {
        thread_id: target.thread_id.clone(),
        call_id: target.call_id.clone(),
        participants,
        recording,
        phase: ObserverPhase::Active,
        rate_limited: false,
    });

    while let Some(delivery) = subscription.next().await {
        match delivery.kind {
            CallbackKind::RosterUpdate => {
                if roster.apply(&delivery.body) {
                    let (participants, recording) = extract_active_participants(&roster);
                    let _ = tx.send(ObserverSnapshot {
                        thread_id: target.thread_id.clone(),
                        call_id: target.call_id.clone(),
                        participants,
                        recording,
                        phase: ObserverPhase::Active,
                        rate_limited: false,
                    });
                }
            }
            CallbackKind::ConversationUpdate => {
                if let Some(session) = session.as_mut() {
                    let control = project_control_update(&delivery.body);
                    if let Ok(bytes) = serde_json::to_vec(&control) {
                        let _ = session.apply_conversation_update_detailed(&key, &bytes);
                    }
                }
                if roster.apply(&delivery.body) {
                    let (participants, recording) = extract_active_participants(&roster);
                    let _ = tx.send(ObserverSnapshot {
                        thread_id: target.thread_id.clone(),
                        call_id: target.call_id.clone(),
                        participants,
                        recording,
                        phase: ObserverPhase::Active,
                        rate_limited: false,
                    });
                }
            }
            CallbackKind::ConversationEnd | CallbackKind::CallEnd => {
                let _ = tx.send(ObserverSnapshot {
                    thread_id: target.thread_id.clone(),
                    call_id: target.call_id.clone(),
                    participants: Vec::new(),
                    recording: false,
                    phase: ObserverPhase::Ended,
                    rate_limited: false,
                });
                return;
            }
            _ => {}
        }
    }

    if let Some(mut session) = session {
        let _ = tokio::time::timeout(LEAVE_TIMEOUT, session.terminate(&key)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ost::event_hub::{TrouterEvent, TrouterEventKind};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tiny_http::{Response, Server};

    #[test]
    fn observer_subscribes_without_media_tracks_live_roster_and_leaves_on_stop() {
        crate::graph::runtime().unwrap().block_on(async {
            let server = Server::http("127.0.0.1:0").unwrap();
            let base = format!("http://{}", server.server_addr());
            let conv_url = format!("{base}/v1/conv/huddle-1");
            let leave_url = format!("{base}/v1/conv/huddle-1/leave");
            let saw_leave = Arc::new(AtomicBool::new(false));
            let saw_leave_bg = saw_leave.clone();
            let base_bg = base.clone();

            let worker = std::thread::spawn(move || {
                // 1. Initial subscribeToCall POST (must NOT contain callInvitation!)
                let mut req = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                assert_eq!(req.method().as_str(), "POST");
                assert_eq!(req.url(), "/v1/conv/huddle-1");
                let mut raw = String::new();
                req.as_reader().read_to_string(&mut raw).unwrap();
                let posted: Value = serde_json::from_str(&raw).unwrap();
                assert!(posted.get("callInvitation").is_none());
                assert!(posted.pointer("/conversationRequest/roster/rosterUpdate").is_some());
                assert_eq!(posted.pointer("/groupChat/threadId"), Some(&json!("19:squad@thread.v2")));
                let participant_id = posted
                    .pointer("/participants/from/participantId")
                    .and_then(Value::as_str)
                    .expect("subscribeToCall must include participantId")
                    .to_owned();

                let reply = json!({
                    "sequenceNumber": 1,
                    "conversationController": format!("{base_bg}/v1/conv/huddle-1"),
                    "links": {
                        "leave": format!("{base_bg}/v1/conv/huddle-1/leave")
                    },
                    "roster": {
                        "type": "Full",
                        "participants": {
                            "8:orgid:00000000-0000-4000-8000-000000000001": {
                                "details": {"displayName": "Self Observer"},
                                "endpoints": {"ep-self": {}}
                            },
                            "8:orgid:11111111-1111-4111-8111-111111111111": {
                                "details": {"displayName": "Ana Silva"},
                                "endpoints": {"ep-1": {"call": {"mediaStreams": []}}}
                            },
                            "8:orgid:22222222-2222-4222-8222-222222222222": {
                                "details": {"displayName": "Bruno Lima"},
                                "endpoints": {"ep-2": {"call": {"mediaStreams": []}}}
                            },
                            "28:recorder-bot": {
                                "details": {"displayName": "Recording", "participantType": "Application"},
                                "endpoints": {"ep-rec": {"call": {}}}
                            }
                        }
                    }
                });
                req.respond(Response::from_string(reply.to_string())).unwrap();

                // 2. Expect leaveConversation POST with participantId and code 0 when observer stops
                if let Ok(Some(mut leave_req)) = server.recv_timeout(Duration::from_secs(5)) {
                    assert_eq!(leave_req.method().as_str(), "POST");
                    let mut leave_raw = String::new();
                    leave_req.as_reader().read_to_string(&mut leave_raw).unwrap();
                    let leave_body: Value = serde_json::from_str(&leave_raw).unwrap();
                    assert_eq!(
                        leave_body.pointer("/participants/from/participantId").and_then(Value::as_str),
                        Some(participant_id.as_str())
                    );
                    assert_eq!(leave_body.pointer("/callTransactionEnd/code"), Some(&json!(0)));
                    if leave_req.url() == "/v1/conv/huddle-1/leave" {
                        saw_leave_bg.store(true, Ordering::SeqCst);
                    }
                    let _ = leave_req.respond(Response::empty(200));
                }
            });

            let hub = CallHub::default();
            hub.handle_event(TrouterEvent {
                kind: TrouterEventKind::TransportConnected,
                payload_json: json!({
                    "messagingRoot": "https://fixture.trouter.skype.com/opaque/",
                    "transportEndpointId": "fixture-endpoint",
                    "ttlSeconds": 300
                })
                .to_string(),
            });
            let key = CallKey { generation: 1, id: "obs-1".into() };
            let callbacks = hub.context().unwrap().prepare_callbacks(key.clone()).unwrap();
            let subscription = hub.subscribe_observer(key.clone(), callbacks.clone()).unwrap();
            let stop = subscription.stop.clone();

            let identity = LocalParticipant {
                id: "8:orgid:00000000-0000-4000-8000-000000000001".into(),
                display_name: "Self Observer".into(),
                endpoint_id: hub.agent_endpoint(),
                participant_id: native_id(),
                language_id: "pt-BR".into(),
            };
            let transport = CallTransport::fixture(&base);
            let target = ObserveTarget {
                thread_id: "19:squad@thread.v2".into(),
                call_id: Some("huddle-1".into()),
                conversation_url: Some(conv_url),
                is_meeting: false,
                tenant_id: None,
                organizer_id: None,
                reply_chain_message_id: None,
            };
            let (tx, mut rx) = watch::channel(ObserverSnapshot {
                thread_id: target.thread_id.clone(),
                call_id: target.call_id.clone(),
                participants: Vec::new(),
                recording: false,
                phase: ObserverPhase::Connecting,
                rate_limited: false,
            });
            let (done_tx, done_rx) = watch::channel(false);
            let handle = tokio::spawn(run_observer(
                target.conversation_url.clone().unwrap(),
                transport,
                subscription,
                key,
                callbacks.clone(),
                identity,
                target,
                tx,
                done_tx,
            ));

            // Wait for initial roster
            rx.changed().await.unwrap();
            let snap = rx.borrow().clone();
            assert_eq!(snap.phase, ObserverPhase::Active);
            assert!(snap.recording);
            let names: Vec<&str> = snap.participants.iter().map(|p| p.display_name.as_str()).collect();
            assert_eq!(names.len(), 2);
            assert!(names.contains(&"Ana Silva"));
            assert!(names.contains(&"Bruno Lima"));

            // Push live Trouter RosterUpdate adding Clara Mendes
            let roster_url = callbacks.link(CallbackKind::RosterUpdate);
            hub.handle_event(TrouterEvent {
                kind: TrouterEventKind::CallSignal,
                payload_json: json!({
                    "url": roster_url,
                    "body": {
                        "type": "Delta",
                        "participants": {
                            "8:orgid:33333333-3333-4333-8333-333333333333": {
                                "details": {"displayName": "Clara Mendes"},
                                "endpoints": {"ep-3": {"call": {"mediaStreams": []}}}
                            }
                        }
                    }
                })
                .to_string(),
            });
            rx.changed().await.unwrap();
            let snap = rx.borrow().clone();
            assert_eq!(snap.participants.len(), 3);
            assert!(snap.participants.iter().any(|p| p.display_name == "Clara Mendes"));

            // Stop observer and verify POST leave with participantId and code 0 was sent
            stop.cancel();
            handle.await.unwrap();
            assert!(*done_rx.borrow(), "done signal must be set when observer exits");
            worker.join().unwrap();
            assert!(saw_leave.load(Ordering::SeqCst), "expected POST {leave_url}");
        });
    }

    #[test]
    fn observer_cancelled_during_subscribe_still_terminates_server_leg() {
        crate::graph::runtime().unwrap().block_on(async {
            let server = Server::http("127.0.0.1:0").unwrap();
            let base = format!("http://{}", server.server_addr());
            let conv_url = format!("{base}/v1/conv/huddle-cancel");
            let saw_leave = Arc::new(AtomicBool::new(false));
            let saw_leave_bg = saw_leave.clone();
            let base_bg = base.clone();
            let (req_arrived_tx, req_arrived_rx) = tokio::sync::oneshot::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();

            let worker = std::thread::spawn(move || {
                let mut req = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                let mut raw = String::new();
                req.as_reader().read_to_string(&mut raw).unwrap();
                let posted: Value = serde_json::from_str(&raw).unwrap();
                let participant_id = posted
                    .pointer("/participants/from/participantId")
                    .and_then(Value::as_str)
                    .unwrap()
                    .to_owned();
                let _ = req_arrived_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                let reply = json!({
                    "sequenceNumber": 1,
                    "conversationController": format!("{base_bg}/v1/conv/huddle-cancel"),
                    "links": {
                        "leave": format!("{base_bg}/v1/conv/huddle-cancel/leave")
                    }
                });
                req.respond(Response::from_string(reply.to_string())).unwrap();

                if let Ok(Some(mut leave_req)) = server.recv_timeout(Duration::from_secs(5)) {
                    assert_eq!(leave_req.method().as_str(), "POST");
                    assert_eq!(leave_req.url(), "/v1/conv/huddle-cancel/leave");
                    let mut leave_raw = String::new();
                    leave_req.as_reader().read_to_string(&mut leave_raw).unwrap();
                    let leave_body: Value = serde_json::from_str(&leave_raw).unwrap();
                    assert_eq!(
                        leave_body.pointer("/participants/from/participantId").and_then(Value::as_str),
                        Some(participant_id.as_str())
                    );
                    assert_eq!(leave_body.pointer("/callTransactionEnd/code"), Some(&json!(0)));
                    saw_leave_bg.store(true, Ordering::SeqCst);
                    let _ = leave_req.respond(Response::empty(200));
                }
            });

            let hub = CallHub::default();
            hub.handle_event(TrouterEvent {
                kind: TrouterEventKind::TransportConnected,
                payload_json: json!({
                    "messagingRoot": "https://fixture.trouter.skype.com/opaque/",
                    "transportEndpointId": "fixture-endpoint",
                    "ttlSeconds": 300
                })
                .to_string(),
            });
            let key = CallKey { generation: 2, id: "obs-cancel".into() };
            let callbacks = hub.context().unwrap().prepare_callbacks(key.clone()).unwrap();
            let subscription = hub.subscribe_observer(key.clone(), callbacks.clone()).unwrap();
            let stop = subscription.stop.clone();

            let identity = LocalParticipant {
                id: "8:orgid:00000000-0000-4000-8000-000000000001".into(),
                display_name: "Self Observer".into(),
                endpoint_id: hub.agent_endpoint(),
                participant_id: native_id(),
                language_id: "pt-BR".into(),
            };
            let transport = CallTransport::fixture(&base);
            let target = ObserveTarget {
                thread_id: "19:squad@thread.v2".into(),
                call_id: Some("huddle-cancel".into()),
                conversation_url: Some(conv_url),
                is_meeting: false,
                tenant_id: None,
                organizer_id: None,
                reply_chain_message_id: None,
            };
            let (tx, _rx) = watch::channel(ObserverSnapshot {
                thread_id: target.thread_id.clone(),
                call_id: target.call_id.clone(),
                participants: Vec::new(),
                recording: false,
                phase: ObserverPhase::Connecting,
                rate_limited: false,
            });
            let (done_tx, done_rx) = watch::channel(false);
            let handle = tokio::spawn(run_observer(
                target.conversation_url.clone().unwrap(),
                transport,
                subscription,
                key,
                callbacks,
                identity,
                target,
                tx,
                done_tx,
            ));

            req_arrived_rx.await.unwrap();
            stop.cancel();
            tokio::time::sleep(Duration::from_millis(20)).await;
            let _ = release_tx.send(());
            handle.await.unwrap();
            assert!(*done_rx.borrow());
            worker.join().unwrap();
            assert!(saw_leave.load(Ordering::SeqCst), "expected compensating POST leave");
        });
    }

    #[test]
    fn observer_reports_rate_limited_on_http_429() {
        crate::graph::runtime().unwrap().block_on(async {
            let server = Server::http("127.0.0.1:0").unwrap();
            let base = format!("http://{}", server.server_addr());
            let conv_url = format!("{base}/v1/conv/huddle-429");

            let worker = std::thread::spawn(move || {
                let req = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                req.respond(Response::empty(429)).unwrap();
            });

            let hub = CallHub::default();
            hub.handle_event(TrouterEvent {
                kind: TrouterEventKind::TransportConnected,
                payload_json: json!({
                    "messagingRoot": "https://fixture.trouter.skype.com/opaque/",
                    "transportEndpointId": "fixture-endpoint",
                    "ttlSeconds": 300
                })
                .to_string(),
            });
            let key = CallKey { generation: 3, id: "obs-429".into() };
            let callbacks = hub.context().unwrap().prepare_callbacks(key.clone()).unwrap();
            let subscription = hub.subscribe_observer(key.clone(), callbacks.clone()).unwrap();

            let identity = LocalParticipant {
                id: "8:orgid:00000000-0000-4000-8000-000000000001".into(),
                display_name: "Self Observer".into(),
                endpoint_id: hub.agent_endpoint(),
                participant_id: native_id(),
                language_id: "pt-BR".into(),
            };
            let transport = CallTransport::fixture(&base);
            let target = ObserveTarget {
                thread_id: "19:squad@thread.v2".into(),
                call_id: Some("huddle-429".into()),
                conversation_url: Some(conv_url),
                is_meeting: false,
                tenant_id: None,
                organizer_id: None,
                reply_chain_message_id: None,
            };
            let (tx, mut rx) = watch::channel(ObserverSnapshot {
                thread_id: target.thread_id.clone(),
                call_id: target.call_id.clone(),
                participants: Vec::new(),
                recording: false,
                phase: ObserverPhase::Connecting,
                rate_limited: false,
            });
            let (done_tx, done_rx) = watch::channel(false);
            let handle = tokio::spawn(run_observer(
                target.conversation_url.clone().unwrap(),
                transport,
                subscription,
                key,
                callbacks,
                identity,
                target,
                tx,
                done_tx,
            ));

            rx.changed().await.unwrap();
            let snap = rx.borrow().clone();
            assert_eq!(snap.phase, ObserverPhase::Failed);
            assert!(snap.rate_limited);
            handle.await.unwrap();
            assert!(*done_rx.borrow());
            worker.join().unwrap();
        });
    }
}
