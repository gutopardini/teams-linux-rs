//! Adapters from Better Teams' Rust protocol core into the Iced view models.
//! Chats use the upstream native chat API; team directories use Graph.

use crate::auth::TeamsSession;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
pub use ost::api::{ReactionCount, Reactor};
use std::collections::HashMap;
use std::future::Future;
use std::sync::OnceLock;
use std::time::Duration;
use ureq::Agent;

const GRAPH_ROOT: &str = "https://graph.microsoft.com/v1.0";

#[derive(Clone, Default)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    /// Direct-chat title confirmed by the peer's exact identity.
    pub peer_name_verified: bool,
    pub subtitle: String,
    pub preview: String,
    pub last_message_time: Option<String>,
    /// Ownership is established from the message sender MRI, never its name.
    pub last_message_is_mine: Option<bool>,
    pub person_id: Option<String>,
    pub is_group: bool,
    /// Shared thread metadata from the conversation list, retained for avatars.
    pub group_avatar: crate::avatars::GroupHint,
    pub muted: Option<bool>,
    pub hidden: Option<bool>,
    /// Explicit service marker only; None means this response did not expose it.
    pub unread: Option<bool>,
    /// Active call metadata from `threadProperties.awareness_conversationLiveState` or `activeMeetup`.
    pub active_call: Option<ost::api::ActiveCallInfo>,
    /// True when the latest conversation response included `threadProperties`.
    pub has_thread_properties: bool,
    /// True when the latest conversation response explicitly carried `pinnedItems`.
    pub has_pinned_items_property: bool,
    /// Ordered pinned message IDs from `threadProperties.pinnedItems` or CSA PinBar (newest pinned first).
    pub pinned_message_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonSearchResult {
    pub id: String,
    pub display_name: String,
    pub email: String,
    pub job_title: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessageSearchResult {
    pub message_id: String,
    pub chat_id: String,
    pub team_id: Option<String>,
    pub channel_id: Option<String>,
    pub sender: String,
    pub sender_id: Option<String>,
    pub timestamp: String,
    pub preview: String,
    pub subject: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatSearchFilters {
    pub has_attachment: bool,
    pub mentions_me: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessageSearchPage {
    pub hits: Vec<MessageSearchResult>,
    pub total: Option<i64>,
    pub next_from: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMemberSummary {
    pub mri: String,
    pub person_id: Option<String>,
    pub display_name: String,
    pub role: Option<String>,
}

#[derive(Clone)]
pub struct TeamSummary {
    pub id: String,
    pub name: String,
}

#[derive(Clone)]
pub struct ChannelSummary {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemActivity {
    AddMember {
        initiator_id: Option<String>,
        initiator_name: Option<String>,
        targets: Vec<(String, Option<String>)>,
    },
    RemoveMember {
        initiator_id: Option<String>,
        initiator_name: Option<String>,
        targets: Vec<(String, Option<String>)>,
    },
    TopicUpdate {
        initiator_id: Option<String>,
        initiator_name: Option<String>,
        topic: String,
    },
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct GraphMessage {
    pub id: String,
    pub client_message_id: Option<String>,
    pub timestamp: String,
    pub date: String,
    pub author: String,
    pub author_id: Option<String>,
    pub time: String,
    pub body: String,
    pub rich: Option<std::sync::Arc<crate::message_body::Document>>,
    pub is_mine: bool,
    pub is_deleted: bool,
    pub mentions_me: bool,
    pub quoted_context: Option<crate::quoted_reply::Context>,
    pub quoted_contexts: Vec<crate::quoted_reply::Context>,
    pub images: Vec<crate::images::InlineImage>,
    pub reply_to: Option<String>,
    pub quoted_author: Option<String>,
    pub quoted_body: Option<String>,
    pub forwarded: Option<ForwardedMessagePreview>,
    pub reactions: Vec<ost::api::ReactionCount>,
    pub files: Vec<ost::api::ChatFileRef>,
    pub importance: ost::api::MessageImportance,
    pub edited: bool,
    pub system_activity: Option<SystemActivity>,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct ForwardedMessagePreview {
    pub message_id: Option<String>,
    pub sender_mri: Option<String>,
    pub author_id: Option<String>,
    pub author: Option<String>,
    pub timestamp: Option<String>,
    pub subject: Option<String>,
    pub message_type: Option<String>,
    pub announcement: bool,
    pub deleted: bool,
    pub content: String,
    pub rich: Option<std::sync::Arc<crate::message_body::Document>>,
}

#[derive(Clone)]
pub struct MessagePage {
    pub messages: Vec<GraphMessage>,
    pub before: Option<String>,
}

#[derive(Clone)]
pub struct LoadedChats {
    pub session: TeamsSession,
    pub user_id: String,
    pub user_name: String,
    pub user_email: String,
    pub company_name: String,
    pub chats: Vec<ChatSummary>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnProfile {
    id: String,
    display_name: Option<String>,
    mail: Option<String>,
    user_principal_name: Option<String>,
    company_name: Option<String>,
}

pub const SELF_CHAT_ID: &str = "48:notes";

/// Microsoft Teams stores the official "Chat with yourself" thread as `48:notes`.
pub fn is_self_chat_thread(id: &str) -> bool {
    id.trim().eq_ignore_ascii_case(SELF_CHAT_ID)
}

pub fn self_chat_title(own_name: &str) -> String {
    let name = own_name.trim();
    let you = crate::i18n::tr("You");
    if name.is_empty() {
        you.to_owned()
    } else {
        format!("{name} ({you})")
    }
}

pub fn self_chat_summary(owner: &str, own_name: &str) -> ChatSummary {
    ChatSummary {
        id: SELF_CHAT_ID.to_owned(),
        title: self_chat_title(own_name),
        peer_name_verified: !own_name.trim().is_empty(),
        subtitle: crate::i18n::tr("Chat with yourself").into(),
        preview: "Sem mensagens".into(),
        person_id: crate::avatars::person_id(owner),
        is_group: false,
        group_avatar: Default::default(),
        last_message_time: None,
        last_message_is_mine: None,
        muted: None,
        hidden: Some(false),
        unread: Some(false),
        active_call: None,
        has_thread_properties: false,
        has_pinned_items_property: false,
        pinned_message_ids: Vec::new(),
    }
}

/// Private feeds (48:) are notification/call-log streams, not user chats,
/// except `48:notes` which is the official "Chat with yourself" thread.
pub fn is_private_feed_thread(id: &str) -> bool {
    let trimmed = id.trim();
    trimmed.starts_with("48:") && !is_self_chat_thread(trimmed)
}

/// Order by last message, collapse duplicate thread IDs, and retain the selected
/// user conversation if it fell outside the latest bounded directory snapshot.
pub fn reconcile_chat_directory(
    previous: &[ChatSummary],
    latest: Vec<ChatSummary>,
    selected_id: Option<&str>,
) -> Vec<ChatSummary> {
    let mut indices: HashMap<String, usize> = HashMap::with_capacity(latest.len() + 1);
    let mut chats: Vec<ChatSummary> = Vec::with_capacity(latest.len() + 1);
    for mut chat in latest {
        if chat.id.is_empty() || is_private_feed_thread(&chat.id) {
            continue;
        }
        if !chat.is_group && !chat.peer_name_verified
            && let Some(prior)=previous.iter().find(|prior|prior.id==chat.id && !prior.is_group
                && prior.peer_name_verified && prior.person_id.is_some() && prior.person_id==chat.person_id)
        {
            chat.title=prior.title.clone();chat.peer_name_verified=true;
        }
        if let Some(index) = indices.get(&chat.id).copied() {
            if chat.last_message_time.is_none() {
                chat.last_message_time = chats[index].last_message_time.clone();
            }
            if chat.muted.is_none() {
                chat.muted = chats[index].muted;
            }
            if chat.hidden.is_none() {
                chat.hidden = chats[index].hidden;
            }
            if chat.unread.is_none() {
                chat.unread = chats[index].unread;
            }
            if !chat.has_pinned_items_property && chat.pinned_message_ids.is_empty() {
                chat.pinned_message_ids = chats[index].pinned_message_ids.clone();
            }
            chats[index] = chat;
        } else {
            if chat.muted.is_none() {
                chat.muted = previous
                    .iter()
                    .find(|prior| prior.id == chat.id)
                    .and_then(|prior| prior.muted);
            }
            if chat.hidden.is_none() {
                chat.hidden = previous
                    .iter()
                    .find(|prior| prior.id == chat.id)
                    .and_then(|prior| prior.hidden);
            }
            if chat.unread.is_none() {
                chat.unread = previous
                    .iter()
                    .find(|prior| prior.id == chat.id)
                    .and_then(|prior| prior.unread);
            }
            if !chat.has_pinned_items_property && chat.pinned_message_ids.is_empty() {
                if let Some(prior) = previous.iter().find(|prior| prior.id == chat.id) {
                    chat.pinned_message_ids = prior.pinned_message_ids.clone();
                }
            }
            indices.insert(chat.id.clone(), chats.len());
            chats.push(chat);
        }
    }
    if let Some(selected_id) = selected_id
        && !is_private_feed_thread(selected_id)
        && !indices.contains_key(selected_id)
        && let Some(selected) = previous.iter().find(|chat| chat.id == selected_id)
    {
        indices.insert(selected.id.clone(), chats.len());
        chats.push(selected.clone());
    }
    for hidden in previous.iter().filter(|chat| chat.hidden == Some(true) && !is_private_feed_thread(&chat.id)) {
        if !indices.contains_key(&hidden.id) {
            indices.insert(hidden.id.clone(), chats.len());
            chats.push(hidden.clone());
        }
    }
    let previous_order: HashMap<&str, usize> = previous.iter().enumerate()
        .map(|(index, chat)| (chat.id.as_str(), index)).collect();
    for chat in &mut chats {
        if chat.last_message_time.as_deref().and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok()).is_none() {
            chat.last_message_time = previous.iter().find(|prior| prior.id == chat.id)
                .and_then(|prior| prior.last_message_time.clone());
        }
    }
    // The service may move a thread after a read/property update. Retain prior
    // tie order, then sort solely on actual last-message time, never selection.
    // New entries retain their service-provided slots when no activity time is
    // known. Only restore the relative order of entries seen previously.
    let mut slots: Vec<Option<ChatSummary>> = chats.into_iter().map(Some).collect();
    let mut known = Vec::new();
    for slot in &mut slots {
        if slot.as_ref().is_some_and(|chat| previous_order.contains_key(chat.id.as_str())) {
            known.push(slot.take().unwrap());
        }
    }
    known.sort_by_key(|chat| previous_order[chat.id.as_str()]);
    let mut known = known.into_iter();
    let mut chats: Vec<ChatSummary> = slots.into_iter()
        .map(|slot| slot.unwrap_or_else(|| known.next().unwrap())).collect();
    sort_chats_by_last_message(&mut chats);
    chats
}

pub fn sort_chats_by_last_message(chats: &mut [ChatSummary]) {
    chats.sort_by_cached_key(|chat| std::cmp::Reverse(
        chat.last_message_time.as_deref()
            .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
    ));
}

#[derive(Deserialize)]
struct GraphPage<T> {
    value: Vec<T>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

#[derive(Deserialize)]
struct TeamDto {
    id: String,
    #[serde(rename = "displayName")]
    display_name: String,
}

#[derive(Deserialize)]
struct ChannelDto {
    id: String,
    #[serde(rename = "displayName")]
    display_name: String,
}

#[derive(Deserialize)]
struct PeopleSearchPage {
    #[serde(default)]
    value: Vec<PersonDto>,
}

#[derive(Deserialize)]
struct PersonDto {
    id: Option<String>,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    mail: Option<String>,
    #[serde(rename = "userPrincipalName")]
    user_principal_name: Option<String>,
    #[serde(rename = "jobTitle")]
    job_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreadCreateReply {
    status: u16,
    location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreadMutationReply {
    status: u16,
}

#[derive(Clone, Debug, PartialEq)]
enum ThreadMutation {
    Put(Value),
    Delete,
}

const PEOPLE_SEARCH_LIMIT: usize = 20;
const PEOPLE_SEARCH_MAX_QUERY_CHARS: usize = 100;

fn validate_people_query(query: &str) -> Result<&str, String> {
    let query = query.trim();
    let char_count = query.chars().count();
    if char_count < 2 || char_count > PEOPLE_SEARCH_MAX_QUERY_CHARS {
        return Err("Digite entre 2 e 100 caracteres para pesquisar pessoas.".into());
    }
    if query.chars().any(char::is_control) {
        return Err("A pesquisa contém caracteres inválidos.".into());
    }
    Ok(query)
}

/// Build the Graph people-directory query observed as the Entra ID directory
/// fallback. Query values are OData-escaped and URL-encoded separately.
fn people_search_path(query: &str, limit: usize) -> Result<String, String> {
    let query = validate_people_query(query)?;

    let escaped = query.replace('\'', "''");
    let filter = format!(
        "(startswith(mail,'{escaped}') or startswith(userPrincipalName,'{escaped}') or startswith(displayName,'{escaped}') or startswith(surname,'{escaped}') or startswith(givenName,'{escaped}')) and accountEnabled eq true"
    );
    let mut url = url::Url::parse(&format!("{GRAPH_ROOT}/users"))
        .map_err(|_| "Não foi possível preparar a pesquisa de pessoas.".to_owned())?;
    url.query_pairs_mut()
        .append_pair("$top", &limit.clamp(1, PEOPLE_SEARCH_LIMIT).to_string())
        .append_pair("$filter", &filter)
        .append_pair("$count", "true")
        .append_pair(
            "$select",
            "id,displayName,mail,jobTitle,userPrincipalName",
        );
    // graph_get_consistent joins this path onto the v1.0 root. Keeping the
    // version segment here produces /v1.0/v1.0/users and Graph returns 400.
    Ok(format!("/users?{}", url.query().unwrap_or_default()))
}

/// Build the Microsoft Graph People API query (`GET /v1.0/me/people`), which
/// returns colleagues ranked by M365 communication and org-chart relevance.
fn graph_me_people_path(query: &str, limit: usize) -> Result<String, String> {
    let query = validate_people_query(query)?;
    let sanitized: String = query.chars().filter(|c| *c != '"' && *c != '\\').collect();
    let sanitized = sanitized.trim();
    if sanitized.is_empty() {
        return Err("A pesquisa contém caracteres inválidos.".into());
    }
    let mut url = url::Url::parse(&format!("{GRAPH_ROOT}/me/people"))
        .map_err(|_| "Não foi possível preparar a pesquisa de pessoas.".to_owned())?;
    url.query_pairs_mut()
        .append_pair("$search", &format!("\"{sanitized}\""))
        .append_pair("$top", &limit.clamp(1, PEOPLE_SEARCH_LIMIT).to_string())
        .append_pair(
            "$select",
            "id,displayName,scoredEmailAddresses,userPrincipalName,jobTitle,personType",
        );
    Ok(format!("/me/people?{}", url.query().unwrap_or_default()))
}

/// Build the Teams Middle-Tier 3S suggestions payload recovered from the
/// original Teams desktop (`services-suggestions`, `get3SEntityRequest`).
fn mt_3s_suggestions_body(query: &str, limit: usize, cvid: &str, logical_id: &str) -> Value {
    serde_json::json!({
        "EntityRequests": [
            {
                "Query": {
                    "QueryString": query,
                    "DisplayQueryString": query,
                },
                "EntityType": "People",
                "Size": limit.clamp(1, PEOPLE_SEARCH_LIMIT),
                "Fields": [
                    "Id",
                    "MRI",
                    "DisplayName",
                    "EmailAddresses",
                    "PeopleType",
                    "PeopleSubtype",
                    "UserPrincipalName",
                    "GivenName",
                    "Surname",
                    "CompanyName",
                    "JobTitle",
                    "ImAddress",
                    "ExternalDirectoryObjectId",
                    "Department",
                ],
                "Filter": {
                    "And": [
                        {
                            "Or": [
                                { "Term": { "PeopleType": "Person" } },
                                { "Term": { "PeopleType": "Other" } },
                            ]
                        },
                        {
                            "Or": [
                                { "Term": { "PeopleSubtype": "OrganizationUser" } },
                                { "Term": { "PeopleSubtype": "Guest" } },
                            ]
                        },
                    ]
                },
                "Provenances": ["Mailbox", "Directory"],
                "From": 0,
            }
        ],
        "Scenario": {
            "Name": "peoplepicker.newChat",
        },
        "Cvid": cvid,
        "AppName": "Microsoft Teams",
        "LogicalId": logical_id,
    })
}

fn mt_search_v2_url(middle_tier_root: &str) -> Result<url::Url, String> {
    let base = crate::calendar::native_base(middle_tier_root)?;
    let mut url = base
        .join("beta/users/searchV2")
        .map_err(|_| "Não foi possível preparar a pesquisa de pessoas.".to_owned())?;
    url.query_pairs_mut()
        .append_pair("includeDLs", "false")
        .append_pair("enableGuest", "true")
        .append_pair("includeBots", "false")
        .append_pair("skypeTeamsInfo", "true")
        .append_pair("source", "allTrue");
    Ok(url)
}

fn mt_suggestions_url(middle_tier_root: &str) -> Result<url::Url, String> {
    let base = crate::calendar::native_base(middle_tier_root)?;
    base.join("v1/suggestions")
        .map_err(|_| "Não foi possível preparar a pesquisa de pessoas.".to_owned())
}

fn random_uuid_v4() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

/// Extract `Oid:{oid}@{tid}` from the in-memory AAD JWT payload for Substrate
/// routing (`X-AnchorMailbox`). Never logs or exposes token bytes.
fn anchor_mailbox_from_jwt(jwt: &str) -> Option<String> {
    use base64::Engine as _;
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    let oid = claims.get("oid").and_then(Value::as_str).and_then(crate::avatars::person_id)?;
    let tid = claims.get("tid").and_then(Value::as_str).and_then(crate::avatars::person_id)?;
    Some(format!("Oid:{oid}@{tid}"))
}

fn people_search_http() -> Result<&'static reqwest::Client, String> {
    static HTTP: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(12))
            .pool_idle_timeout(Duration::from_secs(25))
            .tcp_keepalive(Duration::from_secs(15))
            .build()
            .map_err(|_| "Não foi possível iniciar a conexão de pesquisa.".into())
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn non_empty_trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Parse Teams Middle-Tier / Substrate 3S `v1/suggestions` people results,
/// preserving the server's M365 affinity ranking order.
fn parse_3s_suggestions_response(value: &Value) -> Vec<PersonSearchResult> {
    let Some(groups) = value.get("Groups").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut results = Vec::new();
    for group in groups {
        if let Some(kind) = group.get("Type").and_then(Value::as_str) {
            if !kind.eq_ignore_ascii_case("People") {
                continue;
            }
        }
        let Some(suggestions) = group.get("Suggestions").and_then(Value::as_array) else {
            continue;
        };
        for item in suggestions {
            let id = item
                .get("ExternalDirectoryObjectId")
                .and_then(Value::as_str)
                .and_then(crate::avatars::person_id)
                .or_else(|| {
                    item.get("MRI")
                        .and_then(Value::as_str)
                        .and_then(crate::avatars::person_id)
                })
                .or_else(|| {
                    item.get("Id")
                        .and_then(Value::as_str)
                        .and_then(crate::avatars::person_id)
                })
                .or_else(|| {
                    item.get("ImAddress")
                        .and_then(Value::as_str)
                        .and_then(crate::avatars::person_id)
                });
            let Some(id) = id else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let email = item
                .get("EmailAddresses")
                .and_then(Value::as_array)
                .and_then(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .find(|addr| !addr.is_empty())
                        .map(str::to_owned)
                })
                .or_else(|| non_empty_trimmed(item.get("UserPrincipalName").and_then(Value::as_str)))
                .unwrap_or_default();
            let display_name = non_empty_trimmed(item.get("DisplayName").and_then(Value::as_str))
                .or_else(|| non_empty_trimmed(item.get("Text").and_then(Value::as_str)))
                .or_else(|| (!email.is_empty()).then(|| email.clone()));
            let Some(display_name) = display_name else {
                continue;
            };
            results.push(PersonSearchResult {
                id,
                display_name,
                email,
                job_title: non_empty_trimmed(item.get("JobTitle").and_then(Value::as_str)),
            });
        }
    }
    results
}

/// Parse Teams Middle-Tier `beta/users/searchV2` response, preserving the
/// server's Substrate/MT ranking order and skipping bot entries.
fn parse_search_v2_response(value: &Value) -> Vec<PersonSearchResult> {
    let entries = value
        .get("value")
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    let Some(entries) = entries else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut results = Vec::new();
    for item in entries {
        if item
            .pointer("/skypeTeamsInfo/isBot")
            .and_then(Value::as_bool)
            == Some(true)
        {
            continue;
        }
        if item
            .get("mri")
            .and_then(Value::as_str)
            .is_some_and(|mri| mri.starts_with("28:"))
        {
            continue;
        }
        let id = item
            .get("objectId")
            .and_then(Value::as_str)
            .and_then(crate::avatars::person_id)
            .or_else(|| {
                item.get("mri")
                    .and_then(Value::as_str)
                    .and_then(crate::avatars::person_id)
            })
            .or_else(|| {
                item.get("id")
                    .and_then(Value::as_str)
                    .and_then(crate::avatars::person_id)
            });
        let Some(id) = id else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let email = non_empty_trimmed(item.get("email").and_then(Value::as_str))
            .or_else(|| non_empty_trimmed(item.get("mail").and_then(Value::as_str)))
            .or_else(|| non_empty_trimmed(item.get("userPrincipalName").and_then(Value::as_str)))
            .unwrap_or_default();
        let display_name = non_empty_trimmed(item.get("displayName").and_then(Value::as_str))
            .or_else(|| (!email.is_empty()).then(|| email.clone()));
        let Some(display_name) = display_name else {
            continue;
        };
        results.push(PersonSearchResult {
            id,
            display_name,
            email,
            job_title: non_empty_trimmed(item.get("jobTitle").and_then(Value::as_str)),
        });
    }
    results
}

/// Parse Microsoft Graph `/v1.0/me/people` response, preserving M365 relevance
/// ordering and picking the highest-scored email address for each colleague.
fn parse_graph_me_people_response(value: &Value) -> Vec<PersonSearchResult> {
    let Some(entries) = value.get("value").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut results = Vec::new();
    for item in entries {
        if let Some(class) = item.pointer("/personType/class").and_then(Value::as_str) {
            if !class.eq_ignore_ascii_case("Person") {
                continue;
            }
        }
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .and_then(crate::avatars::person_id)
        else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let email = item
            .get("scoredEmailAddresses")
            .and_then(Value::as_array)
            .and_then(|addrs| {
                addrs
                    .iter()
                    .filter_map(|entry| {
                        let addr = non_empty_trimmed(entry.get("address").and_then(Value::as_str))?;
                        let score = entry
                            .get("relevanceScore")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        Some((score, addr))
                    })
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, addr)| addr)
            })
            .or_else(|| non_empty_trimmed(item.get("userPrincipalName").and_then(Value::as_str)))
            .unwrap_or_default();
        let display_name = non_empty_trimmed(item.get("displayName").and_then(Value::as_str))
            .or_else(|| (!email.is_empty()).then(|| email.clone()));
        let Some(display_name) = display_name else {
            continue;
        };
        results.push(PersonSearchResult {
            id,
            display_name,
            email,
            job_title: non_empty_trimmed(item.get("jobTitle").and_then(Value::as_str)),
        });
    }
    results
}

fn status_disables_tier(status: u16) -> bool {
    matches!(status, 401 | 403 | 404 | 405 | 501)
}

fn people_directory_error(error: impl std::fmt::Display) -> String {
    let text = error.to_string();
    if text.contains("HTTP 401") || text.contains("HTTP 403") {
        return "O diretório não autorizou esta pesquisa.".into();
    }
    if text.contains("HTTP ") {
        return "Não foi possível pesquisar pessoas no diretório.".into();
    }
    native_error(text)
}

fn parse_people_search_response(value: &Value) -> Result<Vec<PersonSearchResult>, String> {
    let page = serde_json::from_value::<PeopleSearchPage>(value.clone())
        .map_err(|_| "O diretório retornou uma resposta de pessoas inválida.".to_owned())?;
    let mut seen = std::collections::HashSet::with_capacity(page.value.len());
    Ok(page
        .value
        .into_iter()
        .filter_map(|person| {
            let id = person.id.as_deref().and_then(crate::avatars::person_id)?;
            if !seen.insert(id.clone()) {
                return None;
            }
            let email = person
                .mail
                .filter(|value| !value.trim().is_empty())
                .or(person.user_principal_name)
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_default();
            let display_name = person
                .display_name
                .filter(|value| !value.trim().is_empty())
                .or_else(|| (!email.is_empty()).then(|| email.clone()))?;
            Some(PersonSearchResult {
                id,
                display_name,
                email,
                job_title: person
                    .job_title
                    .filter(|value| !value.trim().is_empty()),
            })
        })
        .collect())
}

async fn search_people_with<F, Fut>(
    query: &str,
    limit: usize,
    get: F,
) -> Result<Vec<PersonSearchResult>, String>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<Value, String>>,
{
    let path = people_search_path(query, limit)?;
    let value = get(path).await?;
    parse_people_search_response(&value)
}

async fn try_mt_3s_suggestions(
    creds: &crate::auth::CalendarCredentials,
    query: &str,
    limit: usize,
) -> Result<Vec<PersonSearchResult>, u16> {
    let url = mt_suggestions_url(&creds.root).map_err(|_| 0u16)?;
    let http = people_search_http().map_err(|_| 0u16)?;
    let cvid = random_uuid_v4();
    let logical_id = random_uuid_v4();
    let req_id = random_uuid_v4();
    let body = mt_3s_suggestions_body(query, limit, &cvid, &logical_id);
    let mut req = http
        .post(url)
        .bearer_auth(&creds.aad)
        .header("X-Skypetoken", &creds.skype)
        .header("x-ms-client-type", "desktop")
        .header("x-ms-client-version", env!("CARGO_PKG_VERSION"))
        .header("Accept", "application/json")
        .header("Content-Type", "application/json;charset=UTF-8")
        .header(
            "X-Client-Flights",
            "EnableSelfSuggestion,TeamsHiddenPeopleDirectorySearch",
        )
        .header("Client-Request-Id", &req_id)
        .header("x-ms-request-id", &req_id)
        .json(&body);
    if let Some(anchor) = anchor_mailbox_from_jwt(&creds.aad) {
        req = req.header("X-AnchorMailbox", anchor);
    }
    let resp = req.send().await.map_err(|_| 0u16)?;
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        return Err(status);
    }
    let json = resp.json::<Value>().await.map_err(|_| 0u16)?;
    Ok(parse_3s_suggestions_response(&json))
}

async fn try_mt_search_v2(
    creds: &crate::auth::CalendarCredentials,
    query: &str,
) -> Result<Vec<PersonSearchResult>, u16> {
    let url = mt_search_v2_url(&creds.root).map_err(|_| 0u16)?;
    let http = people_search_http().map_err(|_| 0u16)?;
    let resp = http
        .post(url)
        .bearer_auth(&creds.aad)
        .header("X-Skypetoken", &creds.skype)
        .header("x-ms-client-type", "desktop")
        .header("x-ms-client-version", env!("CARGO_PKG_VERSION"))
        .header("Accept", "application/json")
        .header("Content-Type", "application/json;charset=UTF-8")
        .body(query.to_owned())
        .send()
        .await
        .map_err(|_| 0u16)?;
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        return Err(status);
    }
    let json = resp.json::<Value>().await.map_err(|_| 0u16)?;
    Ok(parse_search_v2_response(&json))
}

/// Multi-tier people search mirroring the original Teams client:
/// 1. Teams Middle-Tier 3S suggestions (`POST {mt}/v1/suggestions`, Substrate affinity)
/// 2. Teams Middle-Tier `beta/users/searchV2` (Substrate-backed server search)
/// 3. Microsoft Graph `GET /v1.0/me/people` (M365 relevance-ranked)
/// 4. Microsoft Graph `GET /v1.0/users` (Entra ID directory fallback)
async fn search_people_ranked(
    session: &TeamsSession,
    query: &str,
    limit: usize,
) -> Result<(Vec<PersonSearchResult>, bool), String> {
    use std::sync::atomic::Ordering;
    let query = validate_people_query(query)?;
    let hints = session.people_search_hints();

    if let Ok(creds) = session.calendar_credentials() {
        if !hints.mt_suggestions_unsupported.load(Ordering::Relaxed) {
            match try_mt_3s_suggestions(&creds, query, limit).await {
                Ok(people) if !people.is_empty() => {
                    crate::live_trace::record("people_search_tier", 1, 200, people.len());
                    return Ok((people, true));
                }
                Ok(_) => {
                    crate::live_trace::record("people_search_tier", 1, 200, 0);
                }
                Err(status) => {
                    crate::live_trace::record("people_search_tier", 1, usize::from(status), 0);
                    if status_disables_tier(status) {
                        hints.mt_suggestions_unsupported.store(true, Ordering::Relaxed);
                    }
                }
            }
        }

        if !hints.mt_search_v2_unsupported.load(Ordering::Relaxed) {
            match try_mt_search_v2(&creds, query).await {
                Ok(people) if !people.is_empty() => {
                    crate::live_trace::record("people_search_tier", 2, 200, people.len());
                    return Ok((people, true));
                }
                Ok(_) => {
                    crate::live_trace::record("people_search_tier", 2, 200, 0);
                }
                Err(status) => {
                    crate::live_trace::record("people_search_tier", 2, usize::from(status), 0);
                    if status_disables_tier(status) {
                        hints.mt_search_v2_unsupported.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
    }

    let client = session.native_client()?;
    if !hints.graph_me_people_unsupported.load(Ordering::Relaxed) {
        if let Ok(path) = graph_me_people_path(query, limit) {
            match client.graph_get(&path).await {
                Ok(resp) => {
                    if let Ok(json) = resp.json::<Value>().await {
                        let people = parse_graph_me_people_response(&json);
                        crate::live_trace::record("people_search_tier", 3, 200, people.len());
                        if !people.is_empty() {
                            return Ok((people, true));
                        }
                    }
                }
                Err(err) => {
                    let text = err.to_string();
                    let status = if text.contains("HTTP 401") {
                        401
                    } else if text.contains("HTTP 403") {
                        403
                    } else if text.contains("HTTP 404") {
                        404
                    } else {
                        0
                    };
                    crate::live_trace::record("people_search_tier", 3, status, 0);
                    if status_disables_tier(status as u16) {
                        hints.graph_me_people_unsupported.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
    }

    let people = search_people_with(query, limit, |path| async move {
        let response = client
            .graph_get_consistent(&path)
            .await
            .map_err(people_directory_error)?;
        response.json::<Value>().await.map_err(people_directory_error)
    })
    .await?;
    crate::live_trace::record("people_search_tier", 4, 200, people.len());
    Ok((people, false))
}

pub fn search_people(
    session: TeamsSession,
    query: &str,
) -> Result<(TeamsSession, Vec<PersonSearchResult>), String> {
    let (people, ranked) = runtime()?.block_on(search_people_ranked(
        &session,
        query,
        PEOPLE_SEARCH_LIMIT,
    ))?;
    session
        .people_search_hints()
        .last_ranked
        .store(ranked, std::sync::atomic::Ordering::Relaxed);
    Ok((session, people))
}

pub async fn search_people_cancellable(
    session: TeamsSession,
    query: &str,
    cancellation: tokio::sync::oneshot::Receiver<()>,
) -> Result<(TeamsSession, Vec<PersonSearchResult>), String> {
    let (people, ranked) = with_search_cancellation(
        cancellation,
        search_people_ranked(&session, query, PEOPLE_SEARCH_LIMIT),
    )
    .await?;
    session
        .people_search_hints()
        .last_ranked
        .store(ranked, std::sync::atomic::Ordering::Relaxed);
    Ok((session, people))
}

/// Search Teams messages while allowing a newer query to drop the active
/// Graph request. Dropping the request future releases the HTTP operation.
pub async fn search_messages_cancellable(
    session: TeamsSession,
    query: &str,
    from: usize,
    size: usize,
    cancellation: tokio::sync::oneshot::Receiver<()>,
) -> Result<(TeamsSession, MessageSearchPage), String> {
    let query = query.trim();
    if query.chars().take(257).count() > 256 {
        return Err("A busca deve ter no máximo 256 caracteres.".into());
    }
    let client = session.native_client()?;
    let page = with_search_cancellation(cancellation, async {
        ost::api::search_messages_data(&client, query, from, size)
            .await
            .map_err(native_error)
    })
    .await?;
    Ok((session, map_message_search_page(from, page)))
}

const SUBSTRATE_SEARCH_ENDPOINTS: &[&str] = &[
    "https://substrate.office.com/search/api/v2/query",
    "https://teams.microsoft.com/search/api/v2/query",
];
const OSEARCH_ENDPOINT: &str = "https://us-prod.asyncgw.teams.microsoft.com/msgsearch/v1/query";
const CHAT_SEARCH_GRAPH_MAX_PAGES: usize = 3;

pub(crate) fn substrate_chat_messages_body(
    chat_id: &str,
    query: &str,
    from: usize,
    size: usize,
    filters: ChatSearchFilters,
    owner_oid: Option<&str>,
) -> Value {
    let size = size.clamp(1, 25);
    let mut kql = format!("{} AND clientthreadid:{}", query.trim(), chat_id.trim());
    if filters.has_attachment {
        kql.push_str(" AND hasattachment:true");
    }
    if filters.mentions_me
        && let Some(oid) = owner_oid.filter(|id| !id.trim().is_empty())
    {
        kql.push_str(&format!(" AND mentions:{oid}"));
    }
    kql.push_str(" AND NOT (isClientSoftDeleted:TRUE)");
    let correlation_id = format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        rand::random::<u32>(),
        rand::random::<u16>(),
        rand::random::<u16>() & 0x0fff,
        (rand::random::<u16>() & 0x3fff) | 0x8000,
        rand::random::<u64>() & 0x0000_ffff_ffff_ffff,
    );
    serde_json::json!({
        "entityRequests": [
            {
                "entityType": "Message",
                "contentSources": ["Teams"],
                "propertySet": "Optimized",
                "fields": [
                    "Extension_SkypeSpaces_ConversationPost_Extension_FromSkypeInternalId_String",
                    "Extension_SkypeSpaces_ConversationPost_Extension_ThreadType_String",
                    "Extension_SkypeSpaces_ConversationPost_Extension_SkypeGroupId_String",
                    "Extension_SkypeSpaces_ConversationPost_Extension_SenderTenantId_String"
                ],
                "query": {
                    "queryString": kql,
                    "displayQueryString": query.trim(),
                },
                "from": from,
                "size": size,
                "sort": [{ "Field": "Time", "SortDirection": "Desc" }]
            }
        ],
        "QueryAlterationOptions": {
            "EnableAlteration": true,
            "EnableSuggestion": true,
            "SupportedRecourseDisplayTypes": ["Suggestion"]
        },
        "cvid": correlation_id,
        "logicalId": correlation_id,
        "scenario": {
            "Name": "powerbar",
            "Dimensions": [
                { "DimensionName": "QueryType", "DimensionValue": "Contextual" }
            ]
        }
    })
}

fn clean_substrate_summary(raw: &str) -> String {
    let cleaned = raw
        .replace('\u{e000}', "")
        .replace('\u{e001}', "")
        .replace("<c0>", "")
        .replace("</c0>", "")
        .replace("<ddd/>", "…")
        .replace("<ddd />", "…");
    plain_search_preview(&cleaned)
}

fn extract_message_id_from_conversation(value: &str) -> Option<String> {
    let (_, tail) = value.split_once(";messageid=")?;
    let id = tail.split([';', ' ', '?']).next()?.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

pub(crate) fn parse_substrate_chat_messages(
    value: &Value,
    chat_id: &str,
    from: usize,
) -> MessageSearchPage {
    let Some(entity_sets) = value.get("EntitySets").and_then(Value::as_array) else {
        return MessageSearchPage::default();
    };
    let mut hits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut total: Option<i64> = None;
    let mut more = false;
    for entity_set in entity_sets {
        let Some(result_sets) = entity_set.get("ResultSets").and_then(Value::as_array) else {
            continue;
        };
        for result_set in result_sets {
            if total.is_none() {
                total = result_set.get("Total").and_then(Value::as_i64);
            }
            if result_set
                .get("MoreResultsAvailable")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                more = true;
            }
            let Some(results) = result_set.get("Results").and_then(Value::as_array) else {
                continue;
            };
            for item in results {
                let Some(source) = item.get("Source") else {
                    continue;
                };
                let thread_id = source
                    .get("ClientThreadId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty());
                if let Some(thread_id) = thread_id
                    && thread_id != chat_id
                {
                    continue;
                }
                let message_id = source
                    .get("ClientConversationId")
                    .and_then(Value::as_str)
                    .and_then(extract_message_id_from_conversation)
                    .or_else(|| {
                        source
                            .get("ServerMessageId")
                            .or_else(|| source.get("ClientMessageId"))
                            .or_else(|| item.get("Id"))
                            .or_else(|| item.get("ReferenceId"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(str::to_owned)
                    });
                let Some(message_id) = message_id else {
                    continue;
                };
                if !seen.insert(message_id.clone()) {
                    continue;
                }
                let sender = source
                    .pointer("/Sender/EmailAddress/Name")
                    .or_else(|| source.pointer("/From/EmailAddress/Name"))
                    .or_else(|| source.pointer("/Sender/EmailAddress/Address"))
                    .or_else(|| source.pointer("/From/EmailAddress/Address"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_owned();
                let sender_id = source
                    .pointer("/Extensions/SkypeSpaces_ConversationPost_Extension_FromSkypeInternalId")
                    .or_else(|| {
                        source.pointer(
                            "/Extensions/SkypeSpaces_ConversationPost_Extension_FromSkypeInternalId_String",
                        )
                    })
                    .or_else(|| {
                        source.get("Extension_SkypeSpaces_ConversationPost_Extension_FromSkypeInternalId_String")
                    })
                    .and_then(Value::as_str)
                    .and_then(crate::avatars::person_id);
                let timestamp = source
                    .get("DateTimeSent")
                    .or_else(|| source.get("LastDeliveryTime"))
                    .or_else(|| source.get("DateTimeReceived"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_owned();
                let preview = item
                    .get("HitHighlightedSummary")
                    .or_else(|| source.get("HitHighlightedSummary"))
                    .or_else(|| source.get("Preview"))
                    .and_then(Value::as_str)
                    .map(clean_substrate_summary)
                    .unwrap_or_default();
                let subject = source
                    .get("Subject")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned);
                hits.push(MessageSearchResult {
                    message_id,
                    chat_id: chat_id.to_owned(),
                    team_id: None,
                    channel_id: None,
                    sender,
                    sender_id,
                    timestamp,
                    preview,
                    subject,
                });
            }
        }
    }
    let next_from = (more && !hits.is_empty()).then_some(from + hits.len());
    MessageSearchPage {
        hits,
        total,
        next_from,
    }
}

async fn try_substrate_chat_messages(
    session: &TeamsSession,
    chat_id: &str,
    query: &str,
    from: usize,
    size: usize,
    filters: ChatSearchFilters,
) -> Option<MessageSearchPage> {
    if session
        .people_search_hints()
        .substrate_search_unsupported
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        return None;
    }
    let creds = session.substrate_credentials().ok()?;
    let anchor = anchor_mailbox_from_jwt(&creds.aad);
    let owner_oid = anchor
        .as_deref()
        .and_then(|value| value.strip_prefix("Oid:").or_else(|| value.strip_prefix("OID:")))
        .and_then(|value| value.split('@').next());
    let body = substrate_chat_messages_body(chat_id, query, from, size, filters, owner_oid);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .ok()?;
    let request_id = format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        rand::random::<u32>(),
        rand::random::<u16>(),
        rand::random::<u16>() & 0x0fff,
        (rand::random::<u16>() & 0x3fff) | 0x8000,
        rand::random::<u64>() & 0x0000_ffff_ffff_ffff,
    );
    for endpoint in SUBSTRATE_SEARCH_ENDPOINTS {
        let mut req = client
            .post(*endpoint)
            .bearer_auth(&creds.token)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .header("X-Client-Flights", "SearchV2Flight,SubstrateSearchFanoutFlight")
            .header("client-request-id", &request_id)
            .header("x-ms-request-id", &request_id)
            .header("x-ms-client-type", "desktop")
            .json(&body);
        if let Some(anchor) = &anchor {
            req = req
                .header("X-AnchorMailbox", anchor)
                .header("X-RoutingParameter-SessionKey", anchor);
        }
        let Ok(response) = req.send().await else {
            continue;
        };
        let status = response.status().as_u16();
        if response.status().is_success() {
            if let Ok(value) = response.json::<Value>().await {
                return Some(parse_substrate_chat_messages(&value, chat_id, from));
            }
            return None;
        }
        if matches!(status, 401 | 403) {
            session
                .people_search_hints()
                .substrate_search_unsupported
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return None;
        }
    }
    None
}

pub(crate) fn osearch_chat_messages_body(
    chat_id: &str,
    query: &str,
    from: usize,
    size: usize,
) -> Value {
    let size = size.clamp(1, 25);
    serde_json::json!({
        "OPTION": {
            "RESULTBASE": from,
            "RESULTCOUNT": size + 1,
            "ANCHORDATETIME": chrono::Utc::now().to_rfc3339(),
        },
        "QUERYSTRING": {
            "and": [
                { "All": query },
                { "ThreadId": chat_id }
            ]
        }
    })
}

fn plain_search_preview(raw: &str) -> String {
    let text = if raw.contains('<') && raw.contains('>') {
        crate::message_body::Document::from_html(raw)
            .map(|doc| doc.clipboard_payload().text)
            .unwrap_or_else(|| raw.to_owned())
    } else {
        raw.to_owned()
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn parse_osearch_messages(
    value: &Value,
    chat_id: &str,
    from: usize,
    size: usize,
) -> MessageSearchPage {
    let items = value
        .as_array()
        .or_else(|| value.get("results").and_then(Value::as_array))
        .or_else(|| value.get("Results").and_then(Value::as_array));
    let Some(items) = items else {
        return MessageSearchPage::default();
    };
    let size = size.clamp(1, 25);
    let mut hits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut matched_total = 0usize;
    for item in items {
        let message_id = item
            .get("ServerMessageId")
            .or_else(|| item.get("serverMessageId"))
            .or_else(|| item.get("MessageId"))
            .or_else(|| item.get("id"))
            .or_else(|| item.get("ClientMessageId"))
            .and_then(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        let Some(message_id) = message_id else {
            continue;
        };
        let thread_id = item
            .get("ConversationId")
            .or_else(|| item.get("ThreadId"))
            .or_else(|| item.get("ClientThreadId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(chat_id);
        if thread_id != chat_id {
            continue;
        }
        if !seen.insert(message_id.clone()) {
            continue;
        }
        matched_total += 1;
        if hits.len() >= size {
            continue;
        }
        let sender = item
            .get("SenderDisplayName")
            .or_else(|| item.get("FromDisplayName"))
            .or_else(|| item.get("SenderName"))
            .or_else(|| item.get("From"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        let timestamp = item
            .get("OriginalArrivalTime")
            .or_else(|| item.get("CreationTime"))
            .or_else(|| item.get("DateTimeSent"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        let preview = item
            .get("Content")
            .or_else(|| item.get("Preview"))
            .or_else(|| item.get("HitHighlightSummary"))
            .and_then(Value::as_str)
            .map(plain_search_preview)
            .unwrap_or_default();
        let subject = item
            .get("Subject")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned);
        hits.push(MessageSearchResult {
            message_id,
            chat_id: chat_id.to_owned(),
            team_id: None,
            channel_id: None,
            sender,
            sender_id: item
                .get("From")
                .and_then(Value::as_str)
                .and_then(crate::avatars::person_id),
            timestamp,
            preview,
            subject,
        });
    }
    let next_from = (matched_total > size || items.len() > size).then_some(from + hits.len());
    MessageSearchPage {
        hits,
        total: None,
        next_from,
    }
}

async fn try_osearch_chat_messages(
    session: &TeamsSession,
    chat_id: &str,
    query: &str,
    from: usize,
    size: usize,
) -> Option<MessageSearchPage> {
    if session
        .people_search_hints()
        .osearch_unsupported
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        return None;
    }
    let creds = session.calendar_credentials().ok()?;
    let body = osearch_chat_messages_body(chat_id, query, from, size);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .ok()?;
    let response = client
        .post(OSEARCH_ENDPOINT)
        .header("Authentication", format!("skypetoken={}", creds.skype))
        .header("X-Skypetoken", &creds.skype)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .header("x-ms-client-type", "desktop")
        .json(&body)
        .send()
        .await
        .ok()?;
    let status = response.status().as_u16();
    if matches!(status, 401 | 403 | 404 | 405) {
        session
            .people_search_hints()
            .osearch_unsupported
            .store(true, std::sync::atomic::Ordering::Relaxed);
        return None;
    }
    if !response.status().is_success() {
        return None;
    }
    let value = response.json::<Value>().await.ok()?;
    Some(parse_osearch_messages(&value, chat_id, from, size))
}

/// Search messages inside a single chat using official Teams Substrate 3S
/// (`clientthreadid:{chat_id}`), falling back to Teams OSearch and finally
/// Microsoft Graph `/v1.0/search/query` filtered to `chat_id`.
pub async fn search_chat_messages_cancellable(
    session: TeamsSession,
    chat_id: &str,
    query: &str,
    from: usize,
    size: usize,
    filters: ChatSearchFilters,
    cancellation: tokio::sync::oneshot::Receiver<()>,
) -> Result<(TeamsSession, MessageSearchPage), String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok((session, MessageSearchPage::default()));
    }
    if query.chars().take(257).count() > 256 {
        return Err("A busca deve ter no máximo 256 caracteres.".into());
    }
    let target_size = size.clamp(1, ost::api::SEARCH_MAX_SIZE);
    let page = with_search_cancellation(cancellation, async {
        if let Some(page) =
            try_substrate_chat_messages(&session, chat_id, query, from, target_size, filters).await
        {
            return Ok(page);
        }
        if !filters.has_attachment
            && !filters.mentions_me
            && let Some(page) =
                try_osearch_chat_messages(&session, chat_id, query, from, target_size).await
        {
            return Ok(page);
        }
        let client = session.native_client()?;
        let mut graph_query = query.to_owned();
        if filters.has_attachment {
            graph_query.push_str(" hasAttachment:true");
        }
        if filters.mentions_me {
            graph_query.push_str(" isMentioned:true");
        }
        let mut collected = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut cursor = from;
        let mut next_cursor = None;
        for _ in 0..CHAT_SEARCH_GRAPH_MAX_PAGES {
            let page = ost::api::search_messages_data(
                &client,
                &graph_query,
                cursor,
                ost::api::SEARCH_MAX_SIZE,
            )
            .await
            .map_err(native_error)?;
            let mapped = map_message_search_page(cursor, page);
            for hit in mapped.hits {
                if (hit.chat_id == chat_id || hit.channel_id.as_deref() == Some(chat_id))
                    && seen.insert(hit.message_id.clone())
                {
                    collected.push(hit);
                }
            }
            next_cursor = mapped.next_from;
            if collected.len() >= target_size {
                break;
            }
            let Some(next) = next_cursor else {
                break;
            };
            cursor = next;
        }
        Ok(MessageSearchPage {
            hits: collected,
            total: None,
            next_from: next_cursor,
        })
    })
    .await?;
    Ok((session, page))
}

async fn with_search_cancellation<T, F>(
    cancellation: tokio::sync::oneshot::Receiver<()>,
    request: F,
) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    tokio::select! {
        biased;
        _ = cancellation => Err("Busca cancelada.".into()),
        result = request => result,
    }
}

fn map_message_search_page(from: usize, page: ost::api::SearchPage) -> MessageSearchPage {
    let next_from = ost::api::next_from(from, &page);
    let page = MessageSearchPage {
        hits: page
            .hits
            .into_iter()
            .map(|hit| MessageSearchResult {
                message_id: hit.message_id,
                chat_id: hit.chat_id,
                team_id: hit.team_id,
                channel_id: hit.channel_id,
                sender: hit.sender,
                sender_id: None,
                timestamp: hit.timestamp,
                preview: hit.preview,
                subject: hit.subject,
            })
            .collect(),
        total: page.total,
        next_from,
    };
    page
}

pub(crate) fn direct_thread_id(owner: &str, peer: &str) -> Result<String, String> {
    let owner = crate::avatars::person_id(owner)
        .ok_or("A identidade da conta atual é inválida.")?;
    let peer = crate::avatars::person_id(peer).ok_or("A identidade da pessoa é inválida.")?;
    if owner == peer {
        return Err("Não é possível iniciar uma conversa com a própria conta.".into());
    }
    let (first, second) = if owner <= peer {
        (owner, peer)
    } else {
        (peer, owner)
    };
    Ok(format!("19:{first}_{second}@unq.gbl.spaces"))
}

fn direct_thread_body(owner: &str, peer: &str) -> Result<Value, String> {
    let thread_id = direct_thread_id(owner, peer)?;
    let pair = thread_id
        .strip_prefix("19:")
        .and_then(|value| value.strip_suffix("@unq.gbl.spaces"))
        .and_then(|value| value.split_once('_'))
        .ok_or("Não foi possível construir o roster 1:1.")?;
    let properties = serde_json::json!({
        "threadType": "chat",
        "chatFilesIndexId": "2",
        "fixedRoster": "true",
        "uniquerosterthread": "true",
    });
    Ok(serde_json::json!({
        "members": [
            {"id": format!("8:orgid:{}", pair.0), "role": "Admin"},
            {"id": format!("8:orgid:{}", pair.1), "role": "Admin"},
        ],
        "properties": properties,
    }))
}

fn validated_chat_service_url(service_url: &str) -> Result<url::Url, String> {
    let service = url::Url::parse(service_url)
        .map_err(|_| "O serviço de chat retornou um endereço inválido.".to_owned())?;
    let local_http = cfg!(test)
        && service.scheme() == "http"
        && service
            .host_str()
            .is_some_and(|host| host == "localhost" || host == "127.0.0.1" || host == "[::1]");
    if (service.scheme() != "https" && !local_http)
        || service.host_str().is_none()
        || !service.username().is_empty()
        || service.password().is_some()
        || service.query().is_some()
        || service.fragment().is_some()
    {
        return Err("O endereço do serviço de chat não é seguro.".into());
    }
    Ok(service)
}

fn parse_direct_thread_location(
    service_url: &str,
    location: &str,
    expected_id: &str,
) -> Result<String, String> {
    let service = validated_chat_service_url(service_url)?;
    let location = service
        .join(location)
        .map_err(|_| "O serviço de chat retornou um endereço de conversa inválido.".to_owned())?;
    let local_http = cfg!(test)
        && location.scheme() == "http"
        && location
            .host_str()
            .is_some_and(|host| host == "localhost" || host == "127.0.0.1" || host == "[::1]");
    if (location.scheme() != "https" && !local_http)
        || location.origin() != service.origin()
        || !location.username().is_empty()
        || location.password().is_some()
    {
        return Err("O serviço de chat retornou um servidor inesperado.".into());
    }
    let expected_path = format!("/v1/threads/{expected_id}");
    let decoded_path = urlencoding::decode(location.path())
        .map_err(|_| "O serviço de chat retornou um caminho inválido.".to_owned())?;
    if decoded_path != expected_path {
        return Err("A resposta não corresponde à conversa 1:1 solicitada.".into());
    }
    Ok(expected_id.to_owned())
}

async fn create_direct_chat_with<F, Fut>(
    service_url: &str,
    owner: &str,
    person: &PersonSearchResult,
    post: F,
) -> Result<ChatSummary, String>
where
    F: FnOnce(String, Value) -> Fut,
    Fut: Future<Output = Result<ThreadCreateReply, String>>,
{
    let thread_id = direct_thread_id(owner, &person.id)?;
    let body = direct_thread_body(owner, &person.id)?;
    let service = validated_chat_service_url(service_url)?;
    let endpoint = service
        .join("/v1/threads")
        .map_err(|_| "Não foi possível preparar a criação da conversa.".to_owned())?
        .to_string();
    let reply = post(endpoint, body).await?;
    if !(200..300).contains(&reply.status) {
        return Err(format!("O serviço de chat retornou HTTP {}.", reply.status));
    }
    let location = reply
        .location
        .as_deref()
        .ok_or("O serviço de chat não identificou a conversa criada.")?;
    let id = parse_direct_thread_location(service_url, location, &thread_id)?;
    Ok(ChatSummary {
        id,
        title: person.display_name.clone(),
        peer_name_verified: true,
        subtitle: "Conversa direta".into(),
        preview: "Sem mensagens".into(),
        person_id: Some(person.id.clone()),
        is_group: false,
        group_avatar: Default::default(),
        last_message_time: None,
        last_message_is_mine: None,
        muted: None,
        hidden: None,
        unread: None,
        active_call: None,
        has_thread_properties: false,
        has_pinned_items_property: false,
        pinned_message_ids: Vec::new(),
    })
}

pub fn create_direct_chat(
    session: TeamsSession,
    owner: &str,
    person: &PersonSearchResult,
) -> Result<(TeamsSession, ChatSummary), String> {
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let chat = runtime()?.block_on(create_direct_chat_with(
        &service_url,
        owner,
        person,
        |url, body| async move {
            let response = client
                .chat_post(&url, &body)
                .await
                .map_err(native_error)?;
            Ok(ThreadCreateReply {
                status: response.status().as_u16(),
                location: response
                    .headers()
                    .get("Location")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned),
            })
        },
    ))?;
    Ok((session, chat))
}

fn echo_bot_thread_body(owner: &str) -> Result<Value, String> {
    let owner = crate::avatars::person_id(owner)
        .ok_or("A identidade da conta atual é inválida.")?;
    Ok(serde_json::json!({
        "members": [
            {"id": format!("8:orgid:{owner}"), "role": "Admin"},
            {"id": crate::meeting::ECHO_BOT_MRI, "role": "Admin"},
        ],
        "properties": {
            "threadType": "chat",
            "chatFilesIndexId": "2",
            "fixedRoster": "true",
            "uniquerosterthread": "true",
        },
    }))
}

fn parse_echo_bot_thread_location(service_url: &str, location: &str) -> Result<String, String> {
    let service = validated_chat_service_url(service_url)?;
    let location = url::Url::parse(location)
        .map_err(|_| "O serviço de chat retornou um destino inválido.".to_owned())?;
    if location.scheme() != service.scheme()
        || location.origin() != service.origin()
        || !location.username().is_empty()
        || location.password().is_some()
    {
        return Err("O serviço de chat retornou um servidor inesperado.".into());
    }
    let decoded_path = urlencoding::decode(location.path())
        .map_err(|_| "O serviço de chat retornou um caminho inválido.".to_owned())?;
    let thread_id = decoded_path
        .strip_prefix("/v1/threads/")
        .ok_or("O serviço de chat não retornou o identificador da conversa de teste.")?;
    validated_thread_id(thread_id)
}

async fn ensure_echo_bot_chat_with<F, Fut>(
    service_url: &str,
    owner: &str,
    post: F,
) -> Result<String, String>
where
    F: FnOnce(String, Value) -> Fut,
    Fut: Future<Output = Result<ThreadCreateReply, String>>,
{
    let body = echo_bot_thread_body(owner)?;
    let service = validated_chat_service_url(service_url)?;
    let endpoint = service
        .join("/v1/threads")
        .map_err(|_| "Não foi possível preparar a chamada de teste.".to_owned())?
        .to_string();
    let reply = post(endpoint, body).await?;
    if !(200..300).contains(&reply.status) {
        return Err(format!("O serviço de chat retornou HTTP {}.", reply.status));
    }
    let location = reply
        .location
        .as_deref()
        .ok_or("O serviço de chat não identificou a conversa de teste.")?;
    parse_echo_bot_thread_location(service_url, location)
}

/// Ensures the 1:1 thread with Microsoft Teams' official Echo Bot (`28:cf28171e-...`)
/// using the regional ChatService `/v1/threads` endpoint.
pub fn ensure_echo_bot_chat(
    session: TeamsSession,
    owner: &str,
) -> Result<(TeamsSession, String), String> {
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let thread_id = runtime()?.block_on(ensure_echo_bot_chat_with(
        &service_url,
        owner,
        |url, body| async move {
            let response = client
                .chat_post(&url, &body)
                .await
                .map_err(native_error)?;
            Ok(ThreadCreateReply {
                status: response.status().as_u16(),
                location: response
                    .headers()
                    .get("Location")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned),
            })
        },
    ))?;
    Ok((session, thread_id))
}

const GROUP_CHAT_MAX_TITLE_CHARS: usize = 100;

fn normalized_group_title(title: &str) -> Result<String, String> {
    let title = title.trim();
    let chars = title.chars().count();
    if chars == 0 || chars > GROUP_CHAT_MAX_TITLE_CHARS || title.chars().any(char::is_control) {
        return Err("O nome do grupo deve ter entre 1 e 100 caracteres.".into());
    }
    Ok(title.to_owned())
}

fn validated_thread_id(thread_id: &str) -> Result<String, String> {
    let thread_id = thread_id.trim();
    if thread_id.len() > 512
        || thread_id.chars().any(char::is_control)
        || !thread_id.starts_with("19:")
        || !thread_id.contains('@')
        || thread_id.contains('/')
        || thread_id.contains('\\')
    {
        return Err("A identidade da conversa é inválida.".into());
    }
    Ok(thread_id.to_owned())
}

fn normalized_group_peers(owner: &str, peers: &[PersonSearchResult]) -> Result<Vec<PersonSearchResult>, String> {
    let owner = crate::avatars::person_id(owner).ok_or("A identidade da conta atual é inválida.")?;
    let mut seen = std::collections::HashSet::with_capacity(peers.len());
    let mut unique = Vec::with_capacity(peers.len());
    for peer in peers {
        let id = crate::avatars::person_id(&peer.id)
            .ok_or("Uma das pessoas selecionadas tem identidade inválida.")?;
        if id != owner && seen.insert(id) {
            unique.push(PersonSearchResult {
                id: crate::avatars::person_id(&peer.id).unwrap_or_default(),
                display_name: peer.display_name.trim().to_owned(),
                email: peer.email.trim().to_owned(),
                job_title: peer.job_title.clone(),
            });
        }
    }
    if unique.len() < 2 {
        return Err("Selecione pelo menos duas pessoas para criar um grupo.".into());
    }
    Ok(unique)
}

fn group_thread_body(
    owner: &str,
    peers: &[PersonSearchResult],
    title: &str,
) -> Result<Value, String> {
    let owner = crate::avatars::person_id(owner).ok_or("A identidade da conta atual é inválida.")?;
    let title = normalized_group_title(title)?;
    let peers = normalized_group_peers(&owner, peers)?;
    let member = |id: &str| {
        serde_json::json!({
            "id": format!("8:orgid:{id}"),
            "role": "Admin",
        })
    };
    let members = std::iter::once(member(&owner))
        .chain(peers.iter().map(|peer| member(&peer.id)))
        .collect::<Vec<_>>();
    Ok(serde_json::json!({
        "members": members,
        "properties": {
            "threadType": "chat",
            "chatFilesIndexId": "2",
            "topic": title,
        },
    }))
}

fn group_thread_endpoint(service_url: &str, thread_id: &str, suffix: &str) -> Result<String, String> {
    let service = validated_chat_service_url(service_url)?;
    let thread_id = validated_thread_id(thread_id)?;
    if !matches!(suffix, "members" | "properties") {
        let encoded_mri = suffix
            .strip_prefix("members/")
            .ok_or("A operação de roster é inválida.")?;
        let mri = urlencoding::decode(encoded_mri)
            .map_err(|_| "A identidade do participante é inválida.")?;
        let id = crate::avatars::person_id(&mri)
            .ok_or("Só é possível atualizar participantes identificados por GUID.")?;
        if mri != format!("8:orgid:{id}") {
            return Err("A identidade do participante é inválida.".into());
        }
    }
    let encoded = urlencoding::encode(&thread_id);
    service
        .join(&format!("/v1/threads/{encoded}/{suffix}"))
        .map(|url| url.to_string())
        .map_err(|_| "Não foi possível preparar a operação do grupo.".to_owned())
}

fn group_title_endpoint(service_url: &str, thread_id: &str) -> Result<String, String> {
    let mut url = url::Url::parse(&group_thread_endpoint(service_url, thread_id, "properties")?)
        .map_err(|_| "Não foi possível preparar o nome do grupo.".to_owned())?;
    url.query_pairs_mut().append_pair("name", "topic");
    Ok(url.to_string())
}

fn group_members_endpoint(service_url: &str, thread_id: &str) -> Result<String, String> {
    let mut url = url::Url::parse(&group_thread_endpoint(service_url, thread_id, "members")?)
        .map_err(|_| "Não foi possível preparar a lista de participantes.".to_owned())?;
    url.query_pairs_mut()
        .append_pair("view", "msnp24Equivalent")
        .append_pair("pageSize", "100");
    Ok(url.to_string())
}

fn parse_created_group_location(service_url: &str, location: &str) -> Result<String, String> {
    let service = validated_chat_service_url(service_url)?;
    let location = service
        .join(location)
        .map_err(|_| "O serviço de chat retornou um endereço de grupo inválido.".to_owned())?;
    let local_http = cfg!(test)
        && location.scheme() == "http"
        && location
            .host_str()
            .is_some_and(|host| host == "localhost" || host == "127.0.0.1" || host == "[::1]");
    if (location.scheme() != "https" && !local_http)
        || location.origin() != service.origin()
        || !location.username().is_empty()
        || location.password().is_some()
        || location.query().is_some()
        || location.fragment().is_some()
    {
        return Err("O serviço de chat retornou um servidor inesperado.".into());
    }
    let path = urlencoding::decode(location.path())
        .map_err(|_| "O serviço de chat retornou um caminho inválido.".to_owned())?;
    let thread_id = path
        .strip_prefix("/v1/threads/")
        .ok_or("A resposta não corresponde à criação do grupo.")?;
    validated_thread_id(thread_id)
}

async fn create_group_chat_with<F, Fut>(
    service_url: &str,
    owner: &str,
    title: &str,
    peers: &[PersonSearchResult],
    post: F,
) -> Result<ChatSummary, String>
where
    F: FnOnce(String, Value) -> Fut,
    Fut: Future<Output = Result<ThreadCreateReply, String>>,
{
    let title = normalized_group_title(title)?;
    let body = group_thread_body(owner, peers, &title)?;
    let service = validated_chat_service_url(service_url)?;
    let endpoint = service
        .join("/v1/threads")
        .map_err(|_| "Não foi possível preparar a criação do grupo.".to_owned())?
        .to_string();
    let reply = post(endpoint, body).await?;
    if !(200..300).contains(&reply.status) {
        return Err(format!("O serviço de chat retornou HTTP {}.", reply.status));
    }
    let location = reply
        .location
        .as_deref()
        .ok_or("O serviço de chat não identificou o grupo criado.")?;
    let id = parse_created_group_location(service_url, location)?;
    Ok(ChatSummary {
        id,
        title,
        peer_name_verified: false,
        subtitle: "Conversa em grupo".into(),
        preview: "Sem mensagens".into(),
        person_id: None,
        is_group: true,
        group_avatar: Default::default(),
        last_message_time: None,
        last_message_is_mine: None,
        muted: None,
        hidden: None,
        unread: None,
        active_call: None,
        has_thread_properties: false,
        has_pinned_items_property: false,
        pinned_message_ids: Vec::new(),
    })
}

pub fn create_group_chat(
    session: TeamsSession,
    owner: &str,
    title: &str,
    peers: &[PersonSearchResult],
) -> Result<(TeamsSession, ChatSummary), String> {
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let chat = runtime()?.block_on(create_group_chat_with(
        &service_url,
        owner,
        title,
        peers,
        |url, body| async move {
            let response = client.chat_post(&url, &body).await.map_err(native_error)?;
            Ok(ThreadCreateReply {
                status: response.status().as_u16(),
                location: response
                    .headers()
                    .get("Location")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned),
            })
        },
    ))?;
    Ok((session, chat))
}

fn named_field(value: &Value) -> Option<String> {
    for key in ["friendlyName", "displayName", "name"] {
        if let Some(name) = value.get(key).and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()) {
            if crate::sender_names::known(name).is_some() {
                return Some(name.to_owned());
            }
        }
    }
    None
}

fn member_display_name(member: &Value) -> Option<String> {
    named_field(member)
        .or_else(|| member.get("properties").and_then(named_field))
        .or_else(|| member.get("user").and_then(named_field))
}

fn parse_chat_members(value: &Value) -> Result<Vec<ChatMemberSummary>, String> {
    let members = value
        .get("members")
        .or_else(|| value.get("value"))
        .and_then(Value::as_array)
        .ok_or("O serviço de chat retornou uma lista de participantes inválida.")?;
    let mut seen = std::collections::HashSet::with_capacity(members.len());
    Ok(members
        .iter()
        .filter_map(|member| {
            let mri = member
                .get("id")
                .or_else(|| member.get("mri"))
                .and_then(Value::as_str)?
                .trim()
                .to_owned();
            if mri.is_empty() || !seen.insert(mri.to_ascii_lowercase()) {
                return None;
            }
            let person_id = crate::avatars::person_id(&mri);
            let display_name = member_display_name(member).unwrap_or_default();
            let role = member
                .get("role")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|role| !role.is_empty())
                .map(str::to_owned);
            Some(ChatMemberSummary {
                mri,
                person_id,
                display_name,
                role,
            })
        })
        .collect())
}

pub fn load_group_members(
    session: TeamsSession,
    thread_id: &str,
) -> Result<(TeamsSession, Vec<ChatMemberSummary>), String> {
    let client = session.native_client()?;
    let url = group_members_endpoint(&client.chat_service_url(), thread_id)?;
    let members = runtime()?.block_on(async {
        let response = client.chat_get(&url).await.map_err(native_error)?;
        let value = response.json::<Value>().await.map_err(native_error)?;
        let mut members = parse_chat_members(&value)?;
        fill_mention_display_names(&client, &mut members).await;
        Ok::<_, String>(members)
    })?;
    Ok((session, members))
}

const MENTION_NAME_FILL_MAX: usize = 60;

/// Graph lookup for one roster id. The chat-service roster usually omits `friendlyName`.
pub fn mention_directory_path(id: &str) -> Option<String> {
    let id = crate::avatars::person_id(id)?;
    Some(format!("/users/{id}?$select=id,displayName"))
}

/// A directory answer may name a blank roster row only when the id matches.
pub fn directory_display_name(user: &Value, expected_id: &str) -> Option<String> {
    let expected = crate::avatars::person_id(expected_id)?;
    let returned = user.get("id").and_then(Value::as_str).and_then(crate::avatars::person_id)?;
    if returned != expected {
        return None;
    }
    crate::sender_names::known(user.get("displayName").and_then(Value::as_str)?).map(str::to_owned)
}

/// Names for reaction rows the chat payload left blank. A directory miss stays
/// unnamed; it does not fail the rest of the list.
pub fn load_directory_display_names(
    session: TeamsSession,
    ids: Vec<String>,
) -> Result<(TeamsSession, Vec<(String, String)>), String> {
    let ids: Vec<String> = ids
        .into_iter()
        .filter_map(|id| crate::avatars::person_id(&id))
        .take(24)
        .collect();
    if ids.is_empty() {
        return Ok((session, Vec::new()));
    }
    let client = session.native_client()?;
    let names = runtime()?.block_on(async {
        let mut resolved = Vec::new();
        for chunk in ids.chunks(8) {
            let lookups = chunk.iter().cloned().map(|id| {
                let client = &client;
                async move {
                    let path = mention_directory_path(&id)?;
                    let response = client.graph_get(&path).await.ok()?;
                    let value = response.json::<Value>().await.ok()?;
                    let name = directory_display_name(&value, &id)?;
                    Some((id, name))
                }
            });
            for found in futures::future::join_all(lookups).await.into_iter().flatten() {
                resolved.push(found);
            }
        }
        resolved
    });
    Ok((session, names))
}

fn mention_name_targets(members: &[ChatMemberSummary]) -> Vec<(usize, String, String)> {
    members.iter().enumerate().filter_map(|(index, member)| {
        if crate::sender_names::known(&member.display_name).is_some() {
            return None;
        }
        let id = member.person_id.as_deref().and_then(crate::avatars::person_id)?;
        let path = mention_directory_path(&id)?;
        Some((index, path, id))
    }).take(MENTION_NAME_FILL_MAX).collect()
}

async fn fill_mention_display_names(client: &ost::api::client::TeamsClient, members: &mut [ChatMemberSummary]) {
    let targets = mention_name_targets(members);
    for chunk in targets.chunks(8) {
        let reads = chunk.iter().cloned().map(|(index, path, id)| {
            let client = client;
            async move {
                let value = match client.graph_get(&path).await {
                    Ok(response) => response.json::<Value>().await.ok(),
                    Err(_) => None,
                };
                (index, id, value)
            }
        });
        for (index, id, value) in futures::future::join_all(reads).await {
            let Some(value) = value else { continue };
            let Some(member) = members.get_mut(index) else { continue };
            if member.person_id.as_deref().and_then(crate::avatars::person_id).as_deref() != Some(id.as_str()) {
                continue;
            }
            if let Some(name) = directory_display_name(&value, &id) {
                member.display_name = name;
            }
        }
    }
}

/// Same roster as group details, with blank names filled from Graph `displayName`.
/// A directory failure leaves those rows blank; it does not drop the roster.
pub fn load_mention_members(
    session: TeamsSession,
    thread_id: &str,
) -> Result<(TeamsSession, Vec<ChatMemberSummary>), String> {
    load_group_members(session, thread_id)
}

async fn mutate_group_with<F, Fut>(
    service_url: &str,
    endpoint: String,
    operation: ThreadMutation,
    send: F,
) -> Result<(), String>
where
    F: FnOnce(String, ThreadMutation) -> Fut,
    Fut: Future<Output = Result<ThreadMutationReply, String>>,
{
    let _ = validated_chat_service_url(service_url)?;
    let reply = send(endpoint, operation).await?;
    if !(200..300).contains(&reply.status) {
        return Err(format!("O serviço de chat retornou HTTP {}.", reply.status));
    }
    Ok(())
}

fn run_group_mutation(
    session: TeamsSession,
    service_url: String,
    endpoint: String,
    operation: ThreadMutation,
) -> Result<TeamsSession, String> {
    let client = session.native_client()?;
    runtime()?.block_on(mutate_group_with(
        &service_url,
        endpoint,
        operation,
        |url, operation| async move {
            let response = match operation {
                ThreadMutation::Put(body) => client.chat_put(&url, &body).await,
                ThreadMutation::Delete => client.chat_delete(&url, None).await,
            }
            .map_err(native_error)?;
            Ok(ThreadMutationReply {
                status: response.status().as_u16(),
            })
        },
    ))?;
    Ok(session)
}

pub fn rename_group_chat(
    session: TeamsSession,
    thread_id: &str,
    title: &str,
) -> Result<TeamsSession, String> {
    let title = normalized_group_title(title)?;
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let endpoint = group_title_endpoint(&service_url, thread_id)?;
    run_group_mutation(
        session,
        service_url,
        endpoint,
        ThreadMutation::Put(serde_json::json!({"topic": title})),
    )
}

fn add_members_body(owner: &str, ids: &[String]) -> Result<Value, String> {
    let owner = crate::avatars::person_id(owner).ok_or("A identidade da conta atual é inválida.")?;
    let mut seen = std::collections::HashSet::with_capacity(ids.len());
    let mut members = Vec::with_capacity(ids.len());
    for id in ids {
        let id = crate::avatars::person_id(id).ok_or("A identidade de um participante é inválida.")?;
        if id != owner && seen.insert(id.clone()) {
            members.push(serde_json::json!({
                "id": format!("8:orgid:{id}"),
                "role": "Admin",
            }));
        }
    }
    if members.is_empty() {
        return Err("Selecione pelo menos uma pessoa nova para adicionar.".into());
    }
    Ok(serde_json::json!({"members": members}))
}

pub fn add_group_members(
    session: TeamsSession,
    thread_id: &str,
    owner: &str,
    ids: &[String],
) -> Result<TeamsSession, String> {
    let body = add_members_body(owner, ids)?;
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let endpoint = group_thread_endpoint(&service_url, thread_id, "members")?;
    run_group_mutation(session, service_url, endpoint, ThreadMutation::Put(body))
}

pub fn remove_group_member(
    session: TeamsSession,
    thread_id: &str,
    owner: &str,
    member_mri: &str,
) -> Result<TeamsSession, String> {
    let owner = crate::avatars::person_id(owner).ok_or("A identidade da conta atual é inválida.")?;
    let member_id = crate::avatars::person_id(member_mri)
        .ok_or("Só é possível remover participantes da organização identificados por GUID.")?;
    if owner == member_id {
        return Err("Use Sair do grupo para remover a sua própria conta.".into());
    }
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let mri = format!("8:orgid:{member_id}");
    let endpoint = group_thread_endpoint(
        &service_url,
        thread_id,
        &format!("members/{}", urlencoding::encode(&mri)),
    )?;
    run_group_mutation(session, service_url, endpoint, ThreadMutation::Delete)
}

fn group_leave_endpoint(service_url: &str, thread_id: &str, owner: &str) -> Result<String, String> {
    let owner = crate::avatars::person_id(owner).ok_or("A identidade da conta atual é inválida.")?;
    let own_mri = format!("8:orgid:{owner}");
    group_thread_endpoint(
        service_url,
        thread_id,
        &format!("members/{}", urlencoding::encode(&own_mri)),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaveChatOutcome {
    pub history_removed: bool,
    pub hide_error: Option<String>,
}

pub fn leave_group_chat(
    session: TeamsSession,
    thread_id: &str,
    owner: &str,
) -> Result<(), String> {
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let endpoint = group_leave_endpoint(&service_url, thread_id, owner)?;
    runtime()?.block_on(mutate_group_with(
        &service_url,
        endpoint,
        ThreadMutation::Delete,
        |url, _| async move {
            let response = client.chat_delete(&url, None).await.map_err(native_error)?;
            Ok(ThreadMutationReply {
                status: response.status().as_u16(),
            })
        },
    ))
}

pub fn leave_group_chat_with_options(
    session: TeamsSession,
    thread_id: &str,
    owner: &str,
    remove_history: bool,
) -> Result<LeaveChatOutcome, String> {
    leave_group_chat(session.clone(), thread_id, owner)?;
    if !remove_history {
        return Ok(LeaveChatOutcome {
            history_removed: false,
            hide_error: None,
        });
    }
    match set_chat_hidden(session, thread_id, true) {
        Ok(()) => Ok(LeaveChatOutcome {
            history_removed: true,
            hide_error: None,
        }),
        Err(error) => Ok(LeaveChatOutcome {
            history_removed: false,
            hide_error: Some(error),
        }),
    }
}

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .new_agent()
    })
}

fn request_json<T: DeserializeOwned>(session: &TeamsSession, url: &str) -> Result<T, String> {
    let token = session.access_token()?;
    let mut response = agent()
        .get(url)
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|_| "Não foi possível consultar o Microsoft Graph.".to_owned())?;
    let status = response.status();
    let value: Value = response
        .body_mut()
        .read_json()
        .map_err(|_| "Resposta inválida do Microsoft Graph.".to_owned())?;
    if !status.is_success() {
        return Err(value
            .pointer("/error/message")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Microsoft Graph retornou HTTP {}.", status.as_u16())));
    }
    serde_json::from_value(value)
        .map_err(|_| "Formato de resposta Graph não reconhecido.".to_owned())
}

pub(crate) fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Runtime::new()
                .map_err(|_| "Não foi possível iniciar o serviço de rede Teams.".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn quoted_reply_details(raw: &str) -> Option<(String, String)> {
    let document = scraper::Html::parse_fragment(raw);
    let quote = document
        .select(&scraper::Selector::parse("quote").ok()?)
        .next()?;
    let author = quote.value().attr("author")?.trim();
    let body = quote.text().collect::<String>();
    let excerpt = ost::api::reply_snippet(&body);
    (!author.is_empty() && !excerpt.is_empty()).then(|| (author.to_owned(), excerpt))
}

pub(crate) fn own_message_identity(sender: &str, own: &str) -> bool {
    if let Some((sender, own)) = crate::avatars::person_id(sender).zip(crate::avatars::person_id(own)) {
        return sender == own;
    }
    !own.is_empty() && sender.strip_prefix("8:orgid:").is_some_and(|id| id.eq_ignore_ascii_case(own))
}

fn extract_xml_tags(raw: &str, tag: &str) -> Vec<String> {
    let lower = raw.to_ascii_lowercase();
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut cursor = 0;
    while out.len() < 32 {
        let Some(rel_start) = lower[cursor..].find(&open) else { break };
        let value_start = cursor + rel_start + open.len();
        let Some(rel_end) = lower[value_start..].find(&close) else { break };
        let value = raw[value_start..value_start + rel_end]
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .trim()
            .to_owned();
        if !value.is_empty() {
            out.push(value);
        }
        cursor = value_start + rel_end + close.len();
    }
    out
}

fn parse_system_activity(
    message_type: Option<&str>,
    raw: &str,
    known_authors: &HashMap<String, String>,
) -> Option<SystemActivity> {
    let kind = message_type?;
    let resolve_person = |mri: &str| -> (Option<String>, Option<String>) {
        let id = crate::avatars::person_id(mri);
        let name = id
            .as_deref()
            .and_then(|guid| known_authors.get(guid))
            .and_then(|name| crate::sender_names::known(name))
            .map(str::to_owned);
        (id, name)
    };
    let initiator_raw = extract_xml_tags(raw, "initiator").into_iter().next();
    let (initiator_id, initiator_name) = initiator_raw
        .as_deref()
        .map(resolve_person)
        .unwrap_or((None, None));
    match kind {
        "ThreadActivity/AddMember" => {
            let mut seen = std::collections::HashSet::new();
            let targets: Vec<(String, Option<String>)> = extract_xml_tags(raw, "target")
                .into_iter()
                .filter_map(|mri| {
                    let id = crate::avatars::person_id(&mri)?;
                    if !seen.insert(id.clone()) {
                        return None;
                    }
                    let name = known_authors
                        .get(&id)
                        .and_then(|n| crate::sender_names::known(n))
                        .map(str::to_owned);
                    Some((id, name))
                })
                .collect();
            (!targets.is_empty()).then_some(SystemActivity::AddMember {
                initiator_id,
                initiator_name,
                targets,
            })
        }
        "ThreadActivity/DeleteMember" => {
            let mut seen = std::collections::HashSet::new();
            let targets: Vec<(String, Option<String>)> = extract_xml_tags(raw, "target")
                .into_iter()
                .filter_map(|mri| {
                    let id = crate::avatars::person_id(&mri)?;
                    if !seen.insert(id.clone()) {
                        return None;
                    }
                    let name = known_authors
                        .get(&id)
                        .and_then(|n| crate::sender_names::known(n))
                        .map(str::to_owned);
                    Some((id, name))
                })
                .collect();
            (!targets.is_empty()).then_some(SystemActivity::RemoveMember {
                initiator_id,
                initiator_name,
                targets,
            })
        }
        "ThreadActivity/TopicUpdate" => {
            let topic = extract_xml_tags(raw, "value").into_iter().next().unwrap_or_default();
            Some(SystemActivity::TopicUpdate {
                initiator_id,
                initiator_name,
                topic,
            })
        }
        _ => None,
    }
}

fn message_from_native(message: ost::api::MessageInfo, user_id: &str) -> GraphMessage {
    message_from_native_with_authors(message, user_id, &HashMap::new())
}

fn message_from_native_with_authors(
    message: ost::api::MessageInfo,
    user_id: &str,
    known_authors: &HashMap<String, String>,
) -> GraphMessage {
    if let Some(activity) = parse_system_activity(
        message.message_type.as_deref(),
        &message.raw,
        known_authors,
    ) {
        let local = chrono::DateTime::parse_from_rfc3339(&message.timestamp)
            .ok()
            .map(|time| time.with_timezone(&chrono::Local));
        return GraphMessage {
            id: message.id,
            client_message_id: message.client_message_id,
            timestamp: local
                .as_ref()
                .map(|time| time.with_timezone(&chrono::Utc).to_rfc3339())
                .unwrap_or_else(|| message.timestamp.clone()),
            date: local
                .as_ref()
                .map(|time| time.format("%d/%m/%Y").to_string())
                .unwrap_or_default(),
            time: local
                .as_ref()
                .map(|time| time.format("%H:%M").to_string())
                .unwrap_or_else(|| message.timestamp.clone()),
            system_activity: Some(activity),
            ..Default::default()
        };
    }
    if let Some(shape) = message.card_wire_shape {
        crate::live_trace::record("workflow_card_wire_shape_v1", 0, usize::from(shape), 0);
    }
    if crate::avatars::person_id(&message.sender_mri).is_none() {
        crate::live_trace::record("avatar_sender_non_person", 0,
            usize::from(message.sender_mri.starts_with("28:")), usize::from(message.application_id.is_some()));
    }
    let typed_quotes = crate::quoted_reply::split_all(&message.raw);
    let quoted_contexts = typed_quotes
        .as_ref()
        .map(|(contexts, _)| contexts.clone())
        .unwrap_or_default();
    let typed_quote = typed_quotes.and_then(|(contexts, body)| {
        contexts
            .into_iter()
            .next()
            .map(|context| (context, body))
    });
    let (quoted_parent, quoted_html) = typed_quote.as_ref().map(|(context,body)|(Some(context.message_id.clone()),body.clone()))
        .unwrap_or_else(||ost::api::split_reply_quote(&message.raw));
    let has_files = !message.files.is_empty();
    let raw_body = if quoted_parent.is_some() {
        quoted_html
    } else {
        message.raw.clone()
    };
    let quote_details = typed_quote.as_ref().map(|(context,_)|(context.author.clone(),context.preview.clone())).or_else(||quoted_parent
        .as_ref()
        .and_then(|_| quoted_reply_details(&message.raw)));
    let mut current_rich = crate::message_body::Document::from_html_with_files(&raw_body, &message.files)
        .filter(|document| !document.blocks.is_empty());
    if crate::live_trace::enabled() {
        let raw_has_table = raw_body.to_ascii_lowercase().contains("<table");
        let parsed_table_blocks = current_rich.as_ref().map_or(0, |document| {
            document
                .blocks
                .iter()
                .filter(|block| block.table.is_some())
                .count()
        });
        if raw_has_table || parsed_table_blocks > 0 {
            crate::live_trace::record(
                "message_table_parse_v1",
                0,
                parsed_table_blocks,
                usize::from(raw_has_table),
            );
        }
    }
    let images = current_rich.as_ref().map(crate::message_body::Document::inline_images).unwrap_or_default();
    if let Some(document)=&mut current_rich{document.resolve_mentions(message.mention_properties.as_ref(),user_id);}
    let is_mine = own_message_identity(&message.sender_mri, user_id);
    let mentions_me=current_rich.as_ref().is_some_and(|document|match document.mention_badge(){
        crate::mentions::Badge::Person=>true,
        crate::mentions::Badge::Everyone=>!is_mine,
        crate::mentions::Badge::None=>false,
    });
    let forwarded = message.forwarded.map(|context| {
        let author_id = context
            .sender_mri
            .as_deref()
            .and_then(crate::avatars::person_id);
        let author = author_id
            .as_ref()
            .and_then(|id| known_authors.get(id))
            .cloned();
        let timestamp = context.arrival_time;
        let raw_content = context.content.unwrap_or_default();
        let rich = crate::message_body::Document::from_html(&raw_content)
            .filter(|document| !document.blocks.is_empty())
            .map(std::sync::Arc::new);
        let content = rich.as_ref().map_or_else(
            || raw_content.clone(),
            |document| document.clipboard_payload().text,
        );
        ForwardedMessagePreview {
            message_id: context.message_id,
            sender_mri: context.sender_mri,
            author_id,
            author,
            timestamp,
            subject: context.channel_subject,
            message_type: context.message_type,
            announcement: context.announcement == Some(true),
            deleted: context.deleted == Some(true),
            content,
            rich,
        }
    });
    let duplicate_forward_content = forwarded.as_ref().is_some_and(|context| {
        !context.content.trim().is_empty()
            && context.content.trim().eq_ignore_ascii_case(message.content.trim())
    });
    let quoted_plain = if typed_quote.is_some() {
        current_rich.as_ref().map(|doc| doc.clipboard_payload().text.trim().to_owned())
    } else {
        None
    };
    let rich = if duplicate_forward_content {
        None
    } else {
        current_rich.map(std::sync::Arc::new)
    };
    let local = chrono::DateTime::parse_from_rfc3339(&message.timestamp)
        .ok()
        .map(|time| time.with_timezone(&chrono::Local));
    GraphMessage {
        id: message.id,
        mentions_me,
        quoted_context: typed_quote.as_ref().map(|(context,_)|context.clone()),
        quoted_contexts,
        client_message_id: message.client_message_id,
        timestamp: local
            .as_ref()
            .map(|time| time.with_timezone(&chrono::Utc).to_rfc3339())
            .unwrap_or_else(|| message.timestamp.clone()),
        date: local
            .as_ref()
            .map(|time| time.format("%d/%m/%Y").to_string())
            .unwrap_or_default(),
        author: crate::sender_names::resolve(&message.sender,Some(&message.sender_mri),known_authors),
        author_id: crate::avatars::person_id(&message.sender_mri).or_else(|| {
            message.application_id.as_deref().and_then(crate::avatars::application_id)
                .map(|id| format!("app:{id}"))
        }).or_else(|| message.sender_mri.strip_prefix("28:")
            .and_then(crate::avatars::person_id).map(|id| format!("bot:{id}"))),
        time: local
            .as_ref()
            .map(|time| time.format("%H:%M").to_string())
            .unwrap_or_else(|| message.timestamp.clone()),
        body: if duplicate_forward_content {
            String::new()
        } else if has_files {
            rich.as_ref().map(|doc| doc.clipboard_payload().text.trim().to_owned()).unwrap_or_default()
        } else if typed_quote.is_some() {
            quoted_plain.unwrap_or_default()
        } else if message.content.is_empty() && images.is_empty() && forwarded.is_none() {
            "[Anexo]".into()
        } else {
            message.content
        },
        rich,
        is_mine,
        is_deleted: false,
        images,
        reply_to: message.reply_to.or(quoted_parent),
        quoted_author: quote_details.as_ref().map(|(author, _)| author.clone()),
        quoted_body: quote_details.map(|(_, body)| body),
        forwarded,
        reactions: message.reaction_properties.as_ref().map(crate::reactions::from_properties).unwrap_or(message.reactions),
        files: message.files,
        importance: message.importance,
        edited: message.edited,
        system_activity: None,
    }
}

fn native_error(error: impl std::fmt::Display) -> String {
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("teams-cli login")
        || lower.contains("skype token expired")
        || lower.contains("graph token expired")
        || lower.contains("aad token expired")
        || lower.contains("401 unauthorized")
    {
        return crate::i18n::tr("The Teams session expired.").into();
    }
    format!("Teams: {text}")
}

pub fn load_chats(session: TeamsSession) -> Result<LoadedChats, String> {
    let client = session.native_client()?;
    let (fallback_id, fallback_name) = session.account_hint();
    let (chats, user) = runtime()?.block_on(async {
        // Reuse the same /me response already loaded with the chat directory;
        // profile display fields do not need another request or token scope.
        let user = match client.graph_get("/me").await {
            Ok(response) => response.json::<OwnProfile>().await.ok(),
            Err(_) => None,
        };
        let owner = user
            .as_ref()
            .map(|user| user.id.as_str())
            .unwrap_or(&fallback_id);
        let chats = ost::api::list_chats_data_for_owner(&client, 100, owner)
            .await
            .map_err(native_error)?;
        Ok::<_, String>((chats, user))
    })?;
    let (user_id, user_name, user_email, company_name) = match user {
        Some(user) => {
            let email = user
                .mail
                .filter(|value| !value.trim().is_empty())
                .or(user.user_principal_name)
                .unwrap_or_default();
            (
                user.id,
                user.display_name.unwrap_or(fallback_name),
                email,
                user.company_name.unwrap_or_default(),
            )
        }
        None => (fallback_id, fallback_name, String::new(), String::new()),
    };
    let chats = chats
        .into_iter()
        .map(|chat| chat_summary(chat, &user_id, &user_name))
        .collect();
    let chats = reconcile_chat_directory(&[], chats, None);
    Ok(LoadedChats {
        session,
        user_id,
        user_name,
        user_email,
        company_name,
        chats,
    })
}

fn localize_system_preview(body: &str) -> Option<String> {
    let trimmed = body.trim();
    match trimmed {
        "Added to the chat" => Some(crate::i18n::tr("Added to the chat").into()),
        "Removed from the chat" => Some(crate::i18n::tr("Removed from the chat").into()),
        "Cleared the group name" => Some(crate::i18n::tr("Cleared the group name").into()),
        "Updated the chat" => Some(crate::i18n::tr("Updated the chat").into()),
        "Call" => Some(crate::i18n::tr("Call").into()),
        _ => trimmed
            .strip_prefix("Renamed the group to ")
            .map(str::trim)
            .filter(|topic| !topic.is_empty())
            .map(|topic| {
                crate::i18n::format("Renamed the group to {topic}", &[("topic", &topic)])
            }),
    }
}

pub fn is_system_activity_preview(preview: &str) -> bool {
    let trimmed = preview.trim();
    if trimmed.contains("8:orgid:") || trimmed.contains("8:teamsvisitor:") {
        return true;
    }
    if matches!(
        trimmed,
        "Added to the chat"
            | "Removed from the chat"
            | "Cleared the group name"
            | "Updated the chat"
    ) || trimmed.starts_with("Renamed the group to ")
    {
        return true;
    }
    trimmed == crate::i18n::tr("Added to the chat")
        || trimmed == crate::i18n::tr("Removed from the chat")
        || trimmed == crate::i18n::tr("Cleared the group name")
        || trimmed == crate::i18n::tr("Updated the chat")
}

fn chat_summary(chat: ost::api::ChatInfo, owner: &str, own_name: &str) -> ChatSummary {
    let mine = chat.last_message_sender_mri.as_deref().and_then(|sender| {
        let owner = crate::avatars::person_id(owner)?;
        let sender = crate::avatars::person_id(sender)?;
        Some(sender == owner)
    });
    let preview = chat
        .last_message_preview
        .as_deref()
        .map(|body| {
            if let Some(system_preview) = localize_system_preview(body) {
                system_preview
            } else if mine == Some(true) {
                let body = collapse_preview_text(body);
                let body = if body.is_empty() { "Mensagem" } else { body.as_str() };
                format!("Você: {body}")
            } else {
                // A known other sender must not become "Você" just because the
                // display name matches the account. Without an id, the name remains the fallback.
                conversation_preview(
                    chat.is_group,
                    chat.last_message_sender.as_deref(),
                    body,
                    if mine == Some(false) { "" } else { own_name },
                )
            }
        })
        .unwrap_or_else(|| "Sem mensagens".into());
    let self_chat = is_self_chat_thread(&chat.id);
    let is_group = !self_chat && chat.is_group;
    ChatSummary {
        person_id: if self_chat {
            crate::avatars::person_id(owner)
        } else if is_group {
            None
        } else {
            crate::avatars::direct_peer(&chat.id, owner)
        },
        is_group,
        group_avatar: if self_chat {
            Default::default()
        } else {
            crate::avatars::GroupHint {
                picture: chat.picture,
                meeting: chat.is_meeting,
            }
        },
        last_message_time: chat.last_message_time,
        last_message_is_mine: mine,
        muted: chat.muted,
        hidden: chat.hidden,
        unread: chat.unread,
        active_call: if self_chat { None } else { chat.active_call },
        has_thread_properties: chat.has_thread_properties,
        has_pinned_items_property: chat.has_pinned_items_property,
        pinned_message_ids: chat.pinned_items,
        id: chat.id,
        title: if self_chat {
            self_chat_title(own_name)
        } else {
            chat.name
        },
        peer_name_verified: if self_chat {
            !own_name.trim().is_empty()
        } else {
            chat.peer_name_verified
        },
        subtitle: if self_chat {
            crate::i18n::tr("Chat with yourself").into()
        } else if is_group {
            "Conversa em grupo".into()
        } else {
            "Conversa direta".into()
        },
        preview,
    }
}

fn collapse_preview_text(body: &str) -> String {
    body.replace(['\u{200b}', '\u{feff}'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolve a direct chat's peer without guessing from a display name. The
/// native roster supplies identities; no Graph chat-members grant is needed.
pub fn conversation_preview(group: bool, sender: Option<&str>, body: &str, own_name: &str) -> String {
    let sender = sender.unwrap_or_default().trim();
    let body = collapse_preview_text(body);
    let body = if body.is_empty() { "Mensagem" } else { body.as_str() };
    if !sender.is_empty() && sender == own_name.trim() {
        format!("Você: {body}")
    } else if group && !sender.is_empty() {
        format!("{}: {body}", sender.split_whitespace().next().unwrap_or(sender))
    } else { body.to_owned() }
}

/// The list paints the sender and the message in different colors.
/// Only the prefix written by [`conversation_preview`] splits: "Você" anywhere,
/// and a single-word sender in a group. A direct chat keeps "Reunião: amanhã" whole.
pub fn split_preview_sender(preview: &str, group: bool) -> Option<(&str, &str)> {
    let (name, body) = preview.split_once(": ")?;
    if name.is_empty() || body.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    (name == "Você" || group).then_some((name, body))
}

/// Read-only avatar metadata from the native thread response. Unlike the
/// directory view model, this retains picture and the roster for group images.
pub fn avatar_group_info(session: &TeamsSession, thread_id: &str, owner: &str) -> Result<crate::avatars::GroupInfo, String> {
    let client = session.native_client()?;
    runtime()?.block_on(avatar_group_info_with(&client, thread_id, owner))
}

async fn avatar_json(response: reqwest::Response) -> Result<Value, String> {
    avatar_json_limited(response, 1024 * 1024).await
}

async fn avatar_json_limited(mut response: reqwest::Response, limit: usize) -> Result<Value, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(native_error)? {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err("Os dados do avatar excedem o limite local.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Os dados do avatar são inválidos.".into())
}

fn merge_roster_into_thread(thread: &mut Value, roster: &Value) {
    if let Some(members) = roster.get("members").and_then(Value::as_array) {
        thread["members"] = Value::Array(members.clone());
    }
    if thread.get("totalMemberCount").is_none()
        && let Some(count) = roster.get("totalMemberCount").filter(|count| {
            count.as_u64().is_some_and(|value| value > 0)
                || count.as_i64().is_some_and(|value| value > 0)
        })
    {
        thread["totalMemberCount"] = count.clone();
    }
}

async fn avatar_group_info_with(client: &ost::api::client::TeamsClient, thread_id: &str, owner: &str) -> Result<crate::avatars::GroupInfo, String> {
    let service = validated_chat_service_url(&client.chat_service_url())?;
    let thread_id = validated_thread_id(thread_id)?;
    let url = service.join(&format!("/v1/threads/{}?view=msnp24Equivalent", urlencoding::encode(&thread_id)))
        .map_err(|_| "Não foi possível preparar o perfil do grupo.".to_owned())?.to_string();
    let mut value = avatar_json(client.chat_get(&url).await.map_err(native_error)?).await?;
    let thread = if value.get("thread").is_some() { &mut value["thread"] } else { &mut value };
    let preview = crate::avatars::parse_group_info(thread, owner)?;
    if !preview.meeting && thread.get("members").and_then(Value::as_array).is_none() {
        let url = group_members_endpoint(&client.chat_service_url(), &thread_id)?;
        let roster = match client.chat_get(&url).await {
            Ok(response) => avatar_json(response).await,
            Err(error) => Err(native_error(error)),
        };
        match roster {
            Ok(roster) => merge_roster_into_thread(thread, &roster),
            Err(_) if preview.picture.is_some() => return Ok(preview),
            Err(error) => return Err(error),
        }
    }
    crate::avatars::parse_group_info(&value, owner)
}

/// Resolves a bot/application icon by catalog identity, never by display name.
pub fn public_application_icon_bytes(value: &str) -> Result<Vec<u8>, String> {
    runtime()?.block_on(crate::avatar_assets::download(value))
}

pub fn application_icon_url(session: &TeamsSession, app: &str) -> Result<String, String> {
    let id = crate::avatars::application_id(app).ok_or("A identidade do aplicativo é inválida.")?;
    let client = session.native_client()?;
    runtime()?.block_on(async {
        let endpoint = ost::api::apps::definitions_url(&client.middle_tier_url());
        let response = client.mt_post(&endpoint, &serde_json::json!([id]))
            .await.map_err(native_error)?;
        crate::live_trace::record("avatar_app_catalog_http", 0, usize::from(response.status().as_u16()), 0);
        let value = avatar_json(response).await?;
        application_icon_from_catalog(&value, &id)
            .ok_or_else(|| "O catálogo não informou o ícone do aplicativo.".into())
    })
}

pub fn bot_icon_url(session: &TeamsSession, bot: &str) -> Result<String, String> {
    let bot = crate::avatars::person_id(bot).ok_or("A identidade do bot é inválida.")?;
    let client = session.native_client()?;
    runtime()?.block_on(async {
        let endpoint = format!("{}/beta/users/apps/definitionsv2", client.middle_tier_url().trim_end_matches('/'));
        let response = client.mt_get(&endpoint).await.map_err(|error| {
            let error = native_error(error);
            let code = [401, 403, 404, 429, 500, 502, 503, 504].into_iter().find(|code| error.contains(&code.to_string())).unwrap_or(0);
            crate::live_trace::record("avatar_bot_catalog_failed", 0, code, 0);
            error
        })?;
        crate::live_trace::record("avatar_bot_catalog_http", 0, usize::from(response.status().as_u16()), 0);
        let value = avatar_json_limited(response, 4 * 1024 * 1024).await?;
        bot_icon_from_catalog(&value, &bot).ok_or_else(|| "Não há definição única para o bot.".into())
    })
}

fn bot_icon_from_catalog(value: &Value, bot: &str) -> Option<String> {
    fn visit(value: &Value, bot: &str, matches: &mut HashMap<String, String>) {
        match value {
            Value::Object(object) => {
                let matched = object.get("bots").and_then(Value::as_array).is_some_and(|bots| bots.iter().any(|item| {
                    item.get("id").and_then(Value::as_str).is_some_and(|id| id.strip_prefix("28:").unwrap_or(id).eq_ignore_ascii_case(bot))
                }));
                if matched {
                    if let (Some(id), Some(icon)) = (object.get("id").and_then(Value::as_str), object.get("largeImageUrl").and_then(Value::as_str).or_else(|| object.get("icons")?.get("color")?.as_str())) {
                        if icon.len() <= 8192 { matches.insert(id.into(), icon.into()); }
                    }
                }
                for child in object.values() { visit(child, bot, matches); }
            }
            Value::Array(items) => for child in items { visit(child, bot, matches); },
            _ => {}
        }
    }
    let mut matches = HashMap::new();
    visit(value, bot, &mut matches);
    (matches.len() == 1).then(|| matches.into_values().next()).flatten()
}

fn application_icon_from_catalog(value: &Value, app: &str) -> Option<String> {
    let definition = ost::api::apps::definition_for(value, app)?;
    definition.get("largeImageUrl").and_then(Value::as_str)
        .or_else(|| definition.get("icons")?.get("color")?.as_str())
        .filter(|url| url.len() <= 8192).map(str::to_owned)
}

pub fn chat_peer(
    session: &TeamsSession,
    chat_id: &str,
    owner: &str,
) -> Result<Option<String>, String> {
    let Some(owner) = crate::avatars::person_id(owner) else {
        return Ok(None);
    };
    let client = session.native_client()?;
    let members = runtime()?.block_on(async {
        let url = format!(
            "{}/v1/threads/{}/members",
            client.chat_service_url(),
            urlencoding::encode(chat_id)
        );
        let response = client.chat_get(&url).await.map_err(native_error)?;
        let value = response.json::<Value>().await.map_err(native_error)?;
        ost::api::parse_thread_members(&value).map_err(native_error)
    })?;
    let mut peers: Vec<String> = members
        .into_iter()
        .filter_map(|member| {
            crate::avatars::person_id(member.user_id.as_deref().unwrap_or(&member.mri))
        })
        .filter(|id| id != &owner)
        .collect();
    peers.sort();
    peers.dedup();
    Ok(if peers.len() == 1 { peers.pop() } else { None })
}

pub fn load_chat_page(
    session: TeamsSession,
    chat_id: &str,
    user_id: &str,
    before: Option<&str>,
) -> Result<(TeamsSession, MessagePage), String> {
    load_chat_page_with_updates(session, chat_id, user_id, before, &[])
}

pub fn refresh_chat_page(
    session: TeamsSession,
    chat_id: &str,
    user_id: &str,
    message_updates: &[String],
) -> Result<(TeamsSession, MessagePage), String> {
    load_chat_page_with_updates(session, chat_id, user_id, None, message_updates)
}

fn load_chat_page_with_updates(
    session: TeamsSession,
    chat_id: &str,
    user_id: &str,
    before: Option<&str>,
    message_updates: &[String],
) -> Result<(TeamsSession, MessagePage), String> {
    let client = session.native_teams_client()?;
    if let Some(before) = before {
        validate_history_link(before, &client.chat_service_url(), chat_id)?;
    }
    let page = runtime()?.block_on(read_chat_page(&client, chat_id, before, message_updates))?;
    let mut known_authors = page
        .messages
        .iter()
        .filter_map(|message| {
            let id = crate::avatars::person_id(&message.sender_mri)?;
            crate::sender_names::known(&message.sender)?;
            Some((id, message.sender.clone()))
        })
        .collect::<HashMap<_, _>>();
    let mut missing_activity_ids = Vec::new();
    let mut seen_missing = std::collections::HashSet::new();
    // Messages arrive oldest-first; resolve the newest visible ThreadActivity events first.
    for msg in page.messages.iter().rev() {
        if let Some(kind) = msg.message_type.as_deref() {
            if matches!(
                kind,
                "ThreadActivity/AddMember"
                    | "ThreadActivity/DeleteMember"
                    | "ThreadActivity/TopicUpdate"
            ) {
                for mri in extract_xml_tags(&msg.raw, "initiator")
                    .into_iter()
                    .chain(extract_xml_tags(&msg.raw, "target"))
                {
                    if let Some(id) = crate::avatars::person_id(&mri) {
                        if !known_authors.contains_key(&id) && seen_missing.insert(id.clone()) {
                            missing_activity_ids.push(id);
                            if missing_activity_ids.len() >= 32 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if missing_activity_ids.len() >= 32 {
            break;
        }
    }
    if !missing_activity_ids.is_empty() {
        let fetched = runtime()?.block_on(async {
            let mut resolved = Vec::new();
            for chunk in missing_activity_ids.chunks(8) {
                let lookups = chunk.iter().cloned().map(|id| {
                    let client = &client;
                    async move {
                        let path = mention_directory_path(&id)?;
                        let resp = client.graph_get(&path).await.ok()?;
                        let value = resp.json::<Value>().await.ok()?;
                        let name = directory_display_name(&value, &id)?;
                        Some((id, name))
                    }
                });
                for found in futures::future::join_all(lookups).await.into_iter().flatten() {
                    resolved.push(found);
                }
            }
            resolved
        });
        for (id, name) in fetched {
            known_authors.insert(id, name);
        }
    }
    let effective_user_id;
    let owner_id = if !user_id.trim().is_empty() {
        user_id
    } else {
        effective_user_id = session.account_hint().0;
        effective_user_id.as_str()
    };
    let messages: Vec<_> = page.messages.into_iter()
        .map(|message| message_from_native_with_authors(message, owner_id, &known_authors)).collect();
    let own_count = messages.iter().filter(|message| message.is_mine).count();
    crate::live_trace::record("message_ownership_totals", 0, own_count, messages.len() - own_count);
    Ok((
        session,
        MessagePage {
            messages,
            before: page.backward_link,
        },
    ))
}

async fn read_chat_page(
    client: &ost::api::client::TeamsClient,
    chat_id: &str,
    before: Option<&str>,
    message_updates: &[String],
) -> Result<ost::api::MessagesPage, String> {
    let mut page = ost::api::read_messages_page(client, chat_id, 50, before)
        .await
        .map_err(native_error)?;
    let responses = futures::future::join_all(
        message_updates.iter().map(|id| ost::api::read_message_with_client(client, chat_id, id)),
    ).await;
    let failed = responses.iter().filter(|result| result.is_err()).count();
    if failed != 0 {
        crate::live_trace::record("message_update_reads_failed", 0, failed, message_updates.len());
    }
    for message in responses.into_iter().filter_map(|result| result.ok().flatten()) {
        if let Some(recent) = page.messages.iter_mut().find(|recent| recent.id == message.id) {
            *recent = message;
        } else {
            page.messages.push(message);
        }
    }
    Ok(page)
}

fn validate_history_link(link: &str, service: &str, chat_id: &str) -> Result<(), String> {
    let link = url::Url::parse(link).map_err(|_| "Link de histórico inválido.".to_owned())?;
    let base = url::Url::parse(service).map_err(|_| "Servidor de chat inválido.".to_owned())?;
    let expected = format!("/v1/users/ME/conversations/{chat_id}/messages");
    let path =
        urlencoding::decode(link.path()).map_err(|_| "Link de histórico inválido.".to_owned())?;
    if link.origin() != base.origin()
        || path != expected
        || !link.username().is_empty()
        || link.password().is_some()
    {
        return Err("O histórico retornou um endereço inesperado.".into());
    }
    Ok(())
}

pub fn load_teams(session: TeamsSession) -> Result<(TeamsSession, Vec<TeamSummary>), String> {
    let mut next = Some(format!("{GRAPH_ROOT}/me/joinedTeams"));
    let mut teams = Vec::new();
    while let Some(url) = next {
        validate_graph_page(&url)?;
        let page: GraphPage<TeamDto> = request_json(&session, &url)?;
        teams.extend(page.value.into_iter().map(|t| TeamSummary {
            id: t.id,
            name: t.display_name,
        }));
        next = page.next_link;
    }
    Ok((session, teams))
}

pub fn load_channels(
    session: TeamsSession,
    team_id: &str,
) -> Result<(TeamsSession, Vec<ChannelSummary>), String> {
    let id = urlencoding::encode(team_id);
    let mut next = Some(format!(
        "{GRAPH_ROOT}/teams/{id}/channels?$select=id,displayName,membershipType"
    ));
    let mut channels = Vec::new();
    while let Some(url) = next {
        validate_graph_page(&url)?;
        let page: GraphPage<ChannelDto> = request_json(&session, &url)?;
        channels.extend(page.value.into_iter().map(|c| ChannelSummary {
            id: c.id,
            name: c.display_name,
        }));
        next = page.next_link;
    }
    Ok((session, channels))
}

fn validate_graph_page(url: &str) -> Result<(), String> {
    if !url.starts_with(&format!("{GRAPH_ROOT}/")) {
        Err("Microsoft Graph retornou um link de paginação inválido.".into())
    } else {
        Ok(())
    }
}

pub fn load_channel_messages(
    session: TeamsSession,
    _team_id: &str,
    channel_id: &str,
    user_id: &str,
) -> Result<(TeamsSession, MessagePage), String> {
    load_chat_page(session, channel_id, user_id, None)
}

pub fn send_channel_thread_reply_with_id(
    session: TeamsSession,
    channel_id: &str,
    root_message_id: &str,
    content: &str,
    document: Option<crate::message_body::Document>,
    client_id: &str,
    importance: ost::api::MessageImportance,
) -> Result<(TeamsSession, GraphMessage), String> {
    let client = session.native_client()?;
    let html = document
        .as_ref()
        .map(|doc| doc.to_html())
        .unwrap_or_else(|| ost::api::build_message_html(content));
    let receipt = runtime()?
        .block_on(ost::api::thread_reply_with_importance(
            &client,
            channel_id,
            root_message_id,
            &html,
            client_id,
            importance,
        ))
        .map_err(native_error)?;
    let now = chrono::Local::now();
    Ok((
        session,
        GraphMessage {
            importance,
            id: receipt.id.unwrap_or_else(|| format!("local:{client_id}")),
            client_message_id: Some(client_id.to_owned()),
            timestamp: now.with_timezone(&chrono::Utc).to_rfc3339(),
            date: now.format("%d/%m/%Y").to_string(),
            author: "Você".into(),
            time: now.format("%H:%M").to_string(),
            body: content.to_owned(),
            rich: document.map(std::sync::Arc::new),
            is_mine: true,
            reply_to: Some(root_message_id.to_owned()),
            ..Default::default()
        },
    ))
}

pub fn send_message_with_id(
    session: TeamsSession,
    chat_id: &str,
    content: &str,
    client_id: &str,
) -> Result<(TeamsSession, GraphMessage), String> {
    send_composed_message_with_id(session, chat_id, content, None, client_id, Default::default())
}

pub fn send_composed_message_with_id(
    session: TeamsSession,
    chat_id: &str,
    content: &str,
    document: Option<crate::message_body::Document>,
    client_id: &str,
    importance: ost::api::MessageImportance,
) -> Result<(TeamsSession, GraphMessage), String> {
    let client = session.native_client()?;
    let payload = if let Some(document) = &document {
        let mut body = ost::api::send_message_html_body(&document.to_html());
        crate::mentions::with_metadata(&mut body, crate::mentions::outgoing_metadata(document, chat_id));
        body
    } else {
        ost::api::send_message_body(content)
    };
    let receipt_id = runtime()?.block_on(post_chat_payload(
        &client, chat_id, payload, client_id, importance,
    ))?;
    let now = chrono::Local::now();
    Ok((
        session,
        GraphMessage {
            importance,
            id: receipt_id.unwrap_or_else(|| format!("local:{client_id}")),
            client_message_id: Some(client_id.to_owned()),
            timestamp: now.with_timezone(&chrono::Utc).to_rfc3339(),
            date: now.format("%d/%m/%Y").to_string(),
            author: "Você".into(),
            time: now.format("%H:%M").to_string(),
            body: content.to_owned(),
            rich: document.map(std::sync::Arc::new),
            is_mine: true,
            ..Default::default()
        },
    ))
}

pub fn send_gif_message_with_id(
    session: TeamsSession,
    chat_id: &str,
    gif: &crate::giphy::GifItem,
    caption: &str,
    client_id: &str,
    importance: ost::api::MessageImportance,
) -> Result<(TeamsSession, GraphMessage), String> {
    if !crate::images::valid_media_url(&gif.compose_url) {
        return Err("Endereço de GIF inválido.".into());
    }
    let client = session.native_client()?;
    let html = crate::giphy::giphy_message_html(gif, caption);
    let payload = ost::api::send_message_html_body(&html);
    let receipt_id = runtime()?.block_on(post_chat_payload(
        &client, chat_id, payload, client_id, importance,
    ))?;
    let parsed = crate::message_body::Document::from_html(&html);
    let images = parsed
        .as_ref()
        .map(crate::message_body::Document::inline_images)
        .unwrap_or_default();
    let now = chrono::Local::now();
    Ok((
        session,
        GraphMessage {
            importance,
            id: receipt_id.unwrap_or_else(|| format!("local:{client_id}")),
            client_message_id: Some(client_id.to_owned()),
            timestamp: now.with_timezone(&chrono::Utc).to_rfc3339(),
            date: now.format("%d/%m/%Y").to_string(),
            author: "Você".into(),
            time: now.format("%H:%M").to_string(),
            body: caption.trim().to_owned(),
            images,
            rich: parsed.map(std::sync::Arc::new),
            is_mine: true,
            ..Default::default()
        },
    ))
}

const MAX_VIDEO_CACHE_BYTES: usize = 250 * 1024 * 1024;
const MAX_VIDEO_THUMBNAIL_BYTES: usize = 8 * 1024 * 1024;

fn video_cache_dir() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| std::path::PathBuf::from(home).join(".cache"))
        })
        .unwrap_or_else(std::env::temp_dir);
    base.join("teams-linux-rs").join("videos")
}

fn video_cache_path(key: &str, name: &str) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(key.as_bytes());
    let mut hex = String::with_capacity(32);
    for byte in digest.iter().take(16) {
        hex.push_str(&format!("{byte:02x}"));
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| {
            !ext.is_empty()
                && ext.len() <= 6
                && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| "mp4".into());
    video_cache_dir().join(format!("{hex}.{ext}"))
}

fn encode_graph_share_id(url: &str) -> String {
    use base64::Engine as _;
    format!(
        "u!{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url.as_bytes())
    )
}

pub fn load_video_thumbnail(
    session: TeamsSession,
    share_url: Option<String>,
    object_url: String,
) -> Result<crate::images::LoadedImage, String> {
    let client = session.native_client()?;
    runtime()?.block_on(async move {
        let candidates: Vec<&str> = [share_url.as_deref(), Some(object_url.as_str())]
            .into_iter()
            .flatten()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .collect();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| "Não foi possível carregar a prévia do vídeo.".to_owned())?;
        for url in candidates {
            let share_id = encode_graph_share_id(url);
            let meta_path = format!("/shares/{share_id}/driveItem/thumbnails");
            if let Ok(resp) = client.graph_get(&meta_path).await
                && let Ok(json) = resp.json::<Value>().await
            {
                let thumb_url = json
                    .pointer("/value/0/large/url")
                    .or_else(|| json.pointer("/value/0/medium/url"))
                    .or_else(|| json.pointer("/value/0/small/url"))
                    .and_then(Value::as_str);
                if let Some(thumb_url) = thumb_url
                    && let Ok(img_resp) = http.get(thumb_url).send().await
                    && img_resp.status().is_success()
                    && let Ok(bytes) = img_resp.bytes().await
                    && !bytes.is_empty()
                    && bytes.len() <= MAX_VIDEO_THUMBNAIL_BYTES
                    && let Ok(loaded) = crate::images::decode_image_bytes(&bytes)
                {
                    return Ok(loaded);
                }
            }
            let content_path = format!("/shares/{share_id}/driveItem/thumbnails/0/large/content");
            if let Ok(resp) = client.graph_get_download(&content_path).await
                && let Ok(bytes) = resp.bytes().await
                && !bytes.is_empty()
                && bytes.len() <= MAX_VIDEO_THUMBNAIL_BYTES
                && let Ok(loaded) = crate::images::decode_image_bytes(&bytes)
            {
                return Ok(loaded);
            }
        }
        Err("Prévia do vídeo indisponível.".into())
    })
}

pub fn download_video_to_cache(
    session: TeamsSession,
    share_url: Option<String>,
    object_url: String,
    name: String,
) -> Result<(TeamsSession, std::path::PathBuf), String> {
    let key = share_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(object_url.trim())
        .to_owned();
    let dest = video_cache_path(&key, &name);
    if let Ok(meta) = std::fs::metadata(&dest)
        && meta.len() > 1024
    {
        return Ok((session, dest));
    }
    let client = session.native_client()?;
    let downloaded = runtime()?.block_on(async move {
        let candidates: Vec<&str> = [share_url.as_deref(), Some(object_url.as_str())]
            .into_iter()
            .flatten()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .collect();
        let mut last_err = "Não foi possível baixar o vídeo.".to_owned();
        for url in candidates {
            let share_id = encode_graph_share_id(url);
            let content_path = format!("/shares/{share_id}/driveItem/content");
            match client.graph_get_download(&content_path).await {
                Ok(mut resp) => {
                    if let Some(parent) = dest.parent() {
                        std::fs::create_dir_all(parent)
                            .map_err(|_| "Não foi possível preparar o cache de vídeo.".to_owned())?;
                    }
                    let part = dest.with_extension("part");
                    let mut file = std::fs::File::create(&part)
                        .map_err(|_| "Não foi possível salvar o vídeo em cache.".to_owned())?;
                    let mut written: usize = 0;
                    use std::io::Write as _;
                    let mut stream_err = None;
                    while let Some(chunk) = resp.chunk().await.transpose() {
                        match chunk {
                            Ok(bytes) => {
                                written = written.saturating_add(bytes.len());
                                if written > MAX_VIDEO_CACHE_BYTES {
                                    stream_err =
                                        Some("O vídeo ultrapassa o limite de 250 MB.".to_owned());
                                    break;
                                }
                                if file.write_all(&bytes).is_err() {
                                    stream_err =
                                        Some("Falha ao gravar o vídeo no disco.".to_owned());
                                    break;
                                }
                            }
                            Err(_) => {
                                stream_err =
                                    Some("Download do vídeo interrompido.".to_owned());
                                break;
                            }
                        }
                    }
                    drop(file);
                    if let Some(err) = stream_err {
                        let _ = std::fs::remove_file(&part);
                        last_err = err;
                        continue;
                    }
                    if written == 0 {
                        let _ = std::fs::remove_file(&part);
                        last_err = "O servidor retornou um vídeo vazio.".into();
                        continue;
                    }
                    std::fs::rename(&part, &dest)
                        .map_err(|_| "Não foi possível finalizar o arquivo de vídeo.".to_owned())?;
                    return Ok(dest);
                }
                Err(err) => {
                    last_err = native_error(err);
                }
            }
        }
        Err(last_err)
    })?;
    Ok((session, downloaded))
}

async fn chat_file_recipients(
    client: &ost::api::client::TeamsClient,
    chat_id: &str,
    owner_id: &str,
) -> Vec<ost::api::FileRecipient> {
    if is_self_chat_thread(chat_id) || chat_id.ends_with("@thread.tacv2") {
        return Vec::new();
    }
    let owner = crate::avatars::person_id(owner_id);
    let mut member_ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Ok(url) = group_members_endpoint(&client.chat_service_url(), chat_id) {
        if let Ok(response) = client.chat_get(&url).await {
            if let Ok(value) = response.json::<Value>().await {
                if let Ok(members) = parse_chat_members(&value) {
                    for member in members {
                        let Some(id) = member.person_id.as_deref().and_then(crate::avatars::person_id) else {
                            continue;
                        };
                        if owner.as_deref() == Some(id.as_str()) {
                            continue;
                        }
                        if seen.insert(id.clone()) {
                            member_ids.push(id);
                            if member_ids.len() >= MENTION_NAME_FILL_MAX {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    if member_ids.is_empty() {
        if let Some(owner_guid) = owner.as_deref() {
            if let Some(peer) = crate::avatars::direct_peer(chat_id, owner_guid) {
                member_ids.push(peer);
            }
        }
    }
    let mut recipients = Vec::with_capacity(member_ids.len());
    for chunk in member_ids.chunks(8) {
        let lookups = chunk.iter().cloned().map(|id| async move {
            let path = format!("/users/{id}?$select=mail,userPrincipalName");
            let email = match client.graph_get(&path).await {
                Ok(resp) => resp.json::<Value>().await.ok().and_then(|user| {
                    user.get("mail")
                        .or_else(|| user.get("userPrincipalName"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| s.contains('@') && !s.chars().any(char::is_control))
                        .map(str::to_owned)
                }),
                Err(_) => None,
            };
            match email {
                Some(mail) => ost::api::FileRecipient::Email(mail),
                None => ost::api::FileRecipient::ObjectId(id),
            }
        });
        recipients.extend(futures::future::join_all(lookups).await);
    }
    recipients
}

/// Upload one or more documents and publish their native chat file references
/// together in a single Teams message. Progress is reported as uploaded bytes
/// over total bytes across the batch.
pub async fn upload_files_with_progress(
    session: TeamsSession,
    chat_id: String,
    owner_id: String,
    files: Vec<(String, String)>,
    client_message_id: String,
    verify_first: bool,
    caption: String,
    caption_html: Option<String>,
    importance: ost::api::MessageImportance,
    progress: impl Fn(u64, u64) + Sync,
) -> Result<(TeamsSession, GraphMessage), String> {
    let client = session.native_client()?;
    let recipients = chat_file_recipients(&client, &chat_id, &owner_id).await;
    let skip_sharing = is_self_chat_thread(&chat_id);
    let verified: Vec<ost::api::VerifiedLocalFile<'_>> = files
        .iter()
        .map(|(path, sha256)| ost::api::VerifiedLocalFile {
            local_path: path.as_str(),
            expected_sha256: sha256.as_str(),
        })
        .collect();
    let uploaded = ost::api::upload_files_data_idem_verified_with_options(
        &client,
        &chat_id,
        &verified,
        Some(&progress),
        &client_message_id,
        verify_first,
        ost::api::UploadOptions {
            caption_html: caption_html.as_deref(),
            recipients: &recipients,
            skip_sharing,
            importance,
        },
    )
    .await
    .map_err(|error| {
        if error.downcast_ref::<ost::api::UploadFileChanged>().is_some() {
            "O arquivo foi alterado depois de anexado. Remova e anexe novamente.".to_owned()
        } else {
            native_error(error)
        }
    })?;
    let now = chrono::Local::now();
    let timestamp = now.with_timezone(&chrono::Utc).to_rfc3339();
    let file_refs: Vec<ost::api::ChatFileRef> = uploaded
        .into_iter()
        .map(|file| {
            let object_url = file.web_url.unwrap_or_default();
            ost::api::ChatFileRef {
                preview: None,
                attachment_id: file.attachment_id,
                name: file.name.clone(),
                file_type: file
                    .name
                    .rsplit_once('.')
                    .map(|(_, extension)| extension.to_ascii_lowercase()),
                object_url,
                share_url: file.share_url,
                sender: Some("Você".to_owned()),
                time: Some(timestamp.clone()),
            }
        })
        .collect();
    Ok((
        session,
        GraphMessage {
            id: format!("local:{client_message_id}"),
            client_message_id: Some(client_message_id),
            timestamp,
            date: now.format("%d/%m/%Y").to_string(),
            author: "Você".into(),
            time: now.format("%H:%M").to_string(),
            body: caption,
            is_mine: true,
            importance,
            files: file_refs,
            ..Default::default()
        },
    ))
}

/// Upload one document and publish its native chat file reference.
/// Progress is reported as uploaded bytes over total bytes.
#[allow(dead_code)]
pub async fn upload_file_with_progress(
    session: TeamsSession,
    chat_id: String,
    owner_id: String,
    local_path: String,
    expected_sha256: String,
    client_message_id: String,
    verify_first: bool,
    caption: String,
    caption_html: Option<String>,
    progress: impl Fn(u64, u64) + Sync,
) -> Result<(TeamsSession, GraphMessage), String> {
    let client = session.native_client()?;
    let recipients = chat_file_recipients(&client, &chat_id, &owner_id).await;
    let skip_sharing = is_self_chat_thread(&chat_id);
    let file = ost::api::upload_file_data_idem_verified_with_options(
        &client,
        &chat_id,
        &local_path,
        Some(&progress),
        &client_message_id,
        verify_first,
        &expected_sha256,
        ost::api::UploadOptions {
            caption_html: caption_html.as_deref(),
            recipients: &recipients,
            skip_sharing,
            importance: Default::default(),
        },
    )
    .await
    .map_err(|error| {
        if error.downcast_ref::<ost::api::UploadFileChanged>().is_some() {
            "O arquivo foi alterado depois de anexado. Remova e anexe novamente.".to_owned()
        } else {
            native_error(error)
        }
    })?;
    let now = chrono::Local::now();
    let object_url = file.web_url.unwrap_or_default();
    let file_ref = ost::api::ChatFileRef {
            preview: None,
        attachment_id: file.attachment_id,
        name: file.name.clone(),
        file_type: file
            .name
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase()),
        object_url,
        share_url: file.share_url,
        sender: Some("Você".to_owned()),
        time: Some(now.with_timezone(&chrono::Utc).to_rfc3339()),
    };
    Ok((
        session,
        GraphMessage {
            id: format!("local:{client_message_id}"),
            client_message_id: Some(client_message_id),
            timestamp: now.with_timezone(&chrono::Utc).to_rfc3339(),
            date: now.format("%d/%m/%Y").to_string(),
            author: "Você".into(),
            time: now.format("%H:%M").to_string(),
            body: caption,
            is_mine: true,
            files: vec![file_ref],
            ..Default::default()
        },
    ))
}

async fn post_chat_payload(
    client: &ost::api::client::TeamsClient,
    chat_id: &str,
    mut payload: Value,
    client_id: &str,
    importance: ost::api::MessageImportance,
) -> Result<Option<String>, String> {
    importance.apply_to_chat(&mut payload);
    payload["clientmessageid"] = serde_json::json!(client_id);
    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages",
        client.chat_service_url(),
        chat_id
    );
    let response = client.chat_post(&url, &payload).await.map_err(native_error)?;
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let text = response.text().await.unwrap_or_default();
    Ok(ost::api::sent_id_from_response(location.as_deref(), &text))
}
async fn post_quote_with_client(
    client: &ost::api::client::TeamsClient,
    chat_id: &str,
    context: &crate::quoted_reply::Context,
    html: &str,
    client_id: &str,
    metadata: Option<Value>,
    importance: ost::api::MessageImportance,
) -> Result<Option<String>, String> {
    let mut payload = context.body(html)?;
    crate::mentions::with_metadata(&mut payload, metadata);
    post_chat_payload(client, chat_id, payload, client_id, importance).await
}

pub fn send_reply_message_with_id(
    session: TeamsSession,
    chat_id: &str,
    parent_id: &str,
    parent_author: &str,
    parent_body: &str,
    context: Option<&crate::quoted_reply::Context>,
    content: &str,
    document: Option<crate::message_body::Document>,
    client_id: &str,
    importance: ost::api::MessageImportance,
) -> Result<(TeamsSession, GraphMessage), String> {
    let context = context
        .ok_or("Não foi possível identificar o autor da citação. Reabra a conversa e tente novamente.")?;
    let html = document
        .as_ref()
        .map(|doc| doc.to_html())
        .unwrap_or_else(|| ost::api::build_message_html(content));
    let client = session.native_client()?;
    let receipt = runtime()?.block_on(post_quote_with_client(
        &client,
        chat_id,
        context,
        &html,
        client_id,
        document
            .as_ref()
            .and_then(|doc| crate::mentions::outgoing_metadata(doc, chat_id)),
        importance,
    ))?;
    let now = chrono::Local::now();
    let quoted_body = ost::api::reply_snippet(parent_body);
    Ok((
        session,
        GraphMessage {
            id: receipt.unwrap_or_else(|| format!("local:{client_id}")),
            client_message_id: Some(client_id.to_owned()),
            timestamp: now.with_timezone(&chrono::Utc).to_rfc3339(),
            date: now.format("%d/%m/%Y").to_string(),
            author: "Você".into(),
            time: now.format("%H:%M").to_string(),
            body: content.to_owned(),
            rich: document.map(std::sync::Arc::new),
            is_mine: true,
            reply_to: Some(parent_id.to_owned()),
            quoted_author: Some(parent_author.to_owned()),
            quoted_body: Some(quoted_body),
            importance,
            quoted_context: Some(context.clone()),
            ..Default::default()
        },
    ))
}

pub fn mutate_chat_reaction(
    session: TeamsSession,
    chat_id: &str,
    message_id: &str,
    emoji: &str,
    remove: bool,
) -> Result<(TeamsSession, ()), String> {
    let client = session.native_client()?;
    let request = crate::reactions::request(
        &client.chat_service_url(), chat_id, message_id, emoji, remove,
        chrono::Utc::now().timestamp_millis(),
    )?;
    runtime()?.block_on(send_chat_reaction(&client, request))?;
    Ok((session, ()))
}

async fn send_chat_reaction(client: &ost::api::client::TeamsClient, request: crate::reactions::Request) -> Result<(), String> {
    let result = if request.remove {
        client.chat_delete(&request.url, Some(&request.body)).await
    } else {
        client.chat_put(&request.url, &request.body).await
    };
    result.map(|_| ()).map_err(crate::reactions::request_error)
}

pub fn edit_chat_message(
    session: TeamsSession,
    chat_id: &str,
    message_id: &str,
    content: &str,
    formatting: &crate::message_body::ComposerFormatting,
    context: Option<&crate::quoted_reply::Context>,
    importance: ost::api::MessageImportance,
) -> Result<(TeamsSession, ()), String> {
    let client=session.native_client()?;
    let body = crate::quoted_reply::edited_body(message_id, content, formatting, context, importance)?;
    let url=ost::api::message_url(&client.chat_service_url(),chat_id,message_id);
    runtime()?.block_on(client.chat_put(&url,&body)).map_err(native_error)?;
    Ok((session,()))
}

pub const MAX_PINNED_MESSAGES: usize = 10;

/// Apply a pin or unpin transition matching Teams' `pinnedItems` ordering:
/// newest pinned item goes to index 0, duplicates are collapsed, and the list
/// is bounded to `MAX_PINNED_MESSAGES`.
pub fn apply_pin_mutation(existing: &[String], message_id: &str, pinned: bool) -> Vec<String> {
    let target = message_id.trim();
    let mut next: Vec<String> = existing
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty() && *id != target)
        .map(str::to_owned)
        .collect();
    if pinned && !target.is_empty() {
        next.insert(0, target.to_owned());
        next.truncate(MAX_PINNED_MESSAGES);
    }
    next
}

pub fn merge_pinned_message_ids(primary: &[String], secondary: &[String]) -> Vec<String> {
    let mut merged = Vec::with_capacity(primary.len() + secondary.len());
    for id in primary.iter().chain(secondary.iter()) {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !merged.iter().any(|existing| existing == trimmed) {
            merged.push(trimmed.to_owned());
        }
    }
    merged.truncate(MAX_PINNED_MESSAGES);
    merged
}

pub fn load_pinned_messages(
    session: TeamsSession,
    chat_id: &str,
    user_id: &str,
    fallback_ids: &[String],
    skip_ids: &[String],
) -> Result<(TeamsSession, Vec<String>, Vec<GraphMessage>), String> {
    let client = session.native_teams_client()?;
    let csa_bearer = session.csa_bearer().ok();
    let (pinned_ids, fetched) = runtime()?.block_on(async {
        let (thread_res, pinbar_res) = futures::future::join(
            ost::api::read_thread_pinned_item_ids(&client, chat_id),
            ost::api::read_chat_pinbar_messages(&client, csa_bearer.as_deref(), chat_id),
        )
        .await;
        let pinbar_ids: Vec<String> = pinbar_res
            .as_ref()
            .map(|items| items.iter().map(|item| item.message_id.clone()).collect())
            .unwrap_or_default();
        let thread_ids: Vec<String> = thread_res.as_ref().cloned().unwrap_or_default();
        let mut pinned_ids = match (&thread_res, &pinbar_res) {
            (Err(_), Err(_)) => fallback_ids.to_vec(),
            _ => merge_pinned_message_ids(&pinbar_ids, &thread_ids),
        };
        pinned_ids.truncate(MAX_PINNED_MESSAGES);
        let missing: Vec<String> = pinned_ids
            .iter()
            .filter(|id| !skip_ids.iter().any(|loaded| loaded == *id))
            .cloned()
            .collect();
        let csa_bearer_ref = csa_bearer.as_deref();
        let responses = futures::future::join_all(missing.iter().map(|id| {
            let client = &client;
            async move {
                match ost::api::read_message_with_client(client, chat_id, id).await {
                    Ok(Some(msg)) => Some(msg),
                    _ => ost::api::read_chat_message_via_csa(client, csa_bearer_ref, chat_id, id)
                        .await
                        .ok()
                        .flatten(),
                }
            }
        }))
        .await;
        let fetched: Vec<ost::api::MessageInfo> = responses.into_iter().flatten().collect();
        Ok::<_, String>((pinned_ids, fetched))
    })?;
    let effective_user_id;
    let owner_id = if !user_id.trim().is_empty() {
        user_id
    } else {
        effective_user_id = session.account_hint().0;
        effective_user_id.as_str()
    };
    let known_authors = fetched
        .iter()
        .filter_map(|message| {
            let id = crate::avatars::person_id(&message.sender_mri)?;
            crate::sender_names::known(&message.sender)?;
            Some((id, message.sender.clone()))
        })
        .collect::<HashMap<_, _>>();
    let messages = fetched
        .into_iter()
        .map(|message| message_from_native_with_authors(message, owner_id, &known_authors))
        .filter(|message| !message.is_deleted)
        .collect();
    Ok((session, pinned_ids, messages))
}

pub fn set_chat_pinned_message(
    session: TeamsSession,
    chat_id: &str,
    message_id: &str,
    pinned: bool,
) -> Result<(TeamsSession, Vec<String>), String> {
    let client = session.native_client()?;
    let csa_bearer = session.csa_bearer().ok();
    let updated = runtime()?.block_on(async {
        let (thread_res, pinbar_res) = futures::future::join(
            ost::api::read_thread_pinned_item_ids(&client, chat_id),
            ost::api::read_chat_pinbar_messages(&client, csa_bearer.as_deref(), chat_id),
        )
        .await;
        let current_thread = thread_res.unwrap_or_default();
        let mut pinbar_items = pinbar_res.unwrap_or_default();
        let next_thread = apply_pin_mutation(&current_thread, message_id, pinned);
        let thread_changed = next_thread != current_thread;
        let mut mutated_any = false;
        let mut last_error: Option<String> = None;

        if pinned || thread_changed {
            match ost::api::set_pinned_items_with_client(&client, chat_id, &next_thread).await {
                Ok(()) => mutated_any = true,
                Err(err) => last_error = Some(native_error(err)),
            }
        }

        if !pinned {
            let matching: Vec<_> = pinbar_items
                .iter()
                .filter(|item| item.message_id == message_id || item.root_message_id == message_id)
                .cloned()
                .collect();
            for item in &matching {
                match ost::api::delete_chat_pinbar_item(&client, csa_bearer.as_deref(), chat_id, item).await {
                    Ok(()) => {
                        mutated_any = true;
                        pinbar_items.retain(|existing| existing.message_id != item.message_id);
                    }
                    Err(err) => last_error = Some(native_error(err)),
                }
            }
        }

        if !mutated_any
            && let Some(err) = last_error
        {
            return Err(err);
        }

        let remaining_pinbar: Vec<String> = pinbar_items
            .into_iter()
            .map(|item| item.message_id)
            .collect();
        let merged = if pinned {
            merge_pinned_message_ids(&next_thread, &remaining_pinbar)
        } else {
            merge_pinned_message_ids(&remaining_pinbar, &next_thread)
        };
        Ok::<_, String>(merged)
    })?;
    Ok((session, updated))
}

pub fn delete_chat_message(
    session: TeamsSession,
    chat_id: &str,
    message_id: &str,
) -> Result<(TeamsSession, ()), String> {
    let client = session.native_client()?;
    runtime()?
        .block_on(ost::api::delete_message_with_client(
            &client, chat_id, message_id,
        ))
        .map_err(native_error)?;
    Ok((session, ()))
}

pub fn set_chat_muted(
    session: TeamsSession,
    chat_id: &str,
    muted: bool,
) -> Result<(), String> {
    let client = session.native_client()?;
    runtime()?
        .block_on(ost::api::set_chat_muted_with_client(&client, chat_id, muted))
        .map_err(native_error)?;
    Ok(())
}

pub fn set_chat_hidden(
    session: TeamsSession,
    chat_id: &str,
    hidden: bool,
) -> Result<(), String> {
    let client = session.native_client()?;
    runtime()?
        .block_on(ost::api::set_chat_hidden_with_client(&client, chat_id, hidden))
        .map_err(native_error)
}

pub fn send_chat_typing(session: TeamsSession, chat_id: &str) -> Result<(), String> {
    let client = session.native_client()?;
    runtime()?
        .block_on(ost::api::send_typing_indicator_with_client(&client, chat_id))
        .map_err(native_error)
}

pub fn mark_chat_read(
    session: TeamsSession,
    chat_id: &str,
    message_id: &str,
) -> Result<(TeamsSession, ()), String> {
    let client = session.native_client()?;
    runtime()?
        .block_on(ost::api::mark_read_with_client(&client, chat_id, message_id))
        .map_err(native_error)?;
    Ok((session, ()))
}

pub fn load_activity_feed(
    session: TeamsSession,
    owner_id: &str,
    before: Option<String>,
    existing_horizons: crate::activity::ActivityHorizons,
) -> Result<
    (
        TeamsSession,
        Vec<crate::activity::ActivityItem>,
        Option<String>,
        crate::activity::ActivityHorizons,
    ),
    String,
> {
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let base = validated_chat_service_url(&service_url)?;
    let conv_id = crate::activity::FEED_CONVERSATION_ID;
    let conv_url = format!(
        "{}/v1/users/ME/conversations/{}?view=msnp24Equivalent",
        service_url.trim_end_matches('/'),
        urlencoding::encode(conv_id)
    );
    let messages_url = match before.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(link) => {
            let parsed = url::Url::parse(link)
                .map_err(|_| "Link de paginação de atividade inválido.".to_owned())?;
            if parsed.origin() != base.origin() || parsed.scheme() != "https" {
                return Err("Link de paginação de atividade fora da origem autorizada.".to_owned());
            }
            parsed.to_string()
        }
        None => format!(
            "{}/v1/users/ME/conversations/{}/messages?view=msnp24Equivalent|supportsMessageProperties&pageSize=50",
            service_url.trim_end_matches('/'),
            urlencoding::encode(conv_id)
        ),
    };
    let merge_opt_max = |a: Option<i64>, b: Option<i64>| match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    };
    let (items, next_before, horizons) = runtime()?.block_on(async {
        let horizons = if before.is_none() {
            match client.chat_get(&conv_url).await {
                Ok(resp) => resp
                    .json::<Value>()
                    .await
                    .ok()
                    .map(|v| {
                        let seen = crate::activity::parse_horizon_ms(
                            v.pointer("/properties/consumptionhorizon")
                                .and_then(Value::as_str),
                        );
                        let bookmark = crate::activity::parse_bookmark_ms(
                            v.pointer("/properties/consumptionHorizonBookmark")
                                .and_then(Value::as_str),
                        );
                        crate::activity::ActivityHorizons {
                            seen_horizon_ms: merge_opt_max(existing_horizons.seen_horizon_ms, seen),
                            read_bookmark_ms: merge_opt_max(
                                existing_horizons.read_bookmark_ms,
                                bookmark,
                            ),
                        }
                    })
                    .unwrap_or(existing_horizons),
                Err(_) => existing_horizons,
            }
        } else {
            existing_horizons
        };
        let resp = client.chat_get(&messages_url).await.map_err(native_error)?;
        let body = resp.json::<Value>().await.map_err(native_error)?;
        let (items, next_before) = crate::activity::parse_activity_page(&body, horizons, owner_id);
        Ok::<_, String>((items, next_before, horizons))
    })?;
    Ok((session, items, next_before, horizons))
}

pub fn set_activity_item_read(
    session: TeamsSession,
    message_id: &str,
    read: bool,
) -> Result<(), String> {
    let id = message_id.trim();
    if id.is_empty()
        || id.len() > 128
        || id
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '?' | '#'))
    {
        return Err("ID de atividade inválido.".to_owned());
    }
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let _ = validated_chat_service_url(&service_url)?;
    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages/{}/properties?name=isread",
        service_url.trim_end_matches('/'),
        urlencoding::encode(crate::activity::FEED_CONVERSATION_ID),
        urlencoding::encode(id)
    );
    let body = serde_json::json!({ "isread": if read { "true" } else { "false" } });
    runtime()?.block_on(async {
        client.chat_put(&url, &body).await.map_err(native_error)?;
        Ok::<_, String>(())
    })
}

pub fn mark_activity_items_read(
    session: TeamsSession,
    message_ids: Vec<String>,
) -> Result<(), String> {
    let ids: Vec<String> = message_ids
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && !id
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '/' | '?' | '#'))
        })
        .take(25)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let _ = validated_chat_service_url(&service_url)?;
    let base = service_url.trim_end_matches('/');
    let conv = urlencoding::encode(crate::activity::FEED_CONVERSATION_ID);
    let body = serde_json::json!({ "isread": "true" });
    runtime()?.block_on(async {
        let mut first_err: Option<String> = None;
        for chunk in ids.chunks(4) {
            let puts = chunk.iter().map(|id| {
                let url = format!(
                    "{base}/v1/users/ME/conversations/{conv}/messages/{}/properties?name=isread",
                    urlencoding::encode(id)
                );
                let client = &client;
                let body = &body;
                async move { client.chat_put(&url, body).await.map_err(native_error) }
            });
            for res in futures::future::join_all(puts).await {
                if let Err(err) = res {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    })
}

/// Update `48:notifications` `consumptionhorizon` so the bell badge reflects that the
/// user viewed the Activity feed (`BellCountProcessor::updateHorizonWithLastActivity`).
pub fn mark_activity_feed_seen(
    session: TeamsSession,
    arrival_ms: i64,
    latest_id: &str,
) -> Result<(), String> {
    let id = latest_id.trim();
    if id.is_empty() || arrival_ms <= 0 {
        return Ok(());
    }
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let _ = validated_chat_service_url(&service_url)?;
    let now_ms = chrono::Utc::now().timestamp_millis().max(arrival_ms);
    let value = format!("{arrival_ms};{now_ms};{id}");
    let url = format!(
        "{}/v1/users/ME/conversations/{}/properties?name=consumptionhorizon",
        service_url.trim_end_matches('/'),
        urlencoding::encode(crate::activity::FEED_CONVERSATION_ID)
    );
    let body = serde_json::json!({ "consumptionhorizon": value });
    runtime()?.block_on(async {
        client.chat_put(&url, &body).await.map_err(native_error)?;
        Ok::<_, String>(())
    })
}

/// Mark all activities read via `consumptionHorizonBookmark = "0;<bookmarkMs>;0"`
/// (`ActivityConsumptionHorizonBookmark::setConsumptionHorizonBookmark`) and also
/// advance `consumptionhorizon` so the bell count stays cleared across devices.
pub fn mark_all_activity_read(
    session: TeamsSession,
    bookmark_ms: i64,
    latest_arrival_ms: i64,
    latest_id: &str,
) -> Result<(), String> {
    if bookmark_ms <= 0 {
        return Ok(());
    }
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let _ = validated_chat_service_url(&service_url)?;
    let base = service_url.trim_end_matches('/');
    let conv = urlencoding::encode(crate::activity::FEED_CONVERSATION_ID);
    let bookmark_url = format!("{base}/v1/users/ME/conversations/{conv}/properties?name=consumptionHorizonBookmark");
    let bookmark_body = serde_json::json!({
        "consumptionHorizonBookmark": format!("0;{bookmark_ms};0")
    });
    let latest_id = latest_id.trim().to_owned();
    let horizon_url = format!("{base}/v1/users/ME/conversations/{conv}/properties?name=consumptionhorizon");
    let horizon_body = (!latest_id.is_empty() && latest_arrival_ms > 0).then(|| {
        let now_ms = chrono::Utc::now().timestamp_millis().max(latest_arrival_ms);
        serde_json::json!({
            "consumptionhorizon": format!("{latest_arrival_ms};{now_ms};{latest_id}")
        })
    });
    runtime()?.block_on(async {
        client
            .chat_put(&bookmark_url, &bookmark_body)
            .await
            .map_err(native_error)?;
        if let Some(body) = horizon_body {
            let _ = client.chat_put(&horizon_url, &body).await;
        }
        Ok::<_, String>(())
    })
}

pub fn load_call_history(
    session: TeamsSession,
    owner_id: &str,
    before: Option<String>,
) -> Result<(TeamsSession, Vec<crate::call_history::CallHistoryItem>, Option<String>), String> {
    let client = session.native_client()?;
    let service_url = client.chat_service_url();
    let base = validated_chat_service_url(&service_url)?;
    let conv_id = crate::call_history::FEED_CONVERSATION_ID;
    let messages_url = match before.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(link) => {
            let parsed = url::Url::parse(link)
                .map_err(|_| "Link de paginação de chamadas inválido.".to_owned())?;
            if parsed.origin() != base.origin() || parsed.scheme() != "https" {
                return Err("Link de paginação de chamadas fora da origem autorizada.".to_owned());
            }
            parsed.to_string()
        }
        None => format!(
            "{}/v1/users/ME/conversations/{}/messages?view=msnp24Equivalent|supportsMessageProperties&pageSize=50",
            service_url.trim_end_matches('/'),
            urlencoding::encode(conv_id)
        ),
    };
    let (items, next_before) = runtime()?.block_on(async {
        let resp = client.chat_get(&messages_url).await.map_err(native_error)?;
        let body = resp.json::<Value>().await.map_err(native_error)?;
        let (mut items, next_before) =
            crate::call_history::parse_call_history_page(&body, owner_id);
        let missing = crate::call_history::missing_person_ids(&items, owner_id, 40);
        if !missing.is_empty() {
            let mut resolved = std::collections::HashMap::new();
            for chunk in missing.chunks(8) {
                let reads = chunk.iter().cloned().map(|id| {
                    let client = &client;
                    async move {
                        let Some(path) = mention_directory_path(&id) else {
                            return (id, None);
                        };
                        let value = match client.graph_get(&path).await {
                            Ok(response) => response.json::<Value>().await.ok(),
                            Err(_) => None,
                        };
                        (id, value)
                    }
                });
                for (id, value) in futures::future::join_all(reads).await {
                    if let Some(name) = value.as_ref().and_then(|v| directory_display_name(v, &id)) {
                        resolved.insert(id, name);
                    }
                }
            }
            crate::call_history::apply_resolved_names(&mut items, &resolved, owner_id);
        }
        Ok::<_, String>((items, next_before))
    })?;
    Ok((session, items, next_before))
}

pub fn load_chat_read_receipts(
    session: TeamsSession,
    chat_id: &str,
) -> Result<(TeamsSession, Vec<ost::api::ReadReceipt>), String> {
    let client = session.native_client()?;
    let receipts = runtime()?
        .block_on(ost::api::read_receipts_data(&client, chat_id))
        .map_err(native_error)?;
    Ok((session, receipts))
}

pub fn reply_excerpt(content: &str) -> String {
    ost::api::reply_snippet(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_summary_identifies_last_sender_by_mri_not_display_name() {
        let owner = "11111111-1111-1111-1111-111111111111";
        let info = |sender: Option<&str>| ost::api::ChatInfo {
            id: "chat".into(), name: "Chat".into(), peer_name_verified: false,
            is_group: false, picture: None, is_meeting: false, active_call: None, has_thread_properties: false, has_pinned_items_property: false, pinned_items: vec![], muted: None,
            hidden: None, unread: None, last_message_time: None,
            last_message_sender: Some("Identical display name".into()),
            last_message_sender_mri: sender.map(str::to_owned), last_message_preview: None,
        };
        assert_eq!(chat_summary(info(Some("8:orgid:11111111-1111-1111-1111-111111111111")), owner, "Identical display name").last_message_is_mine, Some(true));
        assert_eq!(chat_summary(info(Some("8:orgid:22222222-2222-2222-2222-222222222222")), owner, "Identical display name").last_message_is_mine, Some(false));
        assert_eq!(chat_summary(info(None), owner, "Identical display name").last_message_is_mine, None);
    }

    #[test]
    fn own_last_message_preview_says_voce_from_the_sender_id() {
        let owner = "11111111-1111-1111-1111-111111111111";
        let info = |sender: Option<&str>, group: bool| ost::api::ChatInfo {
            id: "chat".into(), name: "Chat".into(), peer_name_verified: false,
            is_group: group, picture: None, is_meeting: false, active_call: None, has_thread_properties: false, has_pinned_items_property: false, pinned_items: vec![], muted: None,
            hidden: None, unread: None, last_message_time: None,
            last_message_sender: Some("Nome Da Conta".into()),
            last_message_sender_mri: sender.map(str::to_owned),
            last_message_preview: Some("tá usando?".into()),
        };
        assert_eq!(
            chat_summary(info(Some("8:orgid:11111111-1111-1111-1111-111111111111"), false), owner, "Outro rótulo").preview,
            "Você: tá usando?"
        );
        assert_eq!(
            chat_summary(info(Some("8:orgid:22222222-2222-2222-2222-222222222222"), false), owner, "Nome Da Conta").preview,
            "tá usando?"
        );
        assert_eq!(
            chat_summary(info(Some("8:orgid:22222222-2222-2222-2222-222222222222"), true), owner, "Nome Da Conta").preview,
            "Nome: tá usando?"
        );
        assert_eq!(
            chat_summary(info(None, false), owner, "Nome Da Conta").preview,
            "Você: tá usando?"
        );
    }

    #[test]
    fn system_activity_preview_is_never_prefixed_with_sender_or_raw_mri() {
        let owner = "11111111-1111-1111-1111-111111111111";
        let info = ost::api::ChatInfo {
            id: "19:group@thread.v2".into(),
            name: "Alertas".into(),
            peer_name_verified: false,
            is_group: true,
            picture: None,
            is_meeting: false,
            active_call: None,
            has_thread_properties: false,
            has_pinned_items_property: false,
            pinned_items: vec![],
            muted: None,
            hidden: None,
            unread: None,
            last_message_time: None,
            last_message_sender: Some("Rafael".into()),
            last_message_sender_mri: Some(format!("8:orgid:{owner}")),
            last_message_preview: Some("Added to the chat".into()),
        };
        let preview = chat_summary(info, owner, "Rafael").preview;
        assert!(!preview.starts_with("Você:"));
        assert!(!preview.starts_with("Rafael:"));
        assert!(is_system_activity_preview(&preview));
        assert!(is_system_activity_preview("17969336628728:orgid:11111111-0..."));
        assert!(!is_system_activity_preview("Rafael: tudo certo"));
    }

    #[test]
    fn roster_total_survives_when_the_thread_view_has_no_member_count() {
        let mut thread = serde_json::json!({"threadProperties": {"threadType": "chat"}});
        merge_roster_into_thread(&mut thread, &serde_json::json!({
            "totalMemberCount": 16,
            "members": [{"id": "8:orgid:22222222-2222-2222-2222-222222222222", "friendlyName": "Ana"}]
        }));
        let group = crate::avatars::parse_group_info(&thread, "11111111-1111-1111-1111-111111111111").unwrap();
        assert_eq!(group.member_count, Some(16));
        assert_eq!(group.roster_names.len(), 1);
        let mut counted = serde_json::json!({"totalMemberCount": 9});
        merge_roster_into_thread(&mut counted, &serde_json::json!({"totalMemberCount": 16, "members": []}));
        assert_eq!(counted["totalMemberCount"], 9);
    }

    #[test]
    fn own_message_identity_accepts_canonical_and_prefixed_account_ids() {
        let id = "11111111-1111-1111-1111-111111111111";
        assert!(own_message_identity(&format!("8:orgid:{id}"), id));
        assert!(own_message_identity(&format!("8:ORGID:{id}"), &format!("8:orgid:{id}")));
        assert!(own_message_identity(id, &format!("8:orgid:{id}")));
        assert!(!own_message_identity(&format!("28:{id}"), id));
        assert!(!own_message_identity("22222222-2222-2222-2222-222222222222", id));
    }

    #[test]
    fn bot_without_app_metadata_retains_a_downloadable_identity() {
        let bot = "11111111-1111-1111-1111-111111111111";
        let message = ost::api::MessageInfo {
            reaction_properties: None,
            mention_properties: None,
            card_wire_shape: None,
            id: "fixture".into(), sender_mri: format!("28:{bot}"), application_id: None,
            sender: "Application".into(), timestamp: String::new(), content: "hello".into(),
            raw: "hello".into(), reactions: vec![], reply_to: None, client_message_id: None,
            forwarded: None, files: vec![], importance: ost::api::MessageImportance::Normal, edited: false, message_type: None,
        };
        let message = message_from_native(message, "owner");
        assert_eq!(message.author_id.as_deref(), Some(format!("bot:{bot}").as_str()));
        assert!(matches!(message.author_id.as_deref().and_then(crate::avatars::photo_target), Some(crate::avatars::Target::Bot(_))));
    }

    #[test]
    fn bot_catalog_resolution_requires_one_exact_bot_match() {
        let bot = "11111111-1111-1111-1111-111111111111";
        let definition = serde_json::json!({"id":"app-a", "bots":[{"id":bot}], "largeImageUrl":"https://statics.teams.cdn.office.net/a.png"});
        assert!(bot_icon_from_catalog(&serde_json::json!({"value":[definition.clone()]}), bot).is_some());
        let mut second = definition.clone(); second["id"] = "app-b".into();
        assert!(bot_icon_from_catalog(&serde_json::json!([definition, second]), bot).is_none());
        assert!(bot_icon_from_catalog(&serde_json::json!({"name":"Workflows"}), bot).is_none());
    }

    #[test]
    fn group_preview_names_sender_and_direct_preview_does_not_repeat_peer() {
        assert_eq!(conversation_preview(true, Some("Rodrigo Silva"), "Já estamos validando", "Alex"), "Rodrigo: Já estamos validando");
        assert_eq!(conversation_preview(true, Some("Pedro Silva"), "\n\nEtapa\nConcluídas   Pendentes\n\n", "Alex"), "Pedro: Etapa Concluídas Pendentes");
        assert_eq!(conversation_preview(false, Some("Rodrigo Silva"), "Olá", "Alex"), "Olá");
        assert_eq!(conversation_preview(false, Some("Alex"), "Olá", "Alex"), "Você: Olá");
        assert_eq!(
            split_preview_sender("Rodrigo: Já estamos validando", true),
            Some(("Rodrigo", "Já estamos validando"))
        );
        assert_eq!(
            split_preview_sender("Ana: Reunião: amanhã", true),
            Some(("Ana", "Reunião: amanhã"))
        );
        assert_eq!(split_preview_sender("Você: sextou", false), Some(("Você", "sextou")));
        assert_eq!(split_preview_sender("Olá", false), None);
        assert_eq!(split_preview_sender("Reunião: amanhã", false), None);
    }

    #[test]
    fn application_icon_uses_matching_catalog_identity_not_display_name() {
        let value = serde_json::json!({"definitions":[
            {"id":"com.microsoft.teamspace.tab.flow", "largeImageUrl":"https://statics.teams.cdn.office.net/fixture/icon.png"},
            {"id":"another-app", "name":"Workflows", "largeImageUrl":"https://example.test/wrong.png"}
        ]});
        assert_eq!(application_icon_from_catalog(&value, "com.microsoft.teamspace.tab.flow").as_deref(), Some("https://statics.teams.cdn.office.net/fixture/icon.png"));
        assert!(application_icon_from_catalog(&value, "missing-app").is_none());
    }

    #[test]
    fn cancelling_graph_search_drops_the_in_flight_request_future() {
        struct DropFlag(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }

        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let result = runtime().unwrap().block_on(async {
            let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
            let (started_tx, started_rx) = tokio::sync::oneshot::channel();
            let request_dropped = std::sync::Arc::clone(&dropped);
            let request = async move {
                let _drop_flag = DropFlag(request_dropped);
                let _ = started_tx.send(());
                std::future::pending::<Result<(), String>>().await
            };
            let task = tokio::spawn(with_search_cancellation(cancel_rx, request));
            started_rx.await.unwrap();
            cancel_tx.send(()).unwrap();
            task.await.unwrap()
        });

        assert_eq!(result, Err("Busca cancelada.".into()));
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn sender_identity_uses_mri_instead_of_display_name() {
        let message = ost::api::MessageInfo {
            reaction_properties: None,
            mention_properties: None,
            card_wire_shape: None,
            id: "1".into(),
            sender_mri: "8:orgid:ME".into(),
            application_id: None,
            sender: "Same display name".into(),
            timestamp: "2026-10-26T12:30:00Z".into(),
            content: "Hello".into(),
            raw: "Hello".into(),
            reactions: vec![],
            reply_to: None,
            client_message_id: None,
            forwarded: None,
            files: vec![], importance: ost::api::MessageImportance::Normal, edited: false, message_type: None,
        };
        let message = message_from_native(message, "me");
        assert!(message.is_mine);
        assert_eq!(message.time.len(), 5);
    }

    #[test]
    fn native_message_reactions_reach_the_chat_view_model() {
        let message = ost::api::MessageInfo {
            reaction_properties: None,
            mention_properties: None,
            card_wire_shape: None,
            id: "message-1".into(),
            sender_mri: "8:orgid:PEER".into(),
            application_id: None,
            sender: "Ana".into(),
            timestamp: "2026-10-26T12:30:00Z".into(),
            content: "Ship it".into(),
            raw: "Ship it".into(),
            reactions: vec![ost::api::ReactionCount {
                emoji: "👍".into(),
                count: 2,
                reactors: vec![ost::api::Reactor {
                    id: "8:orgid:ME".into(),
                    name: "Current user".into(),
                }],
            }],
            reply_to: None,
            client_message_id: None,
            forwarded: None,
            files: vec![], importance: ost::api::MessageImportance::High, edited: true, message_type: None,
        };

        let adapted = message_from_native(message, "ME");

        assert_eq!(adapted.importance, ost::api::MessageImportance::High);
        assert!(adapted.edited);
        assert_eq!(adapted.reactions.len(), 1);
        assert_eq!(adapted.reactions[0].emoji, "👍");
        assert_eq!(adapted.reactions[0].count, 2);
        assert_eq!(adapted.reactions[0].reactors[0].name, "Current user");
    }

    #[test]
    fn forwarded_context_preserves_original_author_and_channel_metadata() {
        let original_id = "aaaaaaaa-1111-2222-3333-444444444444";
        let known_authors = HashMap::from([(original_id.to_owned(), "Ana Paula".to_owned())]);
        let message = ost::api::MessageInfo {
            reaction_properties: None,
            mention_properties: None,
            card_wire_shape: None,
            id: "forward-1".into(),
            sender_mri: "8:orgid:bbbbbbbb-1111-2222-3333-444444444444".into(),
            application_id: None,
            sender: "Rui".into(),
            timestamp: "2026-10-26T13:00:00Z".into(),
            content: "Veja esta publicação".into(),
            raw: "<p>Veja esta publicação</p>".into(),
            reactions: vec![],
            reply_to: None,
            client_message_id: None,
            forwarded: Some(ost::api::ForwardedMessageContext {
                message_id: Some("original-42".into()),
                sender_mri: Some(format!("8:orgid:{original_id}")),
                arrival_time: Some("2026-10-26T12:30:00Z".into()),
                content: Some("<p>Release aprovado</p>".into()),
                message_type: Some("RichText/Html".into()),
                channel_subject: Some("Publicação da versão".into()),
                announcement: Some(true),
                deleted: Some(false),
            }),
            files: vec![], importance: ost::api::MessageImportance::Normal, edited: false, message_type: None,
        };

        let adapted = message_from_native_with_authors(message, "ME", &known_authors);
        let forwarded = adapted.forwarded.unwrap();
        assert_eq!(forwarded.message_id.as_deref(), Some("original-42"));
        assert_eq!(forwarded.author.as_deref(), Some("Ana Paula"));
        assert_eq!(
            forwarded.sender_mri.as_deref(),
            Some("8:orgid:aaaaaaaa-1111-2222-3333-444444444444")
        );
        assert_eq!(forwarded.author_id.as_deref(), Some(original_id));
        assert_eq!(forwarded.subject.as_deref(), Some("Publicação da versão"));
        assert_eq!(forwarded.message_type.as_deref(), Some("RichText/Html"));
        assert!(forwarded.announcement);
        assert!(!forwarded.deleted);
        assert_eq!(forwarded.content, "Release aprovado");
        assert!(forwarded.rich.is_some());
        assert_eq!(
            forwarded.timestamp.as_deref(),
            Some("2026-10-26T12:30:00Z")
        );
    }

    #[test]
    fn native_quote_reply_keeps_parent_fields_without_duplicating_quote_body() {
        let message = ost::api::MessageInfo {
            reaction_properties: None,
            mention_properties: None,
            card_wire_shape: None,
            id: "reply-2".into(),
            sender_mri: "8:orgid:ME".into(),
            application_id: None,
            sender: "Current user".into(),
            timestamp: "2026-10-26T12:30:00Z".into(),
            content: "I will take it".into(),
            raw: "<quote author=\"Ana &amp; Co\" guid=\"message-1\"><p>Ship &amp; verify</p></quote><p>I will take it</p>".into(),
            reactions: vec![],
            reply_to: Some("message-1".into()),
            client_message_id: None,
            forwarded: None,
            files: vec![], importance: ost::api::MessageImportance::Normal, edited: false, message_type: None,
        };
        let message = message_from_native(message, "ME");
        assert_eq!(message.reply_to.as_deref(), Some("message-1"));
        assert_eq!(message.quoted_author.as_deref(), Some("Ana & Co"));
        assert_eq!(message.quoted_body.as_deref(), Some("Ship & verify"));
        assert_eq!(message.body, "I will take it");
        let quoted_text = message.rich.unwrap().clipboard_payload().text;
        assert_eq!(quoted_text.trim(), "I will take it");
    }

    #[test]
    fn thread_activity_add_remove_and_topic_parse_to_system_activity() {
        let initiator = "aaaaaaaa-1111-2222-3333-444444444444";
        let target = "bbbbbbbb-1111-2222-3333-444444444444";
        let authors = HashMap::from([
            (initiator.to_owned(), "Alex Silva".to_owned()),
            (target.to_owned(), "João Silva".to_owned()),
        ]);
        let add_msg = ost::api::MessageInfo {
            id: "sys-1".into(),
            sender_mri: String::new(),
            application_id: None,
            sender: String::new(),
            timestamp: "2026-12-10T13:00:00Z".into(),
            content: String::new(),
            raw: format!(
                "<addmember><eventtime>1</eventtime><initiator>8:orgid:{initiator}</initiator><target>8:orgid:{target}</target></addmember>"
            ),
            card_wire_shape: None,
            reactions: vec![],
            reaction_properties: None,
            mention_properties: None,
            reply_to: None,
            client_message_id: None,
            forwarded: None,
            files: vec![],
            importance: ost::api::MessageImportance::Normal,
            edited: false,
            message_type: Some("ThreadActivity/AddMember".into()),
        };
        let adapted = message_from_native_with_authors(add_msg, initiator, &authors);
        assert_eq!(
            adapted.system_activity,
            Some(SystemActivity::AddMember {
                initiator_id: Some(initiator.into()),
                initiator_name: Some("Alex Silva".into()),
                targets: vec![(target.into(), Some("João Silva".into()))],
            })
        );

        let topic_msg = ost::api::MessageInfo {
            id: "sys-2".into(),
            sender_mri: String::new(),
            application_id: None,
            sender: String::new(),
            timestamp: "2026-12-10T13:01:00Z".into(),
            content: String::new(),
            raw: format!(
                "<topicupdate><eventtime>2</eventtime><initiator>8:orgid:{initiator}</initiator><value>Squad &amp; Ops</value></topicupdate>"
            ),
            card_wire_shape: None,
            reactions: vec![],
            reaction_properties: None,
            mention_properties: None,
            reply_to: None,
            client_message_id: None,
            forwarded: None,
            files: vec![],
            importance: ost::api::MessageImportance::Normal,
            edited: false,
            message_type: Some("ThreadActivity/TopicUpdate".into()),
        };
        let adapted_topic = message_from_native_with_authors(topic_msg, initiator, &authors);
        assert_eq!(
            adapted_topic.system_activity,
            Some(SystemActivity::TopicUpdate {
                initiator_id: Some(initiator.into()),
                initiator_name: Some("Alex Silva".into()),
                topic: "Squad & Ops".into(),
            })
        );
    }

    #[test]
    fn reply_excerpt_matches_protocol_quote_length() {
        let excerpt = reply_excerpt(&"a ".repeat(100));
        assert!(excerpt.chars().count() <= ost::api::REPLY_SNIPPET_MAX + 1);
        assert!(excerpt.ends_with('…'));
    }

    #[test]
    fn pagination_cannot_send_graph_token_to_another_host() {
        assert!(validate_graph_page("https://graph.microsoft.com.evil.test/v1.0/me").is_err());
        assert!(validate_graph_page("https://graph.microsoft.com/v1.0/me").is_ok());
    }

    #[test]
    fn history_link_is_bound_to_the_service_and_conversation() {
        let base = "https://amer.ng.msg.teams.microsoft.com";
        let path = "/v1/users/ME/conversations/test-chat/messages?start=10";
        assert!(validate_history_link(&format!("{base}{path}"), base, "test-chat").is_ok());
        assert!(
            validate_history_link(&format!("https://example.test{path}"), base, "test-chat")
                .is_err()
        );
        assert!(validate_history_link(&format!("{base}{path}"), base, "other-chat").is_err());
    }

    #[test]
    fn private_feeds_never_become_chats_or_return_through_selected_and_hidden_state() {
        let feed = |id: &str| ChatSummary {
            id: id.into(), title: "Notifications".into(), hidden: Some(true), unread: Some(true),
            ..Default::default()
        };
        let direct = ChatSummary { id: "19:a_b@unq.gbl.spaces".into(), title: "Notifications".into(), ..Default::default() };
        let group = ChatSummary { id: "19:project@thread.v2".into(), title: "Notifications".into(), is_group: true, ..Default::default() };
        let previous = vec![feed("48:notifications"), feed("48:calllogs"), feed("48:mentions")];
        let latest = vec![feed("48:notifications"), direct.clone(), feed("48:mentions"), group.clone()];
        let chats = reconcile_chat_directory(&previous, latest, Some("48:notifications"));
        assert_eq!(chats.iter().map(|chat| chat.id.as_str()).collect::<Vec<_>>(), [direct.id.as_str(), group.id.as_str()]);
        assert!(chats.iter().all(|chat| chat.title == "Notifications"));
        assert!(reconcile_chat_directory(&previous, Vec::new(), Some("48:calllogs")).is_empty());
    }

    #[test]
    fn self_chat_notes_thread_is_preserved_and_titled_for_owner() {
        let owner = "aaaaaaaa-1111-2222-3333-444444444444";
        assert!(is_self_chat_thread("48:notes"));
        assert!(!is_private_feed_thread("48:notes"));
        assert!(is_private_feed_thread("48:notifications"));
        let notes = chat_summary(
            ost::api::ChatInfo {
                id: "48:notes".into(),
                name: "Notes".into(),
                peer_name_verified: false,
                is_group: false,
                is_meeting: false,
                active_call: None,
                has_thread_properties: false,
                has_pinned_items_property: false,
                pinned_items: vec![],
                picture: None,
                last_message_preview: Some("Minha anotação".into()),
                last_message_sender: Some("Alex Silva".into()),
                last_message_sender_mri: Some(format!("8:orgid:{owner}")),
                last_message_time: Some("2026-11-30T10:00:00Z".into()),
                muted: None,
                hidden: Some(false),
                unread: Some(false),
            },
            owner,
            "Alex Silva",
        );
        assert_eq!(notes.id, SELF_CHAT_ID);
        assert_eq!(notes.title, self_chat_title("Alex Silva"));
        assert_eq!(notes.person_id.as_deref(), Some(owner));
        assert!(notes.peer_name_verified);
        assert!(!notes.is_group);
        let kept = reconcile_chat_directory(&[notes.clone()], Vec::new(), Some(SELF_CHAT_ID));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].id, SELF_CHAT_ID);
    }

    #[test]
    fn chat_refresh_deduplicates_by_thread_id_and_keeps_selected_outside_snapshot() {
        let chat = |id: &str, title: &str, preview: &str| ChatSummary {
            peer_name_verified: false,
            id: id.into(),
            title: title.into(),
            preview: preview.into(),
            subtitle: "Conversa direta".into(),
            person_id: Some(id.into()),
            is_group: false,
            group_avatar: Default::default(),
        last_message_time: None,
        last_message_is_mine: None,
            muted: None,
            hidden: None,
            unread: None,
            ..Default::default()
        };
        let mut current_chat = chat("thread:current", "Current", "Last seen");
        current_chat.muted = Some(true);
        let mut hidden_chat = chat("thread:hidden", "Hidden", "Out of sight");
        hidden_chat.hidden = Some(true);
        hidden_chat.unread = Some(true);
        let previous = vec![current_chat, hidden_chat];
        let refreshed = reconcile_chat_directory(
            &previous,
            vec![
                chat("thread:new", "New", "Old preview"),
                chat("thread:new", "New updated", "Latest preview"),
            ],
            Some("thread:current"),
        );

        assert_eq!(refreshed.len(), 3);
        assert_eq!(refreshed[0].id, "thread:new");
        assert_eq!(refreshed[0].title, "New updated");
        assert_eq!(refreshed[0].preview, "Latest preview");
        assert_eq!(refreshed[1].id, "thread:current");
        assert_eq!(refreshed[2].id, "thread:hidden");
        assert_eq!(refreshed[2].hidden, Some(true));
        assert_eq!(refreshed[2].unread, Some(true));

        let refreshed = reconcile_chat_directory(
            &refreshed,
            vec![chat("thread:hidden", "Hidden", "Fresh preview")],
            None,
        );
        assert_eq!(refreshed[0].unread, Some(true));

        let current_is_present = reconcile_chat_directory(
            &previous,
            vec![chat("thread:current", "Renamed", "Updated")],
            Some("thread:current"),
        );
        assert_eq!(current_is_present.len(), 2);
        assert_eq!(current_is_present[0].title, "Renamed");
        assert_eq!(current_is_present[0].muted, Some(true));
        assert_eq!(current_is_present[1].id, "thread:hidden");
    }

    #[test]
    fn native_message_transport_uses_skype_token_and_upstream_parser() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            while !bytes.windows(4).any(|v| v == b"\r\n\r\n") {
                let mut chunk = [0u8; 2048];
                let count = socket.read(&mut chunk).unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&chunk[..count]);
            }
            let request = String::from_utf8(bytes).unwrap().to_lowercase();
            assert!(
                request
                    .starts_with("get /v1/users/me/conversations/test-chat/messages?pagesize=50&view=")
            );
            assert!(request.contains("supportsmessageproperties"));
            assert!(request.contains("authentication: skypetoken=skype-fixture"));
            assert!(!request.contains("bearer graph-fixture"));
            let body = serde_json::json!({"messages":[{
                "id":"123", "messagetype":"RichText/Html", "content":"<p>Native <strong>message</strong></p>",
                "imdisplayname":"Same name", "originalarrivaltime":"2026-10-26T12:30:00Z",
                "from":"https://example.test/v1/users/ME/contacts/8:orgid:me"
            }]}).to_string();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("skype-fixture".into(), Some(3600));
        config.set_graph_token("graph-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let messages = runtime()
            .unwrap()
            .block_on(ost::api::read_messages_data(&client, "test-chat", 50))
            .unwrap();
        let message = message_from_native(messages.into_iter().next().unwrap(), "me");
        assert_eq!(message.body, "Native message");
        assert!(
            message.rich.as_ref().unwrap().blocks[0]
                .runs
                .iter()
                .any(|run| run.text == "message" && run.style.bold)
        );
        assert!(message.is_mine);
        server.join().unwrap();
    }

    #[test]
    fn important_chat_payload_round_trips_to_another_recipient_and_standard_stays_unmarked() {
        use ost::api::MessageImportance::{High, Normal};
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let worker = std::thread::spawn(move || {
            let mut page = Vec::new();
            for (id, high) in [("10001", true), ("10002", false)] {
                let mut request = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                assert_eq!(request.method(), &tiny_http::Method::Post);
                let mut body: Value = serde_json::from_reader(request.as_reader()).unwrap();
                assert_eq!(body["clientmessageid"], id);
                assert_eq!(body["content"], ost::api::build_message_html("Olá!"));
                if high {
                    assert_eq!(body["properties"]["importance"], "high");
                } else {
                    assert!(body.get("properties").is_none());
                }
                body["id"] = serde_json::json!(id);
                body["from"] = serde_json::json!(
                    "https://example.test/v1/users/ME/contacts/8:orgid:aaaaaaaa-1111-2222-3333-444444444444"
                );
                body["originalarrivaltime"] = serde_json::json!("2026-10-31T11:41:00Z");
                page.push(body);
                request.respond(tiny_http::Response::empty(201)).unwrap();
            }
            for (id, value) in [
                ("10003", serde_json::json!(2)),
                ("10004", serde_json::json!(3)),
                ("10005", serde_json::json!("unknown")),
            ] {
                let mut message = page[0].clone();
                message["id"] = serde_json::json!(id);
                message["properties"]["importance"] = value;
                page.push(message);
            }
            let request = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(request.method(), &tiny_http::Method::Get);
            request
                .respond(tiny_http::Response::from_string(
                    serde_json::json!({"messages":page}).to_string(),
                ))
                .unwrap();
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("skype-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let rt = runtime().unwrap();
        for (id, importance) in [("10001", High), ("10002", Normal)] {
            rt.block_on(post_chat_payload(
                &client,
                "test-chat",
                ost::api::send_message_body("Olá!"),
                id,
                importance,
            ))
            .unwrap();
        }
        let page = rt
            .block_on(ost::api::read_messages_data(&client, "test-chat", 50))
            .unwrap();
        worker.join().unwrap();
        assert_eq!(page.len(), 5);
        for item in page {
            let message = message_from_native(item, "bbbbbbbb-1111-2222-3333-444444444444");
            assert!(!message.is_mine);
            let expected = match message.id.as_str() {
                "10001" | "10003" => High,
                "10004" => ost::api::MessageImportance::Urgent,
                _ => Normal,
            };
            assert_eq!(message.importance, expected);
        }
    }

    #[test]
    fn typed_quote_is_posted_with_native_metadata_and_survives_server_echo() {
        let server=tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base=format!("http://{}",server.server_addr());
        let owner="aaaaaaaa-1111-2222-3333-444444444444";
        let peer="bbbbbbbb-1111-2222-3333-444444444444";
        let context=crate::quoted_reply::Context{message_id:"1793400000000".into(),sender:format!("8:orgid:{peer}"),author:"Ana & QA".into(),timestamp_ms:Some(1793400000000),preview:"Original <safe>".into()};
        let worker=std::thread::spawn(move|| {
            let mut request=server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(request.method(),&tiny_http::Method::Post);
            assert_eq!(request.url(),"/v1/users/ME/conversations/test-chat/messages");
            assert!(request.headers().iter().any(|h|h.field.equiv("Authentication")&&h.value.as_str()=="skypetoken=skype-fixture"));
            let body:Value=serde_json::from_reader(request.as_reader()).unwrap();
            assert_eq!(body["clientmessageid"],"quote-client-key");
            let quoted:Value=serde_json::from_str(body["properties"]["qtdMsgs"].as_str().unwrap()).unwrap();
            assert_eq!(quoted[0]["messageId"],"1793400000000");assert_eq!(quoted[0]["sender"],format!("8:orgid:{peer}"));
            request.respond(tiny_http::Response::from_string("{\"OriginalArrivalTime\":1793400000001}").with_status_code(201)).unwrap();
            let request=server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(request.method(),&tiny_http::Method::Get);
            let echo=serde_json::json!({"messages":[{"id":"1793400000001","messagetype":"RichText/Html","content":body["content"],"imdisplayname":"Current user","originalarrivaltime":"2026-10-31T11:41:00Z","from":format!("https://example.test/v1/users/ME/contacts/8:orgid:{owner}"),"properties":body["properties"]}]});
            request.respond(tiny_http::Response::from_string(echo.to_string())).unwrap();
        });
        let mut config=ost::config::Config::default();config.set_skype_token("skype-fixture".into(),Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base}));let client=ost::api::client::TeamsClient::from_config(config);
        let receipt=runtime().unwrap().block_on(post_quote_with_client(&client,"test-chat",&context,"<p>Teste</p>","quote-client-key",None, Default::default())).unwrap();
        assert_eq!(receipt.as_deref(),Some("1793400000001"));
        let messages=runtime().unwrap().block_on(ost::api::read_messages_data(&client,"test-chat",50)).unwrap();
        let message=message_from_native(messages.into_iter().next().unwrap(),owner);
        assert_eq!(message.body,"Teste");assert_eq!(message.reply_to.as_deref(),Some("1793400000000"));
        assert_eq!(message.quoted_author.as_deref(),Some("Ana & QA"));
        assert_eq!(message.quoted_contexts, vec![context.clone()]);
        assert_eq!(message.quoted_context,Some(context));
        assert!(message.is_mine);worker.join().unwrap();
    }

    #[test]
    fn people_search_query_is_bounded_escaped_and_targets_identity_fields() {
        let path = people_search_path("  O'Neil ", 200).unwrap();
        let url = url::Url::parse(&format!("https://graph.microsoft.com/v1.0{path}")).unwrap();
        let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(url.path(), "/v1.0/users");
        assert!(!path.starts_with("/v1.0/"));
        assert_eq!(query.get("$top").map(String::as_str), Some("20"));
        assert_eq!(query.get("$count").map(String::as_str), Some("true"));
        assert_eq!(
            query.get("$select").map(String::as_str),
            Some("id,displayName,mail,jobTitle,userPrincipalName")
        );
        let filter = query.get("$filter").unwrap();
        assert!(filter.contains("startswith(mail,'O''Neil')"));
        assert!(filter.contains("startswith(userPrincipalName,'O''Neil')"));
        assert!(filter.contains("startswith(displayName,'O''Neil')"));
        assert!(filter.contains("accountEnabled eq true"));
        assert!(people_search_path("x", 20).is_err());
        assert!(people_search_path(&"x".repeat(PEOPLE_SEARCH_MAX_QUERY_CHARS + 1), 20).is_err());
        assert!(people_search_path("ab\ncd", 20).is_err());
    }

    #[test]
    fn people_results_keep_duplicate_names_disambiguated_by_stable_ids() {
        let first_id = "aaaaaaaa-1111-2222-3333-444444444444";
        let second_id = "bbbbbbbb-1111-2222-3333-444444444444";
        let people = parse_people_search_response(&serde_json::json!({
            "value": [
                {"id": first_id, "displayName": "Alex Silva", "mail": "alex.one@example.test"},
                {"id": second_id, "displayName": "Alex Silva", "userPrincipalName": "alex.two@example.test", "jobTitle": "Analista"},
                {"id": "cccccccc-1111-2222-3333-444444444444", "displayName": "Sam Silva"},
                {"id": "dddddddd-1111-2222-3333-444444444444"},
                {"id": first_id, "displayName": "Duplicate id", "mail": "ignored@example.test"},
                {"id": "not-an-object-id", "displayName": "Invalid"}
            ]
        }))
        .unwrap();

        assert_eq!(people.len(), 3);
        assert_ne!(people[0].id, people[1].id);
        assert_eq!(people[0].display_name, "Alex Silva");
        assert_eq!(people[0].email, "alex.one@example.test");
        assert_eq!(people[1].display_name, "Alex Silva");
        assert_eq!(people[1].email, "alex.two@example.test");
        assert_eq!(people[1].job_title.as_deref(), Some("Analista"));
        assert_eq!(people[2].display_name, "Sam Silva");
        assert!(people[2].email.is_empty());
    }

    #[test]
    fn people_search_uses_consistent_graph_header_against_local_server() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::mpsc;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (request_tx, request_rx) = mpsc::channel();
        let body = serde_json::json!({"value": [{
            "id":"bbbbbbbb-1111-2222-3333-444444444444",
            "displayName":"Alex Silva",
            "mail":"alex@example.test"
        }]}).to_string();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            while !bytes.windows(4).any(|value| value == b"\r\n\r\n") {
                let mut chunk = [0u8; 2048];
                let count = socket.read(&mut chunk).unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&chunk[..count]);
            }
            request_tx.send(String::from_utf8(bytes).unwrap()).unwrap();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });

        let results = runtime()
            .unwrap()
            .block_on(search_people_with("alex", 10, |path| async move {
                let response = ureq::get(&format!("{base}{path}"))
                    .header("ConsistencyLevel", "eventual")
                    .call()
                    .map_err(|_| "local Graph fixture request failed".to_owned())?;
                response
                    .into_body()
                    .read_json::<Value>()
                    .map_err(|_| "local Graph fixture JSON failed".to_owned())
            }))
            .unwrap();

        let request = request_rx.recv().unwrap().to_lowercase();
        assert!(request.starts_with("get /users?"));
        assert!(request.contains("consistencylevel: eventual"));
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].email, "alex@example.test");
        server.join().unwrap();
    }

    #[test]
    fn parse_3s_suggestions_preserves_affinity_order_and_extracts_ids() {
        let first_id = "11111111-1111-1111-1111-111111111111";
        let second_id = "22222222-2222-2222-2222-222222222222";
        let payload = serde_json::json!({
            "Groups": [
                {
                    "Type": "File",
                    "Suggestions": [
                        {
                            "ExternalDirectoryObjectId": first_id,
                            "DisplayName": "Should Ignore File Group"
                        }
                    ]
                },
                {
                    "Type": "People",
                    "Suggestions": [
                        {
                            "ExternalDirectoryObjectId": first_id,
                            "DisplayName": "Carla Lead",
                            "EmailAddresses": ["carla@contoso.test"],
                            "JobTitle": "Tech Lead"
                        },
                        {
                            "MRI": format!("8:orgid:{second_id}"),
                            "DisplayName": "Carlos Peer",
                            "UserPrincipalName": "carlos@contoso.test",
                            "JobTitle": "Engineer"
                        },
                        {
                            "ExternalDirectoryObjectId": first_id,
                            "DisplayName": "Carla Lead Duplicate",
                            "EmailAddresses": ["carla@contoso.test"]
                        }
                    ]
                }
            ]
        });

        let results = parse_3s_suggestions_response(&payload);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].id, first_id);
        assert_eq!(results[0].display_name, "Carla Lead");
        assert_eq!(results[0].email, "carla@contoso.test");
        assert_eq!(results[0].job_title.as_deref(), Some("Tech Lead"));
        assert_eq!(results[1].id, second_id);
        assert_eq!(results[1].email, "carlos@contoso.test");
    }

    #[test]
    fn parse_search_v2_preserves_order_and_skips_bots() {
        let first_id = "aaaaaaaa-1111-2222-3333-444444444444";
        let second_id = "bbbbbbbb-1111-2222-3333-444444444444";
        let bot_id = "cccccccc-1111-2222-3333-444444444444";
        let payload = serde_json::json!({
            "value": [
                {
                    "objectId": first_id,
                    "displayName": "Dora Manager",
                    "email": "dora@contoso.test",
                    "jobTitle": "Engineering Manager",
                    "skypeTeamsInfo": { "isBot": false }
                },
                {
                    "objectId": bot_id,
                    "mri": format!("28:{bot_id}"),
                    "displayName": "Helper Bot",
                    "skypeTeamsInfo": { "isBot": true }
                },
                {
                    "mri": format!("8:orgid:{second_id}"),
                    "displayName": "Daniel Guest",
                    "userPrincipalName": "daniel@contoso.test"
                }
            ]
        });

        let results = parse_search_v2_response(&payload);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].id, first_id);
        assert_eq!(results[0].display_name, "Dora Manager");
        assert_eq!(results[1].id, second_id);
        assert_eq!(results[1].email, "daniel@contoso.test");
    }

    #[test]
    fn parse_graph_me_people_picks_highest_scored_email_and_filters_non_people() {
        let first_id = "dddddddd-1111-2222-3333-444444444444";
        let payload = serde_json::json!({
            "value": [
                {
                    "id": first_id,
                    "displayName": "Elena Lead",
                    "jobTitle": "Staff Engineer",
                    "personType": { "class": "Person", "subclass": "OrganizationUser" },
                    "scoredEmailAddresses": [
                        { "address": "elena-old@contoso.test", "relevanceScore": 5.0 },
                        { "address": "elena@contoso.test", "relevanceScore": 42.5 }
                    ]
                },
                {
                    "id": "eeeeeeee-1111-2222-3333-444444444444",
                    "displayName": "Conference Room",
                    "personType": { "class": "Other", "subclass": "Room" }
                },
                {
                    "id": "not-a-guid-contact-id",
                    "displayName": "External Contact",
                    "personType": { "class": "Person" }
                }
            ]
        });

        let results = parse_graph_me_people_response(&payload);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, first_id);
        assert_eq!(results[0].email, "elena@contoso.test");
        assert_eq!(results[0].job_title.as_deref(), Some("Staff Engineer"));
    }

    #[test]
    fn mt_3s_payload_urls_graph_me_people_path_and_jwt_anchor_mailbox() {
        use base64::Engine as _;

        let body = mt_3s_suggestions_body("elena", 10, "cvid-1", "logical-1");
        assert_eq!(body["Scenario"]["Name"], "peoplepicker.newChat");
        assert_eq!(body["EntityRequests"][0]["EntityType"], "People");
        assert_eq!(
            body["EntityRequests"][0]["Provenances"],
            serde_json::json!(["Mailbox", "Directory"])
        );

        let v2 = mt_search_v2_url("https://teams.microsoft.com/api/mt/amer").unwrap();
        assert_eq!(v2.path(), "/api/mt/amer/beta/users/searchV2");
        assert!(v2.query().unwrap().contains("source=allTrue"));

        let s3 = mt_suggestions_url("https://teams.microsoft.com/api/mt/amer").unwrap();
        assert_eq!(s3.as_str(), "https://teams.microsoft.com/api/mt/amer/v1/suggestions");

        let me_path = graph_me_people_path("elena", 10).unwrap();
        assert!(me_path.starts_with("/me/people?"));
        assert!(me_path.contains("%22elena%22"));
        assert!(graph_me_people_path("a", 10).is_err());

        let oid = "11111111-2222-3333-4444-555555555555";
        let tid = "66666666-7777-8888-9999-aaaaaaaaaaaa";
        let claims = serde_json::json!({ "oid": oid, "tid": tid }).to_string();
        let jwt = format!(
            "eyJhbGciOiJub25lIn0.{}.sig",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims)
        );
        assert_eq!(
            anchor_mailbox_from_jwt(&jwt).as_deref(),
            Some("Oid:11111111-2222-3333-4444-555555555555@66666666-7777-8888-9999-aaaaaaaaaaaa")
        );
        assert_eq!(anchor_mailbox_from_jwt("not-a-jwt"), None);
    }

    #[test]
    fn direct_chat_creation_uses_local_native_thread_transport_and_checks_identity() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::mpsc;

        let owner = "aaaaaaaa-1111-2222-3333-444444444444";
        let peer = "bbbbbbbb-1111-2222-3333-444444444444";
        let person = PersonSearchResult {
            id: peer.into(),
            display_name: "Alex Silva".into(),
            email: "alex@example.test".into(),
            job_title: None,
        };
        let expected_id = direct_thread_id(owner, peer).unwrap();
        let encoded_id = expected_id.replace(':', "%3A").replace('@', "%40");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let location = format!("{base}/v1/threads/{encoded_id}");
        let (request_tx, request_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            loop {
                let header_end = bytes
                    .windows(4)
                    .position(|value| value == b"\r\n\r\n")
                    .map(|index| index + 4);
                if let Some(header_end) = header_end {
                    let headers = String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
                    let content_length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|length| length.trim().parse::<usize>().ok())
                        .unwrap_or_default();
                    if bytes.len() >= header_end + content_length {
                        break;
                    }
                }
                let mut chunk = [0u8; 2048];
                let count = socket.read(&mut chunk).unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&chunk[..count]);
            }
            let request = String::from_utf8(bytes).unwrap();
            let lowered = request.to_lowercase();
            assert!(lowered.contains("authentication: skypetoken=chat-fixture"));
            request_tx.send(request).unwrap();
            write!(socket, "HTTP/1.1 201 Created\r\nLocation: {location}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
        });

        let mut config = ost::config::Config::default();
        config.set_skype_token("chat-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let chat = runtime()
            .unwrap()
            .block_on(create_direct_chat_with(&base, owner, &person, |url, body| async move {
                let response = client.chat_post(&url, &body).await.map_err(native_error)?;
                Ok(ThreadCreateReply {
                    status: response.status().as_u16(),
                    location: response
                        .headers()
                        .get("Location")
                        .and_then(|value| value.to_str().ok())
                        .map(str::to_owned),
                })
            }))
            .unwrap();

        let request = request_rx.recv().unwrap();
        let (headers, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("POST /v1/threads HTTP/1.1"));
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["properties"]["threadType"], "chat");
        assert_eq!(body["properties"]["chatFilesIndexId"], "2");
        assert_eq!(body["properties"]["fixedRoster"], "true");
        assert_eq!(body["properties"]["uniquerosterthread"], "true");
        assert_eq!(body["members"].as_array().unwrap().len(), 2);
        assert!(body["members"].as_array().unwrap().iter().any(|member| {
            member["id"] == format!("8:orgid:{owner}")
        }));
        assert!(body["members"].as_array().unwrap().iter().any(|member| {
            member["id"] == format!("8:orgid:{peer}")
        }));
        assert_eq!(chat.id, expected_id);
        assert_eq!(chat.person_id.as_deref(), Some(peer));
        assert!(direct_thread_id(owner, owner).is_err());
        assert!(direct_thread_body(owner, owner).is_err());
        server.join().unwrap();
    }

    #[test]
    fn direct_chat_location_must_match_service_and_expected_roster() {
        let owner = "aaaaaaaa-1111-2222-3333-444444444444";
        let peer = "bbbbbbbb-1111-2222-3333-444444444444";
        let expected = direct_thread_id(owner, peer).unwrap();
        let valid = format!("/v1/threads/{}", expected.replace(':', "%3A").replace('@', "%40"));
        assert_eq!(
            parse_direct_thread_location("https://chat.example.test", &valid, &expected).unwrap(),
            expected
        );
        assert!(parse_direct_thread_location(
            "https://chat.example.test",
            "https://evil.example.test/v1/threads/19%3Atest%40unq.gbl.spaces",
            &expected
        )
        .is_err());
        assert!(parse_direct_thread_location(
            "https://chat.example.test",
            "/v1/threads/19%3Aother%40unq.gbl.spaces",
            &expected
        )
        .is_err());
    }

    fn fixture_person(id: &str, name: &str) -> PersonSearchResult {
        PersonSearchResult {
            id: id.into(),
            display_name: name.into(),
            email: format!("{}@example.test", name.to_lowercase().replace(' ', ".")),
            job_title: None,
        }
    }

    #[test]
    fn group_create_body_keeps_owner_and_unique_selected_guids() {
        let owner = "aaaaaaaa-1111-2222-3333-444444444444";
        let first = "bbbbbbbb-1111-2222-3333-444444444444";
        let second = "cccccccc-1111-2222-3333-444444444444";
        let body = group_thread_body(
            owner,
            &[
                fixture_person(first, "Alex One"),
                fixture_person(second, "Alex Two"),
                fixture_person(first, "Duplicate"),
                fixture_person(owner, "Current user"),
            ],
            "  Projeto X  ",
        )
        .unwrap();

        assert_eq!(body["properties"]["threadType"], "chat");
        assert_eq!(body["properties"]["chatFilesIndexId"], "2");
        assert_eq!(body["properties"]["topic"], "Projeto X");
        assert_eq!(body["members"].as_array().unwrap().len(), 3);
        assert_eq!(body["members"][0]["id"], format!("8:orgid:{owner}"));
        assert_eq!(body["members"][1]["id"], format!("8:orgid:{first}"));
        assert_eq!(body["members"][2]["id"], format!("8:orgid:{second}"));
        assert!(body["members"].as_array().unwrap().iter().all(|member| member["role"] == "Admin"));
        assert!(body["properties"].get("fixedRoster").is_none());
        assert!(body["properties"].get("uniquerosterthread").is_none());
    }

    #[test]
    fn group_validation_rejects_invalid_names_and_insufficient_people() {
        let owner = "aaaaaaaa-1111-2222-3333-444444444444";
        let first = fixture_person("bbbbbbbb-1111-2222-3333-444444444444", "Alex");
        assert!(normalized_group_title("  \n ").is_err());
        assert!(normalized_group_title(&"x".repeat(GROUP_CHAT_MAX_TITLE_CHARS + 1)).is_err());
        assert!(normalized_group_title("Grupo\ninválido").is_err());
        assert!(group_thread_body(owner, std::slice::from_ref(&first), "Grupo").is_err());
        assert!(group_thread_body(owner, &[first.clone(), first], "Grupo").is_err());
        assert!(group_thread_body(owner, &[], "Grupo").is_err());
    }

    #[test]
    fn group_routes_encode_thread_and_member_ids_and_bind_topic_property() {
        let base = "https://chat.example.test/";
        let thread = "19:room@thread.v2";
        assert_eq!(
            group_thread_endpoint(base, thread, "members").unwrap(),
            "https://chat.example.test/v1/threads/19%3Aroom%40thread.v2/members"
        );
        let title = url::Url::parse(&group_title_endpoint(base, thread).unwrap()).unwrap();
        assert_eq!(title.path(), "/v1/threads/19%3Aroom%40thread.v2/properties");
        assert_eq!(title.query_pairs().find(|(key, _)| key == "name").unwrap().1, "topic");
        let roster = url::Url::parse(&group_members_endpoint(base, thread).unwrap()).unwrap();
        let roster_query: HashMap<_, _> = roster.query_pairs().into_owned().collect();
        assert_eq!(roster_query.get("view").map(String::as_str), Some("msnp24Equivalent"));
        assert_eq!(roster_query.get("pageSize").map(String::as_str), Some("100"));
        let mri = "8:orgid:bbbbbbbb-1111-2222-3333-444444444444";
        assert_eq!(
            group_thread_endpoint(base, thread, &format!("members/{}", urlencoding::encode(mri))).unwrap(),
            "https://chat.example.test/v1/threads/19%3Aroom%40thread.v2/members/8%3Aorgid%3Abbbbbbbb-1111-2222-3333-444444444444"
        );
        assert_eq!(
            group_leave_endpoint(base, thread, "aaaaaaaa-1111-2222-3333-444444444444").unwrap(),
            "https://chat.example.test/v1/threads/19%3Aroom%40thread.v2/members/8%3Aorgid%3Aaaaaaaaa-1111-2222-3333-444444444444"
        );
        assert!(group_leave_endpoint(base, thread, "invalid-owner").is_err());
        assert!(group_thread_endpoint(base, "../../evil", "members").is_err());
        assert!(group_thread_endpoint(base, thread, "members/../../evil").is_err());
    }

    #[test]
    fn group_location_is_bound_to_same_service_and_thread_route() {
        assert_eq!(
            parse_created_group_location(
                "https://chat.example.test",
                "/v1/threads/19%3Aroom%40thread.v2"
            ).unwrap(),
            "19:room@thread.v2"
        );
        for invalid in [
            "https://evil.example.test/v1/threads/19%3Aroom%40thread.v2",
            "/v2/threads/19%3Aroom%40thread.v2",
            "/v1/threads/../evil",
            "/v1/threads/19%3Aroom%40thread.v2?other=1",
        ] {
            assert!(parse_created_group_location("https://chat.example.test", invalid).is_err());
        }
    }

    #[test]
    fn native_member_parser_keeps_identity_role_and_deduplicates() {
        let first = "8:orgid:aaaaaaaa-1111-2222-3333-444444444444";
        let second = "8:orgid:bbbbbbbb-1111-2222-3333-444444444444";
        let members = parse_chat_members(&serde_json::json!({"members": [
            {"id": first, "role": "Admin", "friendlyName": "Ari"},
            {"id": second, "role": "User", "properties": {"friendlyName": "Alex Silva"}},
            {"id": "8:orgid:cccccccc-1111-2222-3333-444444444444"},
            {"id": first, "role": "User", "friendlyName": "duplicate"},
            {"id": "", "role": "Admin"}
        ]})).unwrap();
        assert_eq!(members.len(), 3);
        assert_eq!(members[0].mri, first);
        assert_eq!(members[0].person_id.as_deref(), Some("aaaaaaaa-1111-2222-3333-444444444444"));
        assert_eq!(members[0].display_name, "Ari");
        assert_eq!(members[0].role.as_deref(), Some("Admin"));
        assert_eq!(members[1].display_name, "Alex Silva");
        assert_eq!(members[1].role.as_deref(), Some("User"));
        assert_eq!(members[2].display_name, "");
        assert_eq!(members[2].role, None);
        assert!(parse_chat_members(&serde_json::json!({"unexpected": []})).is_err());
    }

    #[test]
    fn mention_directory_name_matches_the_roster_id_and_skips_named_rows() {
        let ana = "bbbbbbbb-2222-2222-2222-222222222222";
        let bruno = "cccccccc-3333-3333-3333-333333333333";
        let owner = "aaaaaaaa-1111-1111-1111-111111111111";
        assert_eq!(mention_directory_path(&format!("8:ORGID:{ana}")).as_deref(), Some(format!("/users/{ana}?$select=id,displayName").as_str()));
        assert!(mention_directory_path("bot").is_none());
        assert_eq!(directory_display_name(&serde_json::json!({"id": ana, "displayName": "Ana Beatriz"}), ana).as_deref(), Some("Ana Beatriz"));
        assert!(directory_display_name(&serde_json::json!({"id": bruno, "displayName": "Outra"}), ana).is_none());
        assert!(directory_display_name(&serde_json::json!({"displayName": "Ana Beatriz"}), ana).is_none());
        assert!(directory_display_name(&serde_json::json!({"id": ana, "displayName": ""}), ana).is_none());
        let members = vec![
            ChatMemberSummary { mri: format!("8:orgid:{ana}"), person_id: Some(ana.into()), display_name: String::new(), role: None },
            ChatMemberSummary { mri: format!("8:orgid:{bruno}"), person_id: Some(bruno.into()), display_name: "Bruno".into(), role: None },
            ChatMemberSummary { mri: format!("8:orgid:{owner}"), person_id: Some(owner.into()), display_name: String::new(), role: None },
            ChatMemberSummary { mri: "8:bot".into(), person_id: None, display_name: String::new(), role: None },
        ];
        let targets = mention_name_targets(&members);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].2, ana);
        assert_eq!(targets[1].2, owner);
        assert!(!targets.iter().any(|target| target.2 == bruno));
    }

    #[test]
    fn group_create_posts_to_native_chat_service_and_checks_location() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let owner = "aaaaaaaa-1111-2222-3333-444444444444";
        let peers = vec![
            fixture_person("bbbbbbbb-1111-2222-3333-444444444444", "Alex One"),
            fixture_person("cccccccc-1111-2222-3333-444444444444", "Alex Two"),
        ];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (request_tx, request_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut bytes = Vec::new();
            loop {
                let header_end = bytes.windows(4).position(|value| value == b"\r\n\r\n").map(|i| i + 4);
                if let Some(header_end) = header_end {
                    let headers = String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
                    let content_length = headers.lines().find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|length| length.trim().parse::<usize>().ok()).unwrap_or_default();
                    if bytes.len() >= header_end + content_length { break; }
                }
                let mut chunk = [0u8; 2048];
                let count = socket.read(&mut chunk).unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&chunk[..count]);
            }
            let request = String::from_utf8(bytes).unwrap();
            assert!(request.to_ascii_lowercase().contains("authentication: skypetoken=group-create-fixture"));
            request_tx.send(request).unwrap();
            let location = "/v1/threads/19%3Agrouproom%40thread.v2";
            write!(socket, "HTTP/1.1 201 Created\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("group-create-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let chat = runtime().unwrap().block_on(create_group_chat_with(
            &base,
            owner,
            "Projeto X",
            &peers,
            |url, body| async move {
                let response = client.chat_post(&url, &body).await.map_err(native_error)?;
                Ok(ThreadCreateReply {
                    status: response.status().as_u16(),
                    location: response.headers().get("Location").and_then(|v| v.to_str().ok()).map(str::to_owned),
                })
            },
        )).unwrap();
        let request = request_rx.recv().unwrap();
        let (headers, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(headers.to_ascii_lowercase().starts_with("post /v1/threads http/1.1"));
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["properties"]["topic"], "Projeto X");
        assert_eq!(body["properties"]["threadType"], "chat");
        assert_eq!(body["members"].as_array().unwrap().len(), 3);
        assert!(body["properties"].get("fixedRoster").is_none());
        assert_eq!(chat.id, "19:grouproom@thread.v2");
        assert!(chat.is_group);
        server.join().unwrap();
    }

    #[test]
    fn native_roster_read_uses_chat_service_query_and_skype_auth() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::mpsc;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (request_tx, request_rx) = mpsc::channel();
        let body = serde_json::json!({"members":[{
            "id":"8:orgid:aaaaaaaa-1111-2222-3333-444444444444",
            "role":"Admin",
            "friendlyName":"Ari Silva"
        }]}).to_string();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut bytes = Vec::new();
            while !bytes.windows(4).any(|value| value == b"\r\n\r\n") {
                let mut chunk = [0u8; 2048];
                let count = socket.read(&mut chunk).unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&chunk[..count]);
            }
            let request = String::from_utf8(bytes).unwrap();
            let lowered = request.to_ascii_lowercase();
            assert!(lowered.starts_with("get /v1/threads/19%3aroom%40thread.v2/members?"));
            assert!(lowered.contains("view=msnp24equivalent"));
            assert!(lowered.contains("pagesize=100"));
            assert!(lowered.contains("authentication: skypetoken=roster-fixture"));
            request_tx.send(()).unwrap();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("roster-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base.clone()}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let url = group_members_endpoint(&base, "19:room@thread.v2").unwrap();
        let members = runtime().unwrap().block_on(async {
            let response = client.chat_get(&url).await.map_err(native_error)?;
            let value = response.json::<Value>().await.map_err(native_error)?;
            parse_chat_members(&value)
        }).unwrap();
        request_rx.recv().unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].display_name, "Ari Silva");
        assert_eq!(members[0].role.as_deref(), Some("Admin"));
        server.join().unwrap();
    }

    #[test]
    fn group_rename_roster_and_leave_use_native_verbs_and_skype_auth() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let expected = [
                ("put", "properties?name=topic", "new title"),
                ("put", "members", "bbbbbbbb-1111-2222-3333-444444444444"),
                ("delete", "members/8%3aorgid%3abbbbbbbb-1111-2222-3333-444444444444", ""),
                ("delete", "members/8%3aorgid%3aaaaaaaaa-1111-2222-3333-444444444444", ""),
            ];
            for (method, suffix, body_match) in expected {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut bytes = Vec::new();
                loop {
                    let header_end = bytes.windows(4).position(|value| value == b"\r\n\r\n").map(|i| i + 4);
                    if let Some(header_end) = header_end {
                        let headers = String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
                        let content_length = headers.lines().find_map(|line| line.strip_prefix("content-length:"))
                            .and_then(|length| length.trim().parse::<usize>().ok()).unwrap_or_default();
                        if bytes.len() >= header_end + content_length { break; }
                    }
                    let mut chunk = [0u8; 2048];
                    let count = socket.read(&mut chunk).unwrap();
                    assert_ne!(count, 0);
                    bytes.extend_from_slice(&chunk[..count]);
                }
                let request = String::from_utf8(bytes).unwrap();
                let lowered = request.to_ascii_lowercase();
                assert!(lowered.starts_with(&format!("{method} /v1/threads/19%3aroom%40thread.v2/{suffix}")));
                assert!(lowered.contains("authentication: skypetoken=group-mutation-fixture"));
                assert!(lowered.contains(&body_match.to_ascii_lowercase()));
                write!(socket, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            }
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("group-mutation-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base.clone()}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let thread_id = "19:room@thread.v2";
        let owner = "aaaaaaaa-1111-2222-3333-444444444444";
        let mri = "8:orgid:bbbbbbbb-1111-2222-3333-444444444444";
        let operations = [
            (group_title_endpoint(&base, thread_id).unwrap(), ThreadMutation::Put(serde_json::json!({"topic":"new title"}))),
            (group_thread_endpoint(&base, thread_id, "members").unwrap(), ThreadMutation::Put(serde_json::json!({"members":[{"id":mri,"role":"Admin"}]}))),
            (group_thread_endpoint(&base, thread_id, &format!("members/{}", urlencoding::encode(mri))).unwrap(), ThreadMutation::Delete),
            (group_leave_endpoint(&base, thread_id, owner).unwrap(), ThreadMutation::Delete),
        ];
        for (endpoint, operation) in operations {
            let client_ref = &client;
            runtime().unwrap().block_on(mutate_group_with(
                &base,
                endpoint,
                operation,
                |url, operation| async move {
                    let response = match operation {
                        ThreadMutation::Put(body) => client_ref.chat_put(&url, &body).await,
                        ThreadMutation::Delete => client_ref.chat_delete(&url, None).await,
                    }.map_err(native_error)?;
                    Ok(ThreadMutationReply { status: response.status().as_u16() })
                },
            )).unwrap();
        }
        server.join().unwrap();
    }
}

