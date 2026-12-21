//! Live meeting roster from `conversation/rosterUpdate`.
//!
//! The Windows calling bundle builds this as `participants` keyed by MRI,
//! each with `details.displayName` and `endpoints`. A full snapshot uses
//! `type: Full`; every other update only changes the people it names.
//! Media flags follow the stream labels already present in the calling SDP
//! (`audio`, `video`, `applicationsharing-video`). Lobby participants may not
//! have endpoints yet, so an explicit waiting marker preserves them. Names and
//! opaque participant MRIs stay in the UI snapshot and are omitted from Debug.

use serde_json::Value;
use std::collections::BTreeMap;

const CAP: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeetingRole {
    #[default]
    Unknown,
    Attendee,
    Presenter,
    Organizer,
}

impl MeetingRole {
    pub fn can_moderate_hands(self) -> bool {
        matches!(self, Self::Organizer | Self::Presenter)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct RosterFace {
    /// Opaque Teams MRI used only to target a moderation command. Never render
    /// or log this value.
    pub participant_id: String,
    pub label: String,
    pub video_on: bool,
    pub screen_on: bool,
    pub muted: Option<bool>,
    pub is_self: bool,
    pub is_waiting: bool,
    pub admission_known: bool,
    pub has_endpoints: bool,
    pub hand_raised: bool,
    pub hand_rank: Option<u64>,
    pub hand_skin_tone: Option<u8>,
    pub meeting_role: MeetingRole,
    /// Hidden, bot, or application endpoint. The official client does not put
    /// these on the gallery or in the people list.
    pub service: bool,
}

impl std::fmt::Debug for RosterFace {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RosterFace")
            .field("video_on", &self.video_on)
            .field("screen_on", &self.screen_on)
            .field("muted", &self.muted)
            .field("is_self", &self.is_self)
            .field("is_waiting", &self.is_waiting)
            .field("admission_known", &self.admission_known)
            .field("has_endpoints", &self.has_endpoints)
            .field("hand_raised", &self.hand_raised)
            .field("hand_rank", &self.hand_rank)
            .field("hand_skin_tone", &self.hand_skin_tone)
            .field("meeting_role", &self.meeting_role)
            .field("service", &self.service)
            .finish()
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct HandState {
    raised: bool,
    rank: Option<u64>,
    state_id: Option<String>,
    skin_tone: Option<u8>,
}

#[derive(Clone, PartialEq, Eq)]
struct Person {
    id: String,
    label: String,
    version: Option<u64>,
    audio_msis: Vec<u32>,
    #[cfg(feature = "libwebrtc-av")]
    video_msi: Option<u32>,
    #[cfg(feature = "libwebrtc-av")]
    screen_msi: Option<u32>,
    video_on: bool,
    screen_on: bool,
    muted: Option<bool>,
    is_self: bool,
    is_waiting: Option<bool>,
    has_endpoints: bool,
    hand: HandState,
    meeting_role: MeetingRole,
    service: bool,
}

pub struct Roster {
    self_mri: String,
    people: Vec<Person>,
    endpoints: BTreeMap<(String, String), Endpoint>,
    /// Highest `version` observed when a participant left (`state: "inactive"`),
    /// matching Teams `tombstoneSequence` so out-of-order older deltas cannot
    /// resurrect a departed participant.
    tombstones: BTreeMap<String, u64>,
    /// `(participant id, state id)` pairs already lowered. The calling service
    /// often echoes the same `raiseHands` state once more after `removeState`.
    /// That echo must not put the hand back in the queue. A new state id does.
    dismissed_hands: Vec<(String, String)>,
}

impl Roster {
    pub fn new(self_mri: String) -> Self {
        Self {
            self_mri,
            people: Vec::new(),
            endpoints: BTreeMap::new(),
            tombstones: BTreeMap::new(),
            dismissed_hands: Vec::new(),
        }
    }

    /// Local raise succeeded. Show the hand at the back of the queue until the
    /// server rank arrives, and forget any earlier lower of this participant.
    pub(crate) fn note_own_hand_raised(&mut self, state_id: Option<String>) {
        let Some(person) = self.people.iter_mut().find(|person| person.is_self) else {
            return;
        };
        let id = person.id.clone();
        self.dismissed_hands.retain(|(participant, _)| !participant.eq_ignore_ascii_case(&id));
        person.hand.raised = true;
        person.hand.rank = None;
        if state_id.is_some() {
            person.hand.state_id = state_id;
        }
    }

    pub(crate) fn note_self_hand_lowered(&mut self) {
        let Some(id) = self.people.iter().find(|person| person.is_self).map(|person| person.id.clone()) else {
            return;
        };
        self.note_hand_lowered(Some(&id));
    }

    pub(crate) fn note_hand_lowered(&mut self, participant_id: Option<&str>) {
        let dismissed: Vec<(String, String)> = self
            .people
            .iter()
            .filter(|person| match participant_id {
                Some(id) => person.id.eq_ignore_ascii_case(id),
                None => true,
            })
            .filter(|person| person.hand.raised)
            .filter_map(|person| person.hand.state_id.clone().map(|state_id| (person.id.clone(), state_id)))
            .collect();
        for pair in dismissed {
            self.remember_dismissed(pair);
        }
        for person in &mut self.people {
            let matches = match participant_id {
                Some(id) => person.id.eq_ignore_ascii_case(id),
                None => true,
            };
            if matches {
                person.hand = HandState::default();
            }
        }
    }

    fn remember_dismissed(&mut self, pair: (String, String)) {
        self.dismissed_hands.retain(|existing| existing != &pair);
        self.dismissed_hands.push(pair);
        if self.dismissed_hands.len() > 64 {
            self.dismissed_hands.drain(0..self.dismissed_hands.len() - 64);
        }
    }

    fn hand_is_dismissed(&self, participant_id: &str, state_id: &str) -> bool {
        self.dismissed_hands.iter().any(|(participant, dismissed)| {
            participant.eq_ignore_ascii_case(participant_id) && dismissed == state_id
        })
    }

    pub fn apply(&mut self, body: &Value) -> bool {
        let Some(root) = roster_root(body) else {
            return false;
        };
        let before = (self.people.clone(), self.endpoints.clone());
        self.apply_endpoints(root);
        apply_root(self, root);
        self.people != before.0 || self.endpoints != before.1
    }

    pub fn faces(&self) -> Vec<RosterFace> {
        self.people
            .iter()
            .map(|person| RosterFace {
                participant_id: person.id.clone(),
                label: person.label.clone(),
                video_on: person.video_on,
                screen_on: person.screen_on,
                muted: person.muted,
                is_self: person.is_self,
                is_waiting: person.is_waiting == Some(true),
                admission_known: person.is_waiting.is_some(),
                has_endpoints: person.has_endpoints,
                hand_raised: person.hand.raised,
                hand_rank: person.hand.rank,
                hand_skin_tone: person.hand.skin_tone,
                meeting_role: person.meeting_role,
                service: person.service,
            })
            .collect()
    }

    pub(crate) fn self_hand_state(&self) -> (bool, Option<String>) {
        self.people
            .iter()
            .find(|person| person.is_self)
            .map(|person| (person.hand.raised, person.hand.state_id.clone()))
            .unwrap_or((false, None))
    }

    pub(crate) fn participant_hand_state_id(&self, participant_id: &str) -> Option<String> {
        self.people
            .iter()
            .find(|person| person.id.eq_ignore_ascii_case(participant_id) && person.hand.raised)
            .and_then(|person| person.hand.state_id.clone())
    }

    pub(crate) fn self_can_moderate_hands(&self) -> bool {
        self.people
            .iter()
            .find(|person| person.is_self)
            .is_some_and(|person| person.meeting_role.can_moderate_hands())
    }

    pub(crate) fn resolve_sender(
        &self,
        participant_id: &str,
        endpoint_participant_id: Option<&str>,
    ) -> (String, String) {
        if let Some(person) = self
            .people
            .iter()
            .find(|person| !participant_id.is_empty() && person.id.eq_ignore_ascii_case(participant_id))
        {
            return (person.id.clone(), person.label.clone());
        }
        if let Some(leg) = endpoint_participant_id {
            if let Some(((mri, _), _)) = self
                .endpoints
                .iter()
                .find(|(_, endpoint)| !endpoint.participant.is_empty() && endpoint.participant == leg)
            {
                let label = self
                    .people
                    .iter()
                    .find(|person| person.id.eq_ignore_ascii_case(mri))
                    .map(|person| person.label.clone())
                    .unwrap_or_default();
                return (mri.clone(), label);
            }
        }
        (participant_id.to_owned(), String::new())
    }
    /// Resolves a Teams audio MSI (reported in RTP CSRC headers) to an active,
    /// non-muted remote participant in the call.
    pub(crate) fn participant_for_audio_msi(&self, msi: u32) -> Option<&str> {
        self.people
            .iter()
            .find(|person| {
                !person.is_self
                    && !person.service
                    && person.is_waiting != Some(true)
                    && person.muted != Some(true)
                    && person.audio_msis.contains(&msi)
            })
            .map(|person| person.id.as_str())
    }

    /// For 1:1 calls where audio packets carry only an SSRC (no CSRC list),
    /// returns the sole in-call remote participant when they are not muted.
    pub(crate) fn sole_remote_unmuted_participant(&self) -> Option<&str> {
        let mut remotes = self
            .people
            .iter()
            .filter(|person| !person.is_self && !person.service && person.is_waiting != Some(true));
        let only = remotes.next()?;
        if remotes.next().is_some() || only.muted == Some(true) {
            return None;
        }
        Some(only.id.as_str())
    }

    #[cfg(feature = "libwebrtc-av")]
    pub(crate) fn first_remote_video_source(&self) -> Option<u32> {
        self.people.iter().filter(|person| !person.is_self && person.video_on)
            .find_map(|person| person.video_msi)
    }
    #[cfg(feature = "libwebrtc-av")]
    pub(crate) fn remote_video_sources(&self) -> Vec<(String, u32)> {
        self.people
            .iter()
            .filter(|person| !person.is_self && person.is_waiting != Some(true) && person.video_on)
            .filter_map(|person| person.video_msi.map(|msi| (person.id.clone(), msi)))
            .collect()
    }
    #[cfg(feature = "libwebrtc-av")]
    pub(crate) fn first_remote_screen_source(&self) -> Option<u32> {
        self.people.iter().filter(|person| !person.is_self && person.screen_on)
            .find_map(|person| person.screen_msi)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Admission { #[default] Unknown, InCall, Lobby }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EndpointAudio {
    pub admission: Admission,
    pub server_muted: Option<bool>,
    pub version: Option<u64>,
}
#[derive(Clone, Default, PartialEq, Eq)]
struct Endpoint {
    participant: String,
    audio: EndpointAudio,
}
impl Roster {
    fn apply_endpoints(&mut self, root: &Value) {
        let Some(people) = root.get("participants").and_then(Value::as_object) else { return; };
        let full = root.get("type").and_then(Value::as_str).is_some_and(|s|s.eq_ignore_ascii_case("full"));
        let previous = self.endpoints.clone();
        if full { self.endpoints.clear(); }
        for (person, value) in people.iter().take(CAP) {
            if leaves(value) {
                self.endpoints.retain(|(id,_),_|id!=person);
                continue;
            }
            let Some(endpoints) = value.get("endpoints").and_then(Value::as_object) else { continue; };
            for (id, value) in endpoints.iter().take(16) {
                let key = (person.clone(), id.clone());
                if value.is_null() { self.endpoints.remove(&key); continue; }
                let mut endpoint = previous.get(&key).cloned().unwrap_or_default();
                if let Some(participant) = value.get("participantId").and_then(Value::as_str) {
                    if !endpoint.participant.is_empty() && endpoint.participant != participant { endpoint = Endpoint::default(); }
                    endpoint.participant = participant.into();
                }
                if value.get("lobby").is_some_and(Value::is_object) {
                    endpoint.audio.admission = Admission::Lobby;
                } else if value.get("call").is_some_and(Value::is_object) {
                    endpoint.audio.admission = Admission::InCall;
                }
                if let Some(call) = value.get("call") {
                    let version = call.get("serverMuteVersion").and_then(Value::as_u64);
                    let muted = call.get("mediaStreams").and_then(Value::as_array).and_then(|streams|streams.iter().find(|stream|
                        matches!(stream.get("type").and_then(Value::as_str),Some("audio"|"audio-teleconferencing"))))
                        .and_then(|stream|stream.get("serverMuted")).and_then(Value::as_bool);
                    if let Some(muted) = muted {
                        let newer = match (endpoint.audio.version, version) {
                            (None, _) => true,
                            (Some(old), Some(new)) => new > old,
                            _ => false,
                        };
                        if newer { endpoint.audio.server_muted=Some(muted); endpoint.audio.version=version; }
                    }
                }
                self.endpoints.insert(key, endpoint);
            }
        }
    }
    pub(crate) fn own_audio(&self, endpoint: &str, participant: &str) -> Option<EndpointAudio> {
        self.endpoints.get(&(self.self_mri.clone(),endpoint.into()))
            .filter(|e|!participant.is_empty() && e.participant==participant).map(|e|e.audio)
    }
    pub(crate) fn confirm_unmute(&mut self, endpoint: &str, participant: &str, body: &Value) -> bool {
        let Some(current) = self.endpoints.get_mut(&(self.self_mri.clone(), endpoint.into())) else { return false; };
        if current.participant != participant || current.audio.admission != Admission::InCall { return false; }
        let Some(info) = body.get("muteUnmuteResponse").and_then(|info|info.get(&self.self_mri)).and_then(Value::as_array) else { return false; };
        let Some(entry) = info.iter().find(|entry|entry.get("participantId").and_then(Value::as_str)==Some(participant)) else { return false; };
        let Some(version) = entry.get("serverMuteVersion").and_then(Value::as_u64) else { return false; };
        if entry.get("reason").and_then(Value::as_str)!=Some("success") || current.audio.version.is_none_or(|old|version<=old) { return false; }
        current.audio.server_muted=Some(false);current.audio.version=Some(version);true
    }
}

fn roster_root(body: &Value) -> Option<&Value> {
    for key in ["roster", "rosterUpdate"] {
        if let Some(root) = body.get(key).filter(|root| root.get("participants").is_some()) {
            return Some(root);
        }
    }
    let participants = body.get("participants")?;
    let invitation = participants.get("from").is_some() || participants.get("to").is_some();
    if invitation || !(participants.is_object() || participants.is_array()) {
        return None;
    }
    Some(body)
}

/// Each participant with its ID, from either the keyed or the array shape.
fn participant_entries(root: &Value) -> Vec<(String, &Value)> {
    let entries: Vec<(String, &Value)> = match root.get("participants") {
        Some(Value::Object(map)) => map.iter().map(|(key, value)| (key.clone(), value)).collect(),
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|value| str_field(value, &["id", "mri"]).map(|id| (id, value)))
            .collect(),
        _ => Vec::new(),
    };
    entries
        .into_iter()
        .map(|(key, value)| (str_field(value, &["mri", "id"]).unwrap_or(key), value))
        .collect()
}

fn is_local(id: &str, self_mri: &str) -> bool {
    !self_mri.is_empty() && id.eq_ignore_ascii_case(self_mri)
}

/// The local user's raw entry, in any roster shape `Roster::apply` accepts.
pub(crate) fn local_participant<'a>(body: &'a Value, self_mri: &str) -> Option<&'a Value> {
    participant_entries(roster_root(body)?)
        .into_iter()
        .find(|(id, _)| is_local(id, self_mri))
        .map(|(_, value)| value)
}

fn apply_root(roster: &mut Roster, root: &Value) {
    let full = root
        .get("type")
        .and_then(|kind| kind.as_str())
        .is_some_and(|kind| kind.eq_ignore_ascii_case("full"));
    let mut seen = Vec::new();
    for (id, value) in participant_entries(root) {
        if id.trim().is_empty() {
            continue;
        }
        if leaves(value) {
            if let Some(version) = parse_version(value) {
                if roster.is_stale_participant(&id, version) {
                    continue;
                }
                roster.tombstones.insert(id.to_ascii_lowercase(), version);
            }
            roster.people.retain(|person| person.id != id);
            continue;
        }
        if let Some(version) = parse_version(value) {
            if roster.is_stale_participant(&id, version) {
                if full {
                    seen.push(id.clone());
                }
                continue;
            }
            roster.tombstones.remove(&id.to_ascii_lowercase());
        }
        seen.push(id.clone());
        let parsed = parse_person(&id, value, &roster.self_mri);
        if let Some(current) = roster.people.iter_mut().find(|person| person.id == id) {
            merge(current, parsed, value, full);
        } else if roster.people.len() < CAP {
            roster.people.push(parsed);
        }
        let raised_state = roster
            .people
            .iter()
            .find(|person| person.id == id)
            .filter(|person| person.hand.raised)
            .and_then(|person| person.hand.state_id.clone());
        if let Some(state_id) = raised_state {
            if roster.hand_is_dismissed(&id, &state_id) {
                if let Some(person) = roster.people.iter_mut().find(|person| person.id == id) {
                    person.hand = HandState::default();
                }
            } else {
                roster.dismissed_hands.retain(|(participant, _)| !participant.eq_ignore_ascii_case(&id));
            }
        }
    }
    if full {
        roster.people.retain(|person| seen.contains(&person.id));
    }
}

fn leaves(value: &Value) -> bool {
    if value.is_null() {
        return true;
    }
    let state = str_field(value, &["state", "status"]).unwrap_or_default();
    if ["disconnected", "left", "removed", "terminated", "departed", "inactive"]
        .iter()
        .any(|marker| state.eq_ignore_ascii_case(marker))
    {
        return true;
    }
    // Empty endpoints can mean lobby or pre-media state. Departure requires
    // an explicit terminal state; a later full roster will drop stale entries.
    false
}

fn parse_version(value: &Value) -> Option<u64> {
    value.get("version").and_then(parse_rank).filter(|&v| v > 0)
}

impl Roster {
    fn is_stale_participant(&self, id: &str, version: u64) -> bool {
        let key = id.to_ascii_lowercase();
        if let Some(&tombstone) = self.tombstones.get(&key) {
            if version <= tombstone {
                return true;
            }
        }
        if let Some(current) = self.people.iter().find(|p| p.id.eq_ignore_ascii_case(id)) {
            if let Some(current_version) = current.version {
                if version <= current_version {
                    return true;
                }
            }
        }
        false
    }
}

fn parse_person(id: &str, value: &Value, self_mri: &str) -> Person {
    let label = str_field(value, &["displayName", "name"])
        .or_else(|| {
            value
                .get("details")
                .and_then(|details| str_field(details, &["displayName", "name"]))
        })
        .unwrap_or_default();
    let mut person = Person {
        id: id.to_owned(),
        label,
        version: parse_version(value),
        audio_msis: Vec::new(),
        #[cfg(feature = "libwebrtc-av")]
        video_msi: None,
        #[cfg(feature = "libwebrtc-av")]
        screen_msi: None,
        video_on: false,
        screen_on: false,
        muted: None,
        is_self: is_local(id, self_mri),
        is_waiting: admission_state(value),
        has_endpoints: has_nonempty_endpoints(value)
            || value.get("mediaStreams").is_some()
            || value.get("call").is_some(),
        hand: parse_hand_state(value),
        meeting_role: parse_meeting_role(value),
        service: service_participant(id, value),
    };
    let mut endpoints: Vec<&Value> = match value.get("endpoints") {
        Some(Value::Object(map)) => map.values().collect(),
        Some(Value::Array(list)) => list.iter().collect(),
        _ => Vec::new(),
    };
    if value.get("mediaStreams").is_some() || value.get("call").is_some() {
        endpoints.push(value);
    }
    for endpoint in endpoints {
        if endpoint.get("lobby").is_some_and(Value::is_object) {
            person.is_waiting = Some(true);
        } else if endpoint.get("call").is_some_and(Value::is_object)
            && person.is_waiting != Some(true) {
            person.is_waiting = Some(false);
        }
        let streams = endpoint
            .get("call")
            .and_then(|call| call.get("mediaStreams"))
            .or_else(|| endpoint.get("mediaStreams"))
            .and_then(|streams| streams.as_array());
        for stream in streams.into_iter().flatten() {
            let kind = str_field(stream, &["type"])
                .unwrap_or_default()
                .to_ascii_lowercase();
            let Some(msi) = stream.get("sourceId").and_then(as_u32) else {
                continue;
            };
            let direction = str_field(stream, &["direction"])
                .unwrap_or_default()
                .to_ascii_lowercase();
            let server_muted = stream
                .get("serverMuted")
                .and_then(|flag| flag.as_bool())
                .unwrap_or(false);
            let sending = (direction.is_empty() || direction.starts_with("send")) && !server_muted;
            match kind.as_str() {
                "audio" | "main-audio" => {
                    if !person.audio_msis.contains(&msi) {
                        person.audio_msis.push(msi);
                    }
                }
                "video" if !person.video_on || sending => {
                    person.video_on = sending;
                    #[cfg(feature = "libwebrtc-av")]
                    { person.video_msi = sending.then_some(msi); }
                },
                "applicationsharing-video" if !person.screen_on || sending => {
                    person.screen_on = sending;
                    #[cfg(feature = "libwebrtc-av")]
                    { person.screen_msi = sending.then_some(msi); }
                }
                _ => {}
            }
        }
        if person.muted.is_none() {
            person.muted = endpoint
                .get("endpointState")
                .and_then(|state| state.get("state"))
                .and_then(|state| state.get("isMuted"))
                .and_then(|flag| flag.as_bool())
                .or_else(|| {
                    endpoint
                        .get("endpointMetadata")
                        .and_then(|metadata| metadata.get("isMicrophoneOn"))
                        .and_then(|flag| flag.as_bool())
                        .map(|on| !on)
                });
        }
    }
    person
}

fn merge(current: &mut Person, incoming: Person, value: &Value, full: bool) {
    if !incoming.label.is_empty() {
        current.label = incoming.label;
    }
    let has_media = value.get("endpoints").is_some() || value.get("mediaStreams").is_some();
    if has_media {
        if full || !incoming.audio_msis.is_empty() {
            current.audio_msis = incoming.audio_msis;
        }
        current.video_on = incoming.video_on;
        #[cfg(feature = "libwebrtc-av")]
        { current.video_msi = incoming.video_msi; current.screen_msi = incoming.screen_msi; }
        current.screen_on = incoming.screen_on;
        current.has_endpoints = incoming.has_endpoints;
    }
    if incoming.muted.is_some() {
        current.muted = incoming.muted;
    }
    current.is_self = incoming.is_self;
    if incoming.is_waiting.is_some() {
        current.is_waiting = incoming.is_waiting;
    }
    if incoming.version.is_some() {
        current.version = incoming.version;
    }
    if is_complete_participant_record(value, full) {
        // In Teams Delta rosters, each participant entry with `version`, `state`,
        // or both `details` + `endpoints` is a full participant snapshot
        // (`Oo.fromRoster` in `calling-pluginless`): omitting `publishedStates`
        // there means the participant currently has no published states (hand
        // lowered). Minimal partial patches without those markers keep the hand.
        current.hand = incoming.hand;
    }
    if incoming.meeting_role != MeetingRole::Unknown {
        current.meeting_role = incoming.meeting_role;
    }
    if incoming.service {
        current.service = true;
    }
}

/// Recording, transcription, and Copilot show up in `rosterUpdate` without a
/// person the gallery should draw. The Windows client skips `details.hidden`,
/// application/bot types, and `28:` MRIs.
fn service_participant(id: &str, value: &Value) -> bool {
    if id.trim().starts_with("28:") {
        return true;
    }
    if bool_field(value, "hidden") == Some(true) {
        return true;
    }
    if value
        .get("details")
        .and_then(|details| bool_field(details, "hidden"))
        == Some(true)
    {
        return true;
    }
    let kind = str_field(value, &["participantType"])
        .or_else(|| {
            value
                .get("details")
                .and_then(|details| str_field(details, &["participantType"]))
        })
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(kind.as_str(), "application" | "bot" | "server")
}

fn is_complete_participant_record(value: &Value, full: bool) -> bool {
    full || has_published_states_field(value)
        || value.get("version").is_some()
        || value.get("state").is_some()
        || (value.get("details").is_some() && value.get("endpoints").is_some())
}

fn has_published_states_field(value: &Value) -> bool {
    if value.get("publishedStates").is_some() {
        return true;
    }
    match value.get("endpoints") {
        Some(Value::Object(map)) => map.values().any(|ep| ep.get("publishedStates").is_some()),
        Some(Value::Array(list)) => list.iter().any(|ep| ep.get("publishedStates").is_some()),
        _ => false,
    }
}

fn parse_hand_state(value: &Value) -> HandState {
    if let Some(found) = value.get("publishedStates").and_then(extract_raise_hand_state) {
        return found;
    }
    let endpoints: Vec<&Value> = match value.get("endpoints") {
        Some(Value::Object(map)) => map.values().collect(),
        Some(Value::Array(list)) => list.iter().collect(),
        _ => Vec::new(),
    };
    for endpoint in endpoints {
        if let Some(found) = endpoint.get("publishedStates").and_then(extract_raise_hand_state) {
            return found;
        }
    }
    HandState::default()
}

fn is_raise_hand_type(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "raisehands" | "raisehand" | "raisedhand"
    )
}

fn valid_state_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 256 || trimmed.chars().any(char::is_control) {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Queue order is `typeRank` (the official roster sorts by that number).
/// The service sends it as a JSON number or as a decimal string.
fn parse_rank(value: &Value) -> Option<u64> {
    if let Some(rank) = value.as_u64() {
        return Some(rank);
    }
    if let Some(rank) = value.as_i64().filter(|rank| *rank >= 0) {
        return Some(rank as u64);
    }
    if let Some(rank) = value.as_f64() {
        if rank.is_finite() && rank >= 0.0 && rank <= u64::MAX as f64 {
            return Some(rank.floor() as u64);
        }
    }
    let text = value.as_str()?.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn rank_of(entry: &Value) -> Option<u64> {
    entry
        .get("typeRank")
        .and_then(parse_rank)
        .or_else(|| entry.get("order").and_then(parse_rank))
        .or_else(|| {
            entry.get("content").and_then(|content| match content {
                Value::Object(map) => map.get("typeRank").or_else(|| map.get("order")).and_then(parse_rank),
                Value::String(raw) => serde_json::from_str::<Value>(raw).ok().as_ref().and_then(|parsed| {
                    parsed.get("typeRank").or_else(|| parsed.get("order")).and_then(parse_rank)
                }),
                _ => None,
            })
        })
}

fn prefer_earlier_hand(current: Option<HandState>, candidate: HandState) -> HandState {
    match current {
        None => candidate,
        Some(current) => match (current.rank, candidate.rank) {
            (None, Some(_)) => candidate,
            (Some(current_rank), Some(candidate_rank)) if candidate_rank < current_rank => candidate,
            _ => current,
        },
    }
}

fn extract_raise_hand_state(published_states: &Value) -> Option<HandState> {
    let entries: Vec<(Option<&str>, &Value)> = match published_states {
        Value::Array(list) => list.iter().map(|entry| (None, entry)).collect(),
        Value::Object(map) => map.iter().map(|(key, entry)| (Some(key.as_str()), entry)).collect(),
        _ => return None,
    };
    let mut best = None;
    for (key, entry) in entries.into_iter().take(64) {
        if entry.is_null() {
            continue;
        }
        let state_type = entry
            .get("stateType")
            .or_else(|| entry.get("type"))
            .and_then(Value::as_str);
        if !state_type.is_some_and(is_raise_hand_type) {
            continue;
        }
        let state_id = entry
            .get("stateId")
            .and_then(Value::as_str)
            .and_then(valid_state_id)
            .or_else(|| key.and_then(valid_state_id));
        // The Windows client only counts a raise that has a state id.
        if state_id.is_none() {
            continue;
        }
        let skin_tone = entry.get("content").and_then(parse_hand_content_skin_tone);
        best = Some(prefer_earlier_hand(
            best,
            HandState {
                raised: true,
                rank: rank_of(entry),
                state_id,
                skin_tone,
            },
        ));
    }
    best
}

fn parse_hand_content_skin_tone(content: &Value) -> Option<u8> {
    match content {
        Value::Object(map) => map
            .get("skinTone")
            .and_then(crate::call_reactions::parse_skin_tone_value),
        Value::String(raw) => serde_json::from_str::<Value>(raw)
            .ok()
            .and_then(|parsed| parsed.get("skinTone").and_then(crate::call_reactions::parse_skin_tone_value)),
        _ => None,
    }
}

fn parse_meeting_role(value: &Value) -> MeetingRole {
    let parse_one = |s: &str| match s.trim().to_ascii_lowercase().as_str() {
        "organizer" => MeetingRole::Organizer,
        "presenter" | "producer" | "coorganizer" | "co-organizer" => MeetingRole::Presenter,
        "attendee" | "guest" => MeetingRole::Attendee,
        _ => MeetingRole::Unknown,
    };
    let mut best = value
        .get("meetingRole")
        .or_else(|| value.get("role"))
        .and_then(Value::as_str)
        .map(parse_one)
        .unwrap_or(MeetingRole::Unknown);
    if let Some(roles) = value.get("meetingRoles").and_then(Value::as_array) {
        for role in roles.iter().filter_map(Value::as_str) {
            let parsed = parse_one(role);
            if role_precedence(parsed) > role_precedence(best) {
                best = parsed;
            }
        }
    }
    best
}

fn role_precedence(role: MeetingRole) -> u8 {
    match role {
        MeetingRole::Unknown => 0,
        MeetingRole::Attendee => 1,
        MeetingRole::Presenter => 2,
        MeetingRole::Organizer => 3,
    }
}

/// Read only explicit lobby/admission markers. Ordinary roster membership or
/// missing media is not enough to infer that a person is waiting.
fn admission_state(value: &Value) -> Option<bool> {
    let mut explicitly_not_waiting = false;
    for key in ["isWaitingInLobby", "waitingInLobby", "isInLobby", "inLobby", "isWaiting", "waiting"] {
        if let Some(waiting) = bool_field(value, key) {
            if waiting {
                return Some(true);
            }
            explicitly_not_waiting = true;
        }
    }
    for key in ["admissionState", "admissionStatus", "lobbyState", "lobbyStatus", "participantState", "state", "status"] {
        if let Some(candidate) = field(value, key) {
            if let Some(state) = state_value(candidate) {
                if state {
                    return Some(true);
                }
                explicitly_not_waiting = true;
            }
        }
    }
    if let Some(details) = field(value, "details") {
        match admission_state(details) {
            Some(true) => return Some(true),
            Some(false) => explicitly_not_waiting = true,
            None => {}
        }
    }
    explicitly_not_waiting.then_some(false)
}

fn state_value(value: &Value) -> Option<bool> {
    let state = match value {
        Value::String(state) => state,
        Value::Object(_) => {
            let mut explicitly_not_waiting = false;
            for key in ["isWaitingInLobby", "waitingInLobby", "isInLobby", "inLobby", "isWaiting", "waiting"] {
                if let Some(waiting) = bool_field(value, key) {
                    if waiting {
                        return Some(true);
                    }
                    explicitly_not_waiting = true;
                }
            }
            for key in ["admissionState", "admissionStatus", "lobbyState", "lobbyStatus", "participantState", "state", "status", "name", "value"] {
                if let Some(candidate) = field(value, key) {
                    if let Some(state) = state_value(candidate) {
                        if state {
                            return Some(true);
                        }
                        explicitly_not_waiting = true;
                    }
                }
            }
            return explicitly_not_waiting.then_some(false);
        }
        _ => return None,
    };
    let normalized: String = state
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match normalized.as_str() {
        "waiting" | "waitinginlobby" | "inlobby" | "lobby" | "pendingadmission"
        | "awaitingadmission" | "waitingforadmission" => Some(true),
        "connected" | "inmeeting" | "admitted" | "joined" | "active" | "inconference" => {
            Some(false)
        }
        _ => None,
    }
}

fn has_nonempty_endpoints(value: &Value) -> bool {
    match field(value, "endpoints") {
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Array(list)) => !list.is_empty(),
        _ => false,
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .as_object()?
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value)
}

fn bool_field(value: &Value, key: &str) -> Option<bool> {
    field(value, key).and_then(Value::as_bool)
}

fn str_field(value: &Value, keys: &[&str]) -> Option<String> {
    let object = value.as_object()?;
    for key in keys {
        if let Some(text) = object
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .and_then(|(_, value)| value.as_str())
        {
            return Some(text.to_owned());
        }
    }
    None
}

fn as_u32(value: &Value) -> Option<u32> {
    match value {
        Value::Number(number) => number.as_u64().and_then(|value| u32::try_from(value).ok()),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "libwebrtc-av")]
    #[test]
    fn remote_video_source_tracks_roster_updates_and_ignores_self() {
        let mut roster = Roster::new("self".into());
        assert!(roster.apply(&serde_json::json!({"participants":{
            "self":{"endpoints":{"one":{"call":{"mediaStreams":[{"type":"video","sourceId":10,"direction":"sendrecv"}]}}}},
            "remote":{"endpoints":{"two":{"call":{"mediaStreams":[{"type":"video","sourceId":42,"direction":"sendonly"}]}}}}
        }})));
        assert_eq!(roster.first_remote_video_source(), Some(42));
        assert!(roster.apply(&serde_json::json!({"participants":{
            "remote":{"endpoints":{"two":{"call":{"mediaStreams":[{"type":"video","sourceId":42,"direction":"recvonly"}]}}}}
        }})));
        assert_eq!(roster.first_remote_video_source(), None);
        assert!(roster.apply(&serde_json::json!({"participants":{
            "remote":{"endpoints":{"two":{"call":{"mediaStreams":[{"type":"applicationsharing-video","sourceId":77,"direction":"sendonly"}]}}}}
        }})));
        assert_eq!(roster.first_remote_screen_source(), Some(77));
    }

    #[test]
    fn full_roster_then_delta_keeps_names_and_drops_who_left() {
        let mut roster = Roster::new("8:orgid:me".into());
        let full = serde_json::json!({
            "participants": {
                "8:orgid:me": {"displayName": "Me", "endpoints": {"e0": {"call": {"mediaStreams": [
                    {"type": "audio", "sourceId": 10, "direction": "sendrecv"},
                    {"type": "video", "sourceId": 11, "direction": "sendrecv"}]}}}},
                "8:orgid:ann": {"displayName": "Ann Baker", "endpoints": {"e1": {
                    "call": {"mediaStreams": [
                        {"type": "audio", "sourceId": "20", "direction": "sendrecv"},
                        {"type": "video", "sourceId": "21", "direction": "sendrecv"},
                        {"type": "applicationsharing-video", "sourceId": 22, "direction": "recvonly"}]},
                    "endpointState": {"state": {"isMuted": true}}}}},
                "8:orgid:bob": {"displayName": "Bob Carter", "endpoints": {"e2": {"call": {"mediaStreams": [
                    {"type": "audio", "sourceId": 30, "direction": "sendrecv"},
                    {"type": "video", "sourceId": 31, "direction": "recvonly"}]}}}}
            },
            "type": "Full"
        });
        assert!(roster.apply(&full));
        let faces = roster.faces();
        assert_eq!(faces.len(), 3);
        let ann = faces.iter().find(|face| face.label == "Ann Baker").unwrap();
        assert!(ann.video_on);
        assert!(!ann.screen_on);
        assert_eq!(ann.muted, Some(true));
        assert!(!ann.is_self);
        let bob = faces.iter().find(|face| face.label == "Bob Carter").unwrap();
        assert!(!bob.video_on);
        assert!(faces.iter().any(|face| face.is_self && face.label == "Me"));

        let delta = serde_json::json!({
            "rosterUpdate": {
                "participants": [
                    {"id": "8:orgid:ann", "endpoints": [{"call": {"mediaStreams": [
                        {"type": "video", "sourceId": 21, "direction": "recvonly"}]}}]},
                    {"id": "8:orgid:bob", "state": "disconnected"},
                    {"id": "8:orgid:cara", "displayName": "Cara Diaz", "endpoints": [{"mediaStreams": [
                        {"type": "video", "sourceId": 41, "direction": "sendonly"}]}]}
                ],
                "type": "Delta"
            }
        });
        assert!(roster.apply(&delta));
        let faces = roster.faces();
        assert!(faces.iter().all(|face| face.label != "Bob Carter"));
        let ann = faces.iter().find(|face| face.label == "Ann Baker").unwrap();
        assert!(!ann.video_on);
        assert_eq!(ann.muted, Some(true));
        let cara = faces.iter().find(|face| face.label == "Cara Diaz").unwrap();
        assert!(cara.video_on);
        assert_eq!(faces.len(), 3);
    }

    #[test]
    fn invitation_participants_are_not_a_roster() {
        let mut roster = Roster::new("8:orgid:me".into());
        let invitation = serde_json::json!({
            "participants": {"from": {"displayName": "Ana"}, "to": [{"displayName": "Bruno"}]}
        });
        assert!(!roster.apply(&invitation));
        assert!(roster.faces().is_empty());
    }

    #[test]
    fn windows_acceptance_roster_uses_details_display_name() {
        let mut roster = Roster::new("8:orgid:me".into());
        let body = serde_json::json!({
            "type": "MultiPartyEndpoint",
            "participants": {
                "8:orgid:ann": {
                    "details": {"id": "8:orgid:ann", "displayName": "Ann Baker"},
                    "endpoints": {"e1": {"call": {}, "contentSharing": {}}}
                }
            }
        });
        assert!(roster.apply(&body));
        let faces = roster.faces();
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].label, "Ann Baker");
        assert!(!faces[0].video_on);
        assert!(!faces[0].service);
    }

    #[test]
    fn hidden_bots_and_applications_are_service_participants() {
        let mut roster = Roster::new("8:orgid:me".into());
        assert!(roster.apply(&serde_json::json!({
            "type": "Full",
            "participants": {
                "8:orgid:ann": {"details": {"displayName": "Ann Baker"}},
                "8:orgid:recorder": {"details": {"displayName": "Recording", "hidden": true}},
                "28:orgid:copilot": {"details": {"displayName": "Copilot"}},
                "8:orgid:app": {"details": {"participantType": "application"}},
                "8:orgid:guest": {"details": {"displayName": "", "participantType": "anonymous"}}
            }
        })));
        let faces = roster.faces();
        let service = |label: &str| faces.iter().find(|face| face.label == label).map(|face| face.service);
        assert_eq!(service("Ann Baker"), Some(false));
        assert_eq!(service("Recording"), Some(true));
        assert_eq!(service("Copilot"), Some(true));
        assert!(faces.iter().any(|face| face.participant_id == "8:orgid:app" && face.service && face.label.is_empty()));
        assert!(faces.iter().any(|face| face.participant_id == "8:orgid:guest" && !face.service && face.label.is_empty()));
    }
    #[test]
    fn structural_lobby_survives_partial_updates_and_transitions_to_call() {
        let mut roster = Roster::new("self".into());
        roster.apply(&serde_json::json!({"type":"Full","participants":{
            "peer":{"endpoints":{"phone":{"lobby":{"mediaStreams":[]}}}}
        }}));
        assert!(roster.faces()[0].is_waiting);
        assert!(roster.faces()[0].admission_known);
        roster.apply(&serde_json::json!({"participants":{"peer":{"details":{"displayName":"Peer"}}}}));
        assert!(roster.faces()[0].is_waiting);
        roster.apply(&serde_json::json!({"participants":{"peer":{"endpoints":{"phone":{"call":{"mediaStreams":[]}}}}}}));
        assert!(!roster.faces()[0].is_waiting);
        roster.apply(&serde_json::json!({"participants":{"peer":{"endpoints":{"phone":{"call":{}},"tablet":{"lobby":{}}}}}}));
        assert!(roster.faces()[0].is_waiting);
    }

    #[test]
    fn endpoint_audio_versions_and_unmute_are_bound_to_the_local_device() {
        let mut roster=Roster::new("self".into());
        let update=|version,muted|serde_json::json!({"participants":{"self":{"endpoints":{
            "desktop":{"participantId":"pc","call":{"serverMuteVersion":version,"mediaStreams":[{"type":"audio","serverMuted":muted}]}},
            "phone":{"participantId":"mobile","call":{"serverMuteVersion":100,"mediaStreams":[{"type":"audio","serverMuted":false}]}}
        }}}});
        roster.apply(&update(7,true));
        assert_eq!(roster.own_audio("desktop","pc").unwrap().server_muted,Some(true));
        assert!(roster.own_audio("desktop","mobile").is_none());
        roster.apply(&update(6,false));
        roster.apply(&update(7,false));
        assert_eq!(roster.own_audio("desktop","pc").unwrap().server_muted,Some(true));
        let response=|participant,version,reason|serde_json::json!({"muteUnmuteResponse":{"self":[{"participantId":participant,"serverMuteVersion":version,"reason":reason}]}});
        assert!(!roster.confirm_unmute("desktop","pc",&response("mobile",8,"success")));
        assert!(!roster.confirm_unmute("desktop","pc",&response("pc",7,"success")));
        assert!(!roster.confirm_unmute("desktop","pc",&response("pc",8,"failure")));
        assert!(!roster.confirm_unmute("desktop","pc",&serde_json::Value::Null));
        assert!(roster.confirm_unmute("desktop","pc",&response("pc",8,"success")));
        roster.apply(&update(7,true));
        assert_eq!(roster.own_audio("desktop","pc").unwrap().server_muted,Some(false));
        roster.apply(&serde_json::json!({"participants":{"self":{"details":{"displayName":"Self"}}}}));
        assert_eq!(roster.own_audio("desktop","pc").unwrap().version,Some(8));
        roster.apply(&serde_json::json!({"type":"Full","participants":{}}));
        assert!(roster.own_audio("desktop","pc").is_none());
        roster.apply(&update(1,true));
        assert_eq!(roster.own_audio("desktop","pc").unwrap().version,Some(1));
        roster.apply(&serde_json::json!({"participants":{"self":{"endpoints":{"desktop":null}}}}));
        assert!(roster.own_audio("desktop","pc").is_none());
    }

    #[cfg(feature = "libwebrtc-av")]
    #[test]
    fn remote_video_sources_lists_all_active_in_call_cameras_excluding_self_and_lobby() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "type": "Full",
            "participants": {
                "8:orgid:self": {
                    "details": {"displayName": "Self"},
                    "endpoints": {"e0": {"call": {"mediaStreams": [
                        {"type": "video", "sourceId": 100, "direction": "sendrecv"}
                    ]}}}
                },
                "8:orgid:andre": {
                    "details": {"displayName": "Andre Henrique"},
                    "endpoints": {"e1": {"call": {"mediaStreams": [
                        {"type": "video", "sourceId": 201, "direction": "sendonly"}
                    ]}}}
                },
                "8:orgid:glenda": {
                    "details": {"displayName": "Glenda Elache"},
                    "endpoints": {"e2": {"call": {"mediaStreams": [
                        {"type": "video", "sourceId": 302, "direction": "sendrecv"}
                    ]}}}
                },
                "8:orgid:tiago": {
                    "details": {"displayName": "Tiago"},
                    "endpoints": {"e3": {"call": {"mediaStreams": [
                        {"type": "video", "sourceId": 403, "direction": "recvonly"}
                    ]}}}
                },
                "8:orgid:lobby": {
                    "details": {"displayName": "Waiting"},
                    "endpoints": {"e4": {"lobby": {"mediaStreams": [
                        {"type": "video", "sourceId": 504, "direction": "sendonly"}
                    ]}}}
                }
            }
        }));
        let mut sources = roster.remote_video_sources();
        sources.sort();
        assert_eq!(
            sources,
            vec![
                ("8:orgid:andre".to_owned(), 201),
                ("8:orgid:glenda".to_owned(), 302),
            ]
        );
    }

    #[test]
    fn roster_parses_raised_hands_rank_skin_tone_roles_and_preserves_across_deltas() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "type": "Full",
            "participants": {
                "8:orgid:self": {
                    "details": {"displayName": "Self"},
                    "meetingRole": "presenter",
                    "publishedStates": [
                        {"stateType": "raiseHands", "stateId": "st-self", "typeRank": 2, "content": {"skinTone": 3}}
                    ],
                    "endpoints": {"e0": {"call": {}}}
                },
                "8:orgid:alice": {
                    "details": {"displayName": "Alice"},
                    "meetingRole": "attendee",
                    "publishedStates": {
                        "st-alice": {"stateType": "raiseHands", "stateId": "st-alice", "typeRank": 1, "content": "{\"skinTone\":1}"}
                    },
                    "endpoints": {"e1": {"call": {}}}
                }
            }
        }));
        assert!(roster.self_can_moderate_hands());
        assert_eq!(roster.self_hand_state(), (true, Some("st-self".into())));
        assert_eq!(roster.participant_hand_state_id("8:orgid:alice").as_deref(), Some("st-alice"));
        let faces = roster.faces();
        let alice = faces.iter().find(|f| f.participant_id == "8:orgid:alice").unwrap();
        assert!(alice.hand_raised);
        assert_eq!(alice.hand_rank, Some(1));
        assert_eq!(alice.hand_skin_tone, Some(1));
        assert_eq!(alice.meeting_role, MeetingRole::Attendee);
        let me = faces.iter().find(|f| f.is_self).unwrap();
        assert!(me.hand_raised);
        assert_eq!(me.hand_rank, Some(2));
        assert_eq!(me.hand_skin_tone, Some(3));
        assert_eq!(me.meeting_role, MeetingRole::Presenter);

        // Partial update without publishedStates preserves raised hand and role.
        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": { "details": {"displayName": "Alice Smith"} }
            }
        }));
        let alice = roster.faces().into_iter().find(|f| f.participant_id == "8:orgid:alice").unwrap();
        assert!(alice.hand_raised);
        assert_eq!(alice.hand_rank, Some(1));
        assert_eq!(alice.label, "Alice Smith");

        // Partial update with empty publishedStates clears raised hand.
        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": { "publishedStates": [] }
            }
        }));
        let alice = roster.faces().into_iter().find(|f| f.participant_id == "8:orgid:alice").unwrap();
        assert!(!alice.hand_raised);
        assert_eq!(alice.hand_rank, None);
        assert!(roster.participant_hand_state_id("8:orgid:alice").is_none());
    }

    #[test]
    fn string_type_rank_orders_the_queue_and_a_null_state_clears_it() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "type": "Full",
            "participants": {
                "8:orgid:self": {
                    "details": {"displayName": "Self"},
                    "endpoints": {"e0": {"publishedStates": {
                        "st-self": {"stateType": "raiseHands", "typeRank": "10", "content": {"skinTone": 2}}
                    }}}
                },
                "8:orgid:alice": {
                    "details": {"displayName": "Alice"},
                    "endpoints": {"e1": {"publishedStates": {
                        "st-alice": {"type": "raiseHand", "typeRank": "2", "content": "{\"typeRank\":\"2\",\"skinTone\":1}"}
                    }}}
                }
            }
        }));
        let faces = roster.faces();
        let alice = faces.iter().find(|face| face.participant_id == "8:orgid:alice").unwrap();
        let me = faces.iter().find(|face| face.is_self).unwrap();
        assert_eq!(alice.hand_rank, Some(2));
        assert_eq!(alice.hand_skin_tone, Some(1));
        assert_eq!(me.hand_rank, Some(10));
        assert!(alice.hand_rank.unwrap() < me.hand_rank.unwrap());
        assert_eq!(roster.participant_hand_state_id("8:orgid:alice").as_deref(), Some("st-alice"));

        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": {"endpoints": {"e1": {"publishedStates": {"st-alice": null}}}}
            }
        }));
        let alice = roster.faces().into_iter().find(|face| face.participant_id == "8:orgid:alice").unwrap();
        assert!(!alice.hand_raised);
        assert!(roster.participant_hand_state_id("8:orgid:alice").is_none());
    }

    #[test]
    fn full_roster_without_published_states_clears_a_lowered_hand_and_a_delta_does_not() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": {
                    "details": {"displayName": "Alice"},
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-alice", "typeRank": 1}],
                    "endpoints": {"e1": {"call": {}}}
                }
            }
        }));
        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": {"endpoints": {"e1": {"call": {"mediaStreams": [{"type": "audio", "serverMuted": true}]}}}}
            }
        }));
        assert!(roster.faces().iter().any(|face| face.participant_id == "8:orgid:alice" && face.hand_raised));

        roster.apply(&serde_json::json!({
            "type": "Full",
            "participants": {
                "8:orgid:alice": {
                    "details": {"displayName": "Alice"},
                    "endpoints": {"e1": {"call": {}}}
                }
            }
        }));
        let alice = roster.faces().into_iter().find(|face| face.participant_id == "8:orgid:alice").unwrap();
        assert!(!alice.hand_raised);
    }

    #[test]
    fn a_lowered_state_id_stays_down_when_the_same_id_is_echoed() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": {
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-alice", "typeRank": 1}]
                },
                "8:orgid:self": {
                    "details": {"displayName": "Self"},
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-self", "typeRank": 4}]
                }
            }
        }));
        roster.note_hand_lowered(Some("8:orgid:alice"));
        roster.note_self_hand_lowered();
        assert!(roster.faces().iter().all(|face| !face.hand_raised));

        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": {
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-alice", "typeRank": 1}]
                },
                "8:orgid:self": {
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-self", "typeRank": 4}]
                }
            }
        }));
        assert!(roster.faces().iter().all(|face| !face.hand_raised));

        roster.apply(&serde_json::json!({
            "participants": {
                "8:orgid:alice": {
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-alice-2", "typeRank": "1"}]
                }
            }
        }));
        let alice = roster.faces().into_iter().find(|face| face.participant_id == "8:orgid:alice").unwrap();
        assert!(alice.hand_raised);
        assert_eq!(alice.hand_rank, Some(1));
    }

    #[test]
    fn audio_msi_resolves_only_in_call_unmuted_remote_participants() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "type": "Full",
            "participants": {
                "8:orgid:self": {
                    "details": {"displayName": "Self"},
                    "endpoints": {
                        "ep0": {
                            "call": {"mediaStreams": [{"type": "audio", "sourceId": 100}]},
                            "endpointState": {"state": {"isMuted": false}}
                        }
                    }
                },
                "8:orgid:alice": {
                    "details": {"displayName": "Alice"},
                    "endpoints": {
                        "ep1": {
                            "call": {"mediaStreams": [{"type": "audio", "sourceId": 201}]},
                            "endpointState": {"state": {"isMuted": false}}
                        },
                        "ep2": {
                            "call": {"mediaStreams": [{"type": "audio", "sourceId": "202"}]},
                            "endpointState": {"state": {"isMuted": false}}
                        }
                    }
                },
                "8:orgid:bob": {
                    "details": {"displayName": "Bob"},
                    "endpoints": {
                        "ep3": {
                            "call": {"mediaStreams": [{"type": "audio", "sourceId": 301}]},
                            "endpointState": {"state": {"isMuted": true}}
                        }
                    }
                },
                "8:orgid:lobby": {
                    "details": {"displayName": "Waiting"},
                    "endpoints": {
                        "ep4": {
                            "lobby": {},
                            "mediaStreams": [{"type": "audio", "sourceId": 401}]
                        }
                    }
                },
                "28:recorder": {
                    "details": {"displayName": "Recorder", "hidden": true},
                    "endpoints": {
                        "ep5": {
                            "call": {"mediaStreams": [{"type": "audio", "sourceId": 501}]}
                        }
                    }
                }
            }
        }));
        assert_eq!(roster.participant_for_audio_msi(100), None);
        assert_eq!(roster.participant_for_audio_msi(201), Some("8:orgid:alice"));
        assert_eq!(roster.participant_for_audio_msi(202), Some("8:orgid:alice"));
        assert_eq!(roster.participant_for_audio_msi(301), None);
        assert_eq!(roster.participant_for_audio_msi(401), None);
        assert_eq!(roster.participant_for_audio_msi(501), None);
        assert_eq!(roster.sole_remote_unmuted_participant(), None);

        // Delta mute on Alice stops resolving her MSI immediately.
        roster.apply(&serde_json::json!({
            "type": "Delta",
            "participants": {
                "8:orgid:alice": {
                    "endpoints": {
                        "ep1": {"endpointState": {"state": {"isMuted": true}}}
                    }
                }
            }
        }));
        assert_eq!(roster.participant_for_audio_msi(201), None);
    }

    #[test]
    fn sole_remote_unmuted_participant_works_for_one_to_one_calls() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "type": "Full",
            "participants": {
                "8:orgid:self": {"details": {"displayName": "Self"}, "endpoints": {"e0": {"call": {}}}},
                "8:orgid:peer": {
                    "details": {"displayName": "Peer"},
                    "endpoints": {"e1": {"call": {}, "endpointState": {"state": {"isMuted": false}}}}
                },
                "28:bot": {"details": {"hidden": true}, "endpoints": {"e2": {"call": {}}}}
            }
        }));
        assert_eq!(roster.sole_remote_unmuted_participant(), Some("8:orgid:peer"));

        roster.apply(&serde_json::json!({
            "type": "Delta",
            "participants": {
                "8:orgid:peer": {
                    "endpoints": {"e1": {"endpointState": {"state": {"isMuted": true}}}}
                }
            }
        }));
        assert_eq!(roster.sole_remote_unmuted_participant(), None);
    }

    #[test]
    fn delta_participant_snapshot_omitting_published_states_lowers_hand_and_rejects_stale_versions() {
        let mut roster = Roster::new("8:orgid:self".into());
        roster.apply(&serde_json::json!({
            "type": "Delta",
            "sequenceNumber": 10,
            "participants": {
                "8:orgid:remote-a": {
                    "state": "active",
                    "version": 10,
                    "details": {"displayName": "Remote Participant"},
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-r1", "typeRank": 1}],
                    "endpoints": {"e1": {"call": {}}}
                }
            }
        }));
        assert!(roster.faces().iter().any(|f| f.participant_id == "8:orgid:remote-a" && f.hand_raised));

        // When a remote participant lowers their hand, Teams sends a Delta with the updated full
        // participant object (version 11, state active) and omits `publishedStates`.
        roster.apply(&serde_json::json!({
            "type": "Delta",
            "sequenceNumber": 11,
            "participants": {
                "8:orgid:remote-a": {
                    "state": "active",
                    "version": 11,
                    "details": {"displayName": "Remote Participant"},
                    "endpoints": {"e1": {"call": {}}}
                }
            }
        }));
        let remote = roster.faces().into_iter().find(|f| f.participant_id == "8:orgid:remote-a").unwrap();
        assert!(!remote.hand_raised, "omitted publishedStates on Delta participant snapshot must clear hand");

        // An out-of-order older version (version 10) must not resurrect the lowered hand.
        roster.apply(&serde_json::json!({
            "type": "Delta",
            "sequenceNumber": 10,
            "participants": {
                "8:orgid:remote-a": {
                    "state": "active",
                    "version": 10,
                    "details": {"displayName": "Remote Participant"},
                    "publishedStates": [{"stateType": "raiseHands", "stateId": "st-r1", "typeRank": 1}],
                    "endpoints": {"e1": {"call": {}}}
                }
            }
        }));
        let remote = roster.faces().into_iter().find(|f| f.participant_id == "8:orgid:remote-a").unwrap();
        assert!(!remote.hand_raised, "stale participant version must be ignored");

        // `state: "inactive"` removes the participant and tombstones older versions.
        roster.apply(&serde_json::json!({
            "type": "Delta",
            "sequenceNumber": 12,
            "participants": {
                "8:orgid:remote-a": {
                    "state": "inactive",
                    "version": 12,
                    "details": {"displayName": "Remote Participant"}
                }
            }
        }));
        assert!(roster.faces().iter().all(|f| f.participant_id != "8:orgid:remote-a"));

        // Older active version after departure must not resurrect the participant.
        roster.apply(&serde_json::json!({
            "type": "Delta",
            "sequenceNumber": 11,
            "participants": {
                "8:orgid:remote-a": {
                    "state": "active",
                    "version": 11,
                    "details": {"displayName": "Remote Participant"},
                    "endpoints": {"e1": {"call": {}}}
                }
            }
        }));
        assert!(roster.faces().iter().all(|f| f.participant_id != "8:orgid:remote-a"));
    }
}