#[cfg(test)]
mod reaction_transport_tests {
    use super::*;

    #[test]
    fn chat_update_reads_an_older_message_and_keeps_its_own_like() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let chat = "19:fixture@thread.v2";
        let worker = std::thread::spawn(move || {
            let recent = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(recent.method().as_str(), "GET");
            assert!(recent.url().contains("/messages?pageSize=50"));
            recent.respond(tiny_http::Response::from_string(
                r#"{"messages":[{"id":"99","messagetype":"Text","content":"Recente"}]}"#,
            )).unwrap();

            let changed = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(changed.method().as_str(), "GET");
            let url = url::Url::parse(&format!("http://fixture{}", changed.url())).unwrap();
            assert_eq!(
                url.path(),
                "/v1/users/ME/conversations/19%3Afixture%40thread.v2/messages/42"
            );
            assert!(url.query_pairs().any(|(key, value)| {
                key == "view" && value == "msnp24Equivalent|supportsMessageProperties"
            }));
            let message = serde_json::json!({
                "id": "42", "messagetype": "Text", "content": "Mais antiga",
                "properties": {
                    "emotions": [{"key": "LIKE", "users": [{"mri": "8:orgid:user"}]}],
                    "emotionsSummary": []
                },
                "annotationsSummary": {"emotions": {"like": 1}}
            });
            changed.respond(tiny_http::Response::from_string(message.to_string())).unwrap();
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("history-reaction-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService": base}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let page = runtime().unwrap().block_on(read_chat_page(&client, chat, None, &["42".into()])).unwrap();
        worker.join().unwrap();
        assert_eq!(page.messages.len(), 2);
        let updated = page.messages.into_iter().find(|message| message.id == "42").unwrap();
        let message = message_from_native(updated, "user");
        assert_eq!(message.reactions.len(), 1);
        assert_eq!(message.reactions[0].emoji, "👍");
        assert_eq!(message.reactions[0].count, 1);
        assert!(crate::reactions::contains_own(&message.reactions[0], "user"));
    }

    #[test]
    fn extended_reaction_history_crosses_the_native_http_adapter_without_losing_keys() {
        let server=tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url=format!("http://{}/fixture/messages",server.server_addr());
        let worker=std::thread::spawn(move || {
            let incoming=server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(incoming.method().as_str(),"GET");
            let body=serde_json::json!({"messages":[{
                "id":"42","messagetype":"Text","content":"Mensagem fictícia",
                "from":"https://chat.test/contacts/8:orgid:peer","imdisplayname":"Pessoa",
                "originalarrivaltime":"2026-11-11T10:00:00Z",
                "properties":{"emotions":[{"key":"1f44a_oncomingfist-tone1","users":[{"mri":"8:orgid:user","displayName":"Pessoa atual"}]}],
                    "emotionsSummary":[{"key":"1f44a_oncomingfist-tone1","count":8}]}
            }]});
            incoming.respond(tiny_http::Response::from_string(body.to_string())).unwrap();
        });
        let mut config=ost::config::Config::default();
        config.set_skype_token("history-reaction-fixture".into(),Some(3600));
        let client=ost::api::client::TeamsClient::from_config(config);
        let mut page=runtime().unwrap().block_on(ost::api::read_messages_page(&client,"fixture",50,Some(&url))).unwrap();
        worker.join().unwrap();
        assert_eq!(page.messages.len(),1);
        let adapted=message_from_native(page.messages.pop().unwrap(),"user");
        assert_eq!(adapted.reactions.len(),1);
        assert_eq!(adapted.reactions[0].emoji,"1f44a_oncomingfist-tone1");
        assert_eq!(adapted.reactions[0].count,8);
        assert!(crate::reactions::contains_own(&adapted.reactions[0],"user"));
    }

    #[test]
    fn native_image_files_without_html_slots_survive_and_follow_the_caption() {
        let server=tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url=format!("http://{}/fixture/messages",server.server_addr());
        let worker=std::thread::spawn(move || {
            let request=server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            let files=serde_json::json!([{"id":"native-file","version":2,"title":"capture.png","type":"png","objectUrl":"https://example.sharepoint.com/capture.png","filePreview":{"previewUrl":"https://api.asm.skype.com/v1/objects/0-native/views/imgo","previewWidth":500,"previewHeight":300}}]).to_string();
            let body=serde_json::json!({"messages":[
                {"id":"caption-file","messagetype":"RichText/Html","content":"<p>Oi, equipe.</p><p><a href='https://example.test/build'>Ver build</a></p>","properties":{"files":files.clone()}},
                {"id":"image-only-file","messagetype":"RichText/Html","content":"","properties":{"files":files}}
            ]});
            request.respond(tiny_http::Response::from_string(body.to_string())).unwrap();
        });
        let mut config=ost::config::Config::default();config.set_skype_token("file-no-slot-fixture".into(),Some(3600));
        let client=ost::api::client::TeamsClient::from_config(config);
        let page=runtime().unwrap().block_on(ost::api::read_messages_page(&client,"fixture",50,Some(&url))).unwrap();
        worker.join().unwrap();
        let mut messages=page.messages.into_iter().map(|message|message_from_native(message,"owner")).collect::<Vec<_>>();
        let caption=messages.iter().find(|message|message.id=="caption-file").unwrap();
        assert_eq!(caption.images.len(),1,"native file preview does not require an HTML slot");
        let doc=caption.rich.as_ref().unwrap();
        assert_eq!(doc.blocks[0].runs[0].text,"Oi, equipe.");
        assert!(doc.blocks[1].runs[0].style.link.is_some());
        assert!(doc.blocks[2].media.is_some());
        assert_eq!(messages.len(),2,"image-only file must survive native history filtering");
        let image=messages.iter_mut().find(|message|message.id=="image-only-file").unwrap();
        assert_eq!(image.images.len(),1);
    }

    #[test]
    fn received_mixed_file_messages_keep_caption_links_and_image_order() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/fixture/messages", server.server_addr());
        let worker = std::thread::spawn(move || {
            let request = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            let body = serde_json::json!({"messages":[{"id":"mixed-file", "messagetype":"RichText/Html", "content":"<p>Olá, equipe.</p><p>O build falhou: <a href='https://example.test/build'>ver build</a></p><attachment id='file-1'></attachment><p>Podem conferir?</p>", "imdisplayname":"Ana", "properties":{"files":serde_json::json!([{"id":"file-1","version":2,"title":"captura.png","type":"png","objectUrl":"https://example.sharepoint.com/captura.png","fileInfo":{},"filePreview":{"previewUrl":"https://api.asm.skype.com/v1/objects/0-file/views/imgpsh_fullsize","previewWidth":500,"previewHeight":300}}]).to_string()}}]});
            request.respond(tiny_http::Response::from_string(body.to_string())).unwrap();
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("mixed-file-fixture".into(), Some(3600));
        let client = ost::api::client::TeamsClient::from_config(config);
        let mut page = runtime().unwrap().block_on(ost::api::read_messages_page(&client,"fixture",50,Some(&url))).unwrap();
        worker.join().unwrap();
        let adapted = message_from_native(page.messages.pop().unwrap(), "owner");
        assert!(adapted.body.contains("Olá, equipe."), "file metadata must not erase the caption");
        let doc = adapted.rich.as_ref().expect("mixed message keeps its rich document");
        assert_eq!(adapted.images.len(), 1, "typed file preview must reach the media loader");
        assert!(doc.blocks[1].runs.iter().any(|run|run.style.link.as_deref()==Some("https://example.test/build")));
        assert!(doc.blocks[2].media.is_some(), "preview occupies the attachment position");
        assert_eq!(doc.blocks[3].runs[0].text, "Podem conferir?");
        assert!(!doc.clipboard_payload().text.contains("Anexo sem prévia"));
    }

    #[test]
    fn ordinal_mentions_in_history_resolve_by_metadata_identity() {
        let server=tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url=format!("http://{}/fixture/messages",server.server_addr());
        let owner="aaaaaaaa-1111-2222-3333-444444444444";
        let worker=std::thread::spawn(move || {
            let request=server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            let mentions=serde_json::json!([{"itemid":"0","mri":format!("8:orgid:{owner}"),"mentionType":"person","displayName":"Pessoa atual"}]);
            let body=serde_json::json!({"messages":[{"id":"mention-fixture","messagetype":"RichText/Html","content":"<p>Olá <span itemtype='http://schema.skype.com/Mention' itemid='0'>Pessoa atual</span></p>","imdisplayname":"Pessoa de teste","properties":{"mentions":mentions.to_string()}}]});
            request.respond(tiny_http::Response::from_string(body.to_string())).unwrap();
        });
        let mut config=ost::config::Config::default();
        config.set_skype_token("mentions-history-fixture".into(),Some(3600));
        let client=ost::api::client::TeamsClient::from_config(config);
        let mut page=runtime().unwrap().block_on(ost::api::read_messages_page(&client,"fixture",50,Some(&url))).unwrap();
        worker.join().unwrap();
        let adapted=message_from_native(page.messages.pop().unwrap(),owner);
        assert!(adapted.mentions_me,"ordinal itemid must resolve to the MRI in properties.mentions");
    }

    fn exercise(remove: bool, status: u16) -> Result<(), String> {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let worker = std::thread::spawn(move || {
            let mut incoming = server.recv_timeout(Duration::from_secs(5)).unwrap().expect("local reaction request");
            assert_eq!(incoming.method().as_str(), if remove { "DELETE" } else { "PUT" });
            assert_eq!(incoming.url(), "/v1/users/ME/conversations/19%3Aroom%40thread.v2/messages/42/properties?name=emotions");
            assert!(incoming.headers().iter().any(|header| {
                header.field.equiv("Authentication") && header.value.as_str() == "skypetoken=reaction-fixture"
            }));
            assert!(!incoming.headers().iter().any(|header| header.field.equiv("Authorization")));
            let mut body = String::new();
            incoming.as_reader().read_to_string(&mut body).unwrap();
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body["emotions"]["key"], "surprised");
            if remove { assert!(body["emotions"].get("value").is_none()); }
            else { assert_eq!(body["emotions"]["value"], 1720000000123_i64); }
            incoming.respond(tiny_http::Response::empty(status)).unwrap();
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("reaction-fixture".into(), Some(3600));
        let client = ost::api::client::TeamsClient::from_config(config);
        let request = crate::reactions::request(&base, "19:room@thread.v2", "42", "😮", remove, 1720000000123).unwrap();
        let result = runtime().unwrap().block_on(send_chat_reaction(&client, request));
        worker.join().unwrap();
        result
    }

    #[test]
    fn native_emotion_add_uses_put_and_accepts_empty_service_ack() {
        exercise(false, 204).unwrap();
    }

    #[test]
    fn native_emotion_remove_uses_delete_with_key_in_body() {
        exercise(true, 204).unwrap();
    }

    #[test]
    fn denied_emotion_is_a_failure_without_exposing_service_url() {
        let error = exercise(false, 403).unwrap_err();
        assert_eq!(error, "O Teams não permitiu alterar esta reação.");
        assert!(!error.contains("http"));
    }
}

#[cfg(test)]
mod avatar_group_transport_tests {
    use super::*;
    const ME: &str = "11111111-1111-1111-1111-111111111111";
    const A: &str = "22222222-2222-2222-2222-222222222222";
    const B: &str = "33333333-3333-3333-3333-333333333333";

    fn exercise(include_members: bool) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let worker = std::thread::spawn(move || {
            let roster = serde_json::json!([
                {"id":format!("8:orgid:{ME}")},
                {"id":format!("8:orgid:{A}"),"friendlyName":"Ana"},
                {"id":format!("8:orgid:{B}"),"friendlyName":"Bruno"}
            ]);
            let mut body = serde_json::json!({"properties":{"threadType":"chat","picture":"image@https://example.test/group.png"}});
            if include_members {
                body["members"] = roster.clone();
            } else {
                body["threadProperties"] = body["properties"].clone();
                body["properties"] = serde_json::json!({"alerts":"false"});
            }
            for index in 0..if include_members { 1 } else { 2 } {
                let request = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                assert_eq!(request.method().as_str(), "GET");
                assert!(request.headers().iter().any(|header| header.field.equiv("Authentication") && header.value.as_str() == "skypetoken=avatar-fixture"));
                assert!(!request.headers().iter().any(|header| header.field.equiv("Authorization")));
                if index == 0 {
                    assert_eq!(request.url(), "/v1/threads/19%3Agroup%40thread.v2?view=msnp24Equivalent");
                    request.respond(tiny_http::Response::from_string(body.to_string())).unwrap();
                } else {
                    assert_eq!(request.url(), "/v1/threads/19%3Agroup%40thread.v2/members?view=msnp24Equivalent&pageSize=100");
                    request.respond(tiny_http::Response::from_string(serde_json::json!({"members":roster}).to_string())).unwrap();
                }
            }
        });
        let mut config = ost::config::Config::default();
        config.set_skype_token("avatar-fixture".into(), Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base}));
        let client = ost::api::client::TeamsClient::from_config(config);
        let group = runtime().unwrap().block_on(avatar_group_info_with(&client, "19:group@thread.v2", ME)).unwrap();
        assert_eq!(group.members.len(), 2);
        assert_eq!(group.members[0].id, A);
        assert_eq!(group.picture.as_deref(), Some("image@https://example.test/group.png"));
        worker.join().unwrap();
    }

    #[test]
    fn avatar_thread_response_retains_custom_picture_and_members_without_duplicate_roster_read() { exercise(true); }

    #[test]
    fn avatar_thread_without_roster_reads_native_members_before_building_a_composite() { exercise(false); }
    #[test]
    fn mention_payload_posts_native_metadata_and_keeps_quoted_reply_properties() {
        let server=tiny_http::Server::http("127.0.0.1:0").unwrap();let base=format!("http://{}",server.server_addr());
        let worker=std::thread::spawn(move||{
            let mut request=server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(request.url(),"/v1/users/ME/conversations/test-chat/messages");
            let payload:Value=serde_json::from_reader(request.as_reader()).unwrap();
            assert_eq!(payload["clientmessageid"],"mention-key");
            assert_eq!(payload["properties"]["importance"], "high");
            let metadata:Value=serde_json::from_str(payload["properties"]["mentions"].as_str().unwrap()).unwrap();
            assert_eq!(metadata[0]["mri"],"8:orgid:11111111-1111-1111-1111-111111111111");
            assert!(payload["content"].as_str().unwrap().contains("itemid=\"0\""));
            assert!(payload["properties"]["qtdMsgs"].as_str().is_some());
            request.respond(tiny_http::Response::from_string("{\"id\":\"fixture-result\"}").with_status_code(201)).unwrap();
        });
        let mut config=ost::config::Config::default();config.set_skype_token("skype-fixture".into(),Some(3600));
        config.set_region_gtms(serde_json::json!({"chatService":base}));
        let client=ost::api::client::TeamsClient::from_config(config);
        let formatting=crate::message_body::ComposerFormatting{mentions:vec![crate::mention_composer::Range{start:0,end:3,entry:crate::mention_composer::Entry{id:"11111111-1111-1111-1111-111111111111".into(),name:"Ana".into(),everyone:false}}],..Default::default()};
        let document=crate::message_body::Document::from_editor("Ana, olá",&formatting);
        let context=crate::quoted_reply::Context{message_id:"1793400000000".into(),sender:"8:orgid:22222222-2222-2222-2222-222222222222".into(),author:"Bruno".into(),timestamp_ms:Some(1793400000000),preview:"Original".into()};
        runtime().unwrap().block_on(post_quote_with_client(&client,"test-chat",&context,&document.to_html(),"mention-key",crate::mentions::outgoing_metadata(&document,"test-chat"),ost::api::MessageImportance::High)).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn echo_bot_chat_posts_official_bot_mri_and_validates_same_origin_location() {
        let owner = "11111111-1111-1111-1111-111111111111";
        let thread = "19:28_cf28171e-fcfd-47e4-a1d6-79460b0b3ca0_11111111-1111-1111-1111-111111111111@unq.gbl.spaces";
        let service = "https://amer.ng.msg.teams.microsoft.com/v1";
        let mut posted_body = Value::Null;
        let id = runtime()
            .unwrap()
            .block_on(ensure_echo_bot_chat_with(service, owner, |url, body| {
                assert_eq!(url, "https://amer.ng.msg.teams.microsoft.com/v1/threads");
                posted_body = body;
                async move {
                    Ok(ThreadCreateReply {
                        status: 201,
                        location: Some(format!(
                            "https://amer.ng.msg.teams.microsoft.com/v1/threads/{}",
                            urlencoding::encode(thread)
                        )),
                    })
                }
            }))
            .unwrap();
        assert_eq!(id, thread);
        assert_eq!(posted_body["members"][0]["id"], format!("8:orgid:{owner}"));
        assert_eq!(posted_body["members"][1]["id"], crate::meeting::ECHO_BOT_MRI);
        let rejected = parse_echo_bot_thread_location(
            service,
            "https://evil.example/v1/threads/19:demo@unq.gbl.spaces",
        );
        assert!(rejected.is_err());
    }

    #[test]
    fn native_error_sanitizes_cli_token_expired_messages() {
        let formatted = native_error("Skype token expired. Run 'teams-cli login'.");
        assert!(!formatted.contains("teams-cli"));
        assert_eq!(formatted, crate::i18n::tr("The Teams session expired."));
        assert_eq!(
            native_error("HTTP 403 for https://example.test"),
            "Teams: HTTP 403 for https://example.test"
        );
    }

    #[test]
    fn apply_pin_mutation_orders_newest_first_deduplicates_and_unpins() {
        let mut ids = apply_pin_mutation(&[], "100", true);
        assert_eq!(ids, ["100"]);
        ids = apply_pin_mutation(&ids, "200", true);
        assert_eq!(ids, ["200", "100"]);
        ids = apply_pin_mutation(&ids, "100", true);
        assert_eq!(ids, ["100", "200"]);
        ids = apply_pin_mutation(&ids, "100", false);
        assert_eq!(ids, ["200"]);
        ids = apply_pin_mutation(&ids, "200", false);
        assert!(ids.is_empty());

        let many: Vec<String> = (1..=15).map(|n| n.to_string()).collect();
        let capped = apply_pin_mutation(&many, "999", true);
        assert_eq!(capped.len(), MAX_PINNED_MESSAGES);
        assert_eq!(capped[0], "999");
    }

    #[test]
    fn reconcile_chat_directory_preserves_pins_unless_pinned_items_explicitly_present() {
        let previous = vec![ChatSummary {
            id: "19:room@thread.v2".into(),
            title: "Room".into(),
            has_thread_properties: true,
            has_pinned_items_property: true,
            pinned_message_ids: vec!["1727000000100".into()],
            ..Default::default()
        }];
        // CSA `view=mychats` returns `threadProperties` (topic/picture) without `pinnedItems`.
        // Refreshing the chat directory must NOT wipe previously resolved pinned messages!
        let mychats_refresh = vec![ChatSummary {
            id: "19:room@thread.v2".into(),
            title: "Room".into(),
            has_thread_properties: true,
            has_pinned_items_property: false,
            pinned_message_ids: vec![],
            ..Default::default()
        }];
        let kept = reconcile_chat_directory(&previous, mychats_refresh, None);
        assert_eq!(kept[0].pinned_message_ids, ["1727000000100"]);

        let cleared = vec![ChatSummary {
            id: "19:room@thread.v2".into(),
            title: "Room".into(),
            has_thread_properties: true,
            has_pinned_items_property: true,
            pinned_message_ids: vec![],
            ..Default::default()
        }];
        let updated = reconcile_chat_directory(&previous, cleared, None);
        assert!(updated[0].pinned_message_ids.is_empty());
    }

    #[test]
    fn merge_pinned_message_ids_deduplicates_and_preserves_order() {
        let merged = merge_pinned_message_ids(
            &["1727000000900".into(), "1727000000500".into()],
            &["1727000000500".into(), "1727000000100".into()],
        );
        assert_eq!(
            merged,
            ["1727000000900", "1727000000500", "1727000000100"]
        );
    }

    #[test]
    fn osearch_chat_messages_filters_by_thread_strips_html_and_paginates() {
        let body = osearch_chat_messages_body("19:room@thread.v2", "deploy", 0, 2);
        assert_eq!(body["OPTION"]["RESULTCOUNT"], 3);
        assert_eq!(body["QUERYSTRING"]["and"][0]["All"], "deploy");
        assert_eq!(body["QUERYSTRING"]["and"][1]["ThreadId"], "19:room@thread.v2");

        let response = serde_json::json!([
            {
                "ServerMessageId": "1001",
                "ConversationId": "19:room@thread.v2",
                "SenderDisplayName": "Ana",
                "OriginalArrivalTime": "2026-12-20T10:15:00Z",
                "Content": "<p>Deploy <b>aprovado</b> agora</p>"
            },
            {
                "ServerMessageId": "1002",
                "ConversationId": "19:other@thread.v2",
                "SenderDisplayName": "Outro",
                "OriginalArrivalTime": "2026-12-20T10:16:00Z",
                "Content": "<p>Deploy em outro chat</p>"
            },
            {
                "ServerMessageId": "1003",
                "ConversationId": "19:room@thread.v2",
                "SenderDisplayName": "Bruno",
                "OriginalArrivalTime": "2026-12-19T18:00:00Z",
                "Content": "Deploy anterior"
            },
            {
                "ServerMessageId": "1004",
                "ConversationId": "19:room@thread.v2",
                "SenderDisplayName": "Carla",
                "OriginalArrivalTime": "2026-12-18T12:00:00Z",
                "Content": "Deploy antigo"
            }
        ]);

        let page = parse_osearch_messages(&response, "19:room@thread.v2", 0, 2);
        assert_eq!(page.hits.len(), 2);
        assert_eq!(page.hits[0].message_id, "1001");
        assert_eq!(page.hits[0].sender, "Ana");
        assert_eq!(page.hits[0].preview, "Deploy aprovado agora");
        assert_eq!(page.hits[1].message_id, "1003");
        assert_eq!(page.next_from, Some(2));
    }

    #[test]
    fn substrate_chat_messages_builds_clientthreadid_query_and_parses_results() {
        let body = substrate_chat_messages_body(
            "19:usera_userb@unq.gbl.spaces",
            "aws",
            0,
            20,
            ChatSearchFilters {
                has_attachment: true,
                mentions_me: true,
            },
            Some("aaaaaaaa-1111-2222-3333-444444444444"),
        );
        let kql = body["entityRequests"][0]["query"]["queryString"]
            .as_str()
            .expect("queryString");
        assert!(kql.contains("aws AND clientthreadid:19:usera_userb@unq.gbl.spaces"));
        assert!(kql.contains("hasattachment:true"));
        assert!(kql.contains("mentions:aaaaaaaa-1111-2222-3333-444444444444"));
        assert!(kql.contains("NOT (isClientSoftDeleted:TRUE)"));

        let response = serde_json::json!({
            "EntitySets": [{
                "EntityType": "Message",
                "ResultSets": [{
                    "Total": 2,
                    "MoreResultsAvailable": true,
                    "Results": [{
                        "Id": "opaque-1",
                        "HitHighlightedSummary": "ensaio pra migração da <c0>AWS</c0>?<ddd/>",
                        "Source": {
                            "ClientThreadId": "19:usera_userb@unq.gbl.spaces",
                            "ClientConversationId": "19:usera_userb@unq.gbl.spaces;messageid=1766067600123",
                            "DateTimeSent": "2026-12-18T14:20:00Z",
                            "Sender": { "EmailAddress": { "Name": "Ana Lima" } },
                            "Extensions": {
                                "SkypeSpaces_ConversationPost_Extension_FromSkypeInternalId": "8:orgid:bbbbbbbb-1111-2222-3333-444444444444"
                            }
                        }
                    }]
                }]
            }]
        });

        let page = parse_substrate_chat_messages(&response, "19:usera_userb@unq.gbl.spaces", 0);
        assert_eq!(page.total, Some(2));
        assert_eq!(page.next_from, Some(1));
        assert_eq!(page.hits.len(), 1);
        assert_eq!(page.hits[0].message_id, "1766067600123");
        assert_eq!(page.hits[0].sender, "Ana Lima");
        assert_eq!(
            page.hits[0].sender_id.as_deref(),
            Some("bbbbbbbb-1111-2222-3333-444444444444")
        );
        assert_eq!(page.hits[0].preview, "ensaio pra migração da AWS?…");
    }
}
