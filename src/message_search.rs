//! Conversation and global-search matching. Each field is normalized on its
//! own so a term cannot match across the boundary of two fields.
use super::{AppMessage, semibold};
use crate::appearance::{tone, ui_text, Tone};
use crate::graph::{ChatSearchFilters, GraphMessage, MessageSearchResult};
use crate::i18n::{Language, language, tr};
use iced::advanced::{
    self, Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
    widget::{self, Id, Operation, Tree, operation::{Focusable, focusable}, tree},
};
use iced::widget::{rich_text, row, text, text::Span, text::Wrapping};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, Vector};
use std::collections::HashSet;
use std::ops::Range;

/// Ensures the chat search input receives focus whenever `focus_nonce` advances
/// (e.g., Ctrl+F, clicking the header search icon, or Clear) even across
/// `Responsive` layouts or async task batches, and paints a crisp focus ring
/// matching the active theme.
pub(crate) fn search_input_focus<'a>(
    inner: impl Into<Element<'a, AppMessage>>,
    input_id: &'static str,
    focus_nonce: u64,
    select_all: bool,
    window_focused: bool,
) -> Element<'a, AppMessage> {
    Element::new(SearchInputFocus {
        inner: inner.into(),
        input_id,
        focus_nonce,
        select_all,
        window_focused,
    })
}

struct SearchInputFocus<'a, R: renderer::Renderer = iced::Renderer> {
    inner: Element<'a, AppMessage, Theme, R>,
    input_id: &'static str,
    focus_nonce: u64,
    select_all: bool,
    window_focused: bool,
}

#[derive(Default)]
struct SearchInputFocusState {
    applied_nonce: u64,
    focused: bool,
}

struct ProbeInputFocus {
    id: Id,
    focused: bool,
}

impl Operation for ProbeInputFocus {
    fn focusable(&mut self, id: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        if id == Some(&self.id) {
            self.focused |= state.is_focused();
        }
    }

    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        visit(self);
    }
}

impl<R: renderer::Renderer> Widget<AppMessage, Theme, R> for SearchInputFocus<'_, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SearchInputFocusState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SearchInputFocusState::default())
    }

    fn size(&self) -> Size<Length> {
        self.inner.as_widget().size()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.inner)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.inner));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        let node = self
            .inner
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let state = tree.state.downcast_mut::<SearchInputFocusState>();
        if self.focus_nonce > 0 && state.applied_nonce != self.focus_nonce {
            let id = Id::new(self.input_id);
            let mut op = focusable::focus::<()>(id.clone());
            self.inner.as_widget_mut().operate(
                &mut tree.children[0],
                Layout::new(&node),
                renderer,
                &mut op,
            );
            if self.select_all {
                let mut sel = widget::operation::text_input::select_all::<()>(id);
                self.inner.as_widget_mut().operate(
                    &mut tree.children[0],
                    Layout::new(&node),
                    renderer,
                    &mut sel,
                );
            }
            state.applied_nonce = self.focus_nonce;
            state.focused = true;
        }
        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &R,
        operation: &mut dyn Operation,
    ) {
        self.inner
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, AppMessage>,
        viewport: &Rectangle,
    ) {
        self.inner.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                | Event::Touch(iced::touch::Event::FingerPressed { .. })
                | Event::Keyboard(iced::keyboard::Event::KeyPressed { .. })
                | Event::Window(iced::window::Event::RedrawRequested(_))
        ) {
            let mut probe = ProbeInputFocus {
                id: Id::new(self.input_id),
                focused: false,
            };
            self.inner
                .as_widget_mut()
                .operate(&mut tree.children[0], layout, renderer, &mut probe);
            let state = tree.state.downcast_mut::<SearchInputFocusState>();
            if state.focused != probe.focused {
                state.focused = probe.focused;
                shell.request_redraw();
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut R,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.inner.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if self.window_focused && tree.state.downcast_ref::<SearchInputFocusState>().focused {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds(),
                    border: Border::default()
                        .rounded(6.0)
                        .width(1.5)
                        .color(tone(theme, Tone::Accent)),
                    ..Default::default()
                },
                Color::TRANSPARENT,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &R,
    ) -> mouse::Interaction {
        self.inner.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, AppMessage, Theme, R>> {
        self.inner.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

pub(crate) fn global_search_query_ready(query: &str, demo_mode: bool) -> bool {
    let len = query.trim().chars().count();
    !demo_mode && (2..=256).contains(&len)
}

pub(crate) fn global_people_result_is_current(
    result_epoch: u64,
    result_sequence: u64,
    result_query: &str,
    session_epoch: u64,
    current_sequence: u64,
    current_query: &str,
) -> bool {
    result_epoch == session_epoch
        && result_sequence == current_sequence
        && result_query == current_query.trim()
}

pub(crate) fn merge_global_message_results(
    current: &mut Vec<MessageSearchResult>,
    incoming: Vec<MessageSearchResult>,
) {
    let mut seen = current
        .iter()
        .map(|hit| (hit.chat_id.clone(), hit.message_id.clone()))
        .collect::<HashSet<_>>();
    for hit in incoming {
        if seen.insert((hit.chat_id.clone(), hit.message_id.clone())) {
            current.push(hit);
        }
    }
}

pub(crate) fn message_search_match_indices(messages: &[GraphMessage], query: &str) -> Vec<usize> {
    let terms = crate::message_body::search_terms(query);
    if terms.is_empty() {
        return Vec::new();
    }
    messages
        .iter()
        .enumerate()
        .filter_map(|(index, message)| message_matches_search(message, &terms).then_some(index))
        .collect()
}

pub(crate) fn message_matches_search(message: &GraphMessage, terms: &[String]) -> bool {
    if terms.is_empty() {
        return false;
    }

    let optional_field_len = |value: Option<&str>| value.map_or(0, str::len);
    let forwarded_capacity = message.forwarded.as_ref().map_or(0, |forwarded| {
        optional_field_len(forwarded.author.as_deref())
            .saturating_add(optional_field_len(forwarded.subject.as_deref()))
            .saturating_add(forwarded.content.len())
    });
    let quoted_capacity = optional_field_len(message.quoted_author.as_deref())
        .saturating_add(optional_field_len(message.quoted_body.as_deref()));
    let mut normalized = String::with_capacity(
        message
            .body
            .len()
            .saturating_add(message.author.len())
            .saturating_add(
                message
                    .files
                    .iter()
                    .map(|file| file.name.len())
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(forwarded_capacity)
            .saturating_add(quoted_capacity),
    );
    let mut fields = Vec::with_capacity(5 + message.files.len());
    append_normalized_search_field(&mut normalized, &mut fields, &message.body);
    append_normalized_search_field(&mut normalized, &mut fields, &message.author);
    for file in &message.files {
        append_normalized_search_field(&mut normalized, &mut fields, &file.name);
    }
    if let Some(forwarded) = &message.forwarded {
        if let Some(author) = &forwarded.author {
            append_normalized_search_field(&mut normalized, &mut fields, author);
        }
        if let Some(subject) = &forwarded.subject {
            append_normalized_search_field(&mut normalized, &mut fields, subject);
        }
        append_normalized_search_field(&mut normalized, &mut fields, &forwarded.content);
    }
    if let Some(quoted_author) = &message.quoted_author {
        append_normalized_search_field(&mut normalized, &mut fields, quoted_author);
    }
    if let Some(quoted_body) = &message.quoted_body {
        append_normalized_search_field(&mut normalized, &mut fields, quoted_body);
    }
    terms.iter().all(|term| {
        fields
            .iter()
            .any(|field| normalized[field.start..field.end].contains(term.as_str()))
    })
}

pub(crate) fn append_normalized_search_field(
    normalized: &mut String,
    fields: &mut Vec<Range<usize>>,
    value: &str,
) {
    let start = normalized.len();
    for character in value.chars() {
        normalized.extend(character.to_lowercase());
    }
    if normalized.len() > start {
        fields.push(start..normalized.len());
    }
}

pub(crate) fn newest_unloaded_search_match(
    messages: &[GraphMessage],
    loaded_ids: &HashSet<String>,
    query: &str,
) -> Option<String> {
    let terms = crate::message_body::search_terms(query);
    if terms.is_empty() {
        return None;
    }
    messages
        .iter()
        .filter(|message| {
            !message.id.is_empty()
                && !loaded_ids.contains(&message.id)
                && message_matches_search(message, &terms)
        })
        .max_by(|left, right| {
            left.timestamp
                .cmp(&right.timestamp)
                .then_with(|| left.id.cmp(&right.id))
        })
        .map(|message| message.id.clone())
}

pub(crate) fn message_search_selected_index(
    messages: &[GraphMessage],
    matches: &[usize],
    selected_message_id: Option<&str>,
    fallback: usize,
) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    selected_message_id
        .and_then(|selected_id| {
            matches.iter().position(|message_index| {
                messages
                    .get(*message_index)
                    .is_some_and(|message| message.id == selected_id)
            })
        })
        .or(Some(fallback.min(matches.len() - 1)))
}

pub(crate) fn search_highlight_spans(text: &str, query: &str) -> Vec<(String, bool)> {
    let needle: Vec<char> = query.trim().chars().collect();
    if needle.is_empty() {
        return vec![(text.to_owned(), false)];
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut parts = Vec::new();
    let mut index = 0;
    let mut plain_start = 0;
    while index < chars.len() {
        let hit = index + needle.len() <= chars.len()
            && chars[index..index + needle.len()]
                .iter()
                .zip(&needle)
                .all(|((_, letter), expected)| letter.to_lowercase().eq(expected.to_lowercase()));
        if hit {
            if index > plain_start {
                parts.push((text[chars[plain_start].0..chars[index].0].to_owned(), false));
            }
            let end = if index + needle.len() == chars.len() {
                text.len()
            } else {
                chars[index + needle.len()].0
            };
            parts.push((text[chars[index].0..end].to_owned(), true));
            index += needle.len();
            plain_start = index;
        } else {
            index += 1;
        }
    }
    if plain_start < chars.len() {
        parts.push((text[chars[plain_start].0..].to_owned(), false));
    }
    if parts.is_empty() {
        parts.push((String::new(), false));
    }
    parts
}

pub(crate) fn search_result_date(timestamp: &str) -> String {
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(timestamp) {
        return parsed.format("%d/%m").to_string();
    }
    let date = timestamp.split('T').next().unwrap_or(timestamp);
    let mut parts = date.split('-');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_), Some(month), Some(day)) if month.len() == 2 && day.len() == 2 => {
            format!("{day}/{month}")
        }
        _ => String::new(),
    }
}

pub(crate) fn highlighted_line<'a>(value: &str, query: &str, size: f32) -> Element<'a, AppMessage> {
    let mut line = row![].spacing(0);
    for (piece, hit) in search_highlight_spans(value, query) {
        if piece.is_empty() {
            continue;
        }
        let mut label = text(piece).size(size).style(ui_text(Tone::Text));
        if hit {
            label = label.font(semibold());
        }
        line = line.push(label);
    }
    line.into()
}

pub(crate) fn highlighted_snippet<'a>(
    value: &str,
    query: &str,
    size: f32,
) -> Element<'a, AppMessage> {
    let mut spans = Vec::new();
    for (piece, hit) in search_highlight_spans(value, query) {
        if piece.is_empty() {
            continue;
        }
        let mut span = Span::<()>::new(piece);
        if hit {
            span = span
                .background(Color::from_rgb8(0xf2, 0xb8, 0x30))
                .color(Color::from_rgb8(0x1a, 0x1a, 0x1a))
                .font(semibold());
        }
        spans.push(span);
    }
    if spans.is_empty() {
        spans.push(Span::new(String::new()));
    }
    rich_text(spans)
        .size(size)
        .line_height(1.35)
        .wrapping(Wrapping::WordOrGlyph)
        .style(ui_text(Tone::Text))
        .into()
}

pub(crate) fn month_group_label(timestamp: &str, today: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    let parsed_date = chrono::DateTime::parse_from_rfc3339(timestamp)
        .ok()
        .map(|dt| dt.with_timezone(&chrono::Local).date_naive())
        .or_else(|| {
            let date_part = timestamp.split('T').next().unwrap_or(timestamp);
            chrono::NaiveDate::parse_from_str(date_part, "%Y-%m-%d").ok()
        });
    let Some(date) = parsed_date else {
        return String::new();
    };
    if date.year() == today.year() && date.month() == today.month() {
        return tr("This month").to_owned();
    }
    let pt_months = [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    let en_months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let idx = (date.month().saturating_sub(1) as usize).min(11);
    match language() {
        Language::PortugueseBrazil => format!("{} de {}", pt_months[idx], date.year()),
        Language::English => format!("{} {}", en_months[idx], date.year()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChatSearchHit {
    pub message_id: String,
    pub author: String,
    pub sender_id: Option<String>,
    pub is_mine: bool,
    pub timestamp: String,
    pub timestamp_label: String,
    pub month_group: String,
    pub preview: String,
    pub loaded_index: Option<usize>,
}

fn compact_snippet(value: &str, max_chars: usize) -> String {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = normalized.chars();
    let snippet: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{snippet}…")
    } else {
        snippet
    }
}

fn local_message_preview(message: &GraphMessage) -> String {
    let body = compact_snippet(&message.body, 140);
    if !body.is_empty() {
        return body;
    }
    if let Some(file) = message.files.first() {
        return compact_snippet(&file.name, 140);
    }
    if let Some(forwarded) = &message.forwarded {
        let content = compact_snippet(&forwarded.content, 140);
        if !content.is_empty() {
            return content;
        }
    }
    String::new()
}

fn sender_is_self(
    sender_id: Option<&str>,
    sender_name: &str,
    own_user_id: &str,
    own_user_name: &str,
) -> bool {
    if let (Some(sid), Some(oid)) = (
        sender_id.and_then(crate::avatars::person_id),
        crate::avatars::person_id(own_user_id),
    ) && sid == oid
    {
        return true;
    }
    !own_user_name.trim().is_empty()
        && sender_name.trim().eq_ignore_ascii_case(own_user_name.trim())
}

pub(crate) fn collect_chat_search_hits(
    messages: &[GraphMessage],
    server_hits: &[MessageSearchResult],
    query: &str,
    filters: ChatSearchFilters,
    own_user_id: &str,
    own_user_name: &str,
) -> Vec<ChatSearchHit> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let today = chrono::Local::now().date_naive();
    let local_indices = message_search_match_indices(messages, trimmed);
    let mut results = Vec::with_capacity(local_indices.len() + server_hits.len());
    let mut seen = HashSet::new();
    for index in local_indices.into_iter().rev() {
        let Some(message) = messages.get(index) else {
            continue;
        };
        if message.id.is_empty() {
            continue;
        }
        if filters.has_attachment && message.files.is_empty() && message.images.is_empty() {
            continue;
        }
        if filters.mentions_me && !message.mentions_me {
            continue;
        }
        if !seen.insert(message.id.clone()) {
            continue;
        }
        let timestamp_label = if !message.timestamp.is_empty() {
            search_result_date(&message.timestamp)
        } else if !message.date.is_empty() {
            message.date.split('/').take(2).collect::<Vec<_>>().join("/")
        } else {
            message.time.clone()
        };
        let is_mine = message.is_mine
            || sender_is_self(
                message.author_id.as_deref(),
                &message.author,
                own_user_id,
                own_user_name,
            );
        let sender_id = if is_mine {
            crate::avatars::person_id(own_user_id).or_else(|| message.author_id.clone())
        } else {
            message.author_id.clone()
        };
        results.push(ChatSearchHit {
            message_id: message.id.clone(),
            author: if is_mine {
                tr("You").to_owned()
            } else {
                message.author.clone()
            },
            sender_id,
            is_mine,
            timestamp: message.timestamp.clone(),
            timestamp_label,
            month_group: month_group_label(&message.timestamp, today),
            preview: local_message_preview(message),
            loaded_index: Some(index),
        });
    }
    for hit in server_hits {
        if hit.message_id.is_empty() || !seen.insert(hit.message_id.clone()) {
            continue;
        }
        let loaded_index = messages.iter().position(|message| message.id == hit.message_id);
        let preview = if !hit.preview.trim().is_empty() {
            compact_snippet(&hit.preview, 140)
        } else if let Some(subject) = &hit.subject {
            compact_snippet(subject, 140)
        } else {
            String::new()
        };
        let is_mine = sender_is_self(
            hit.sender_id.as_deref(),
            &hit.sender,
            own_user_id,
            own_user_name,
        );
        let sender_id = if is_mine {
            crate::avatars::person_id(own_user_id).or_else(|| hit.sender_id.clone())
        } else {
            hit.sender_id.clone()
        };
        results.push(ChatSearchHit {
            message_id: hit.message_id.clone(),
            author: if is_mine {
                tr("You").to_owned()
            } else {
                hit.sender.clone()
            },
            sender_id,
            is_mine,
            timestamp: hit.timestamp.clone(),
            timestamp_label: search_result_date(&hit.timestamp),
            month_group: month_group_label(&hit.timestamp, today),
            preview,
            loaded_index,
        });
    }
    results.sort_by(|left, right| {
        right
            .timestamp
            .cmp(&left.timestamp)
            .then_with(|| right.message_id.cmp(&left.message_id))
    });
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_chat_search_hits_merges_local_newest_first_and_deduplicates_server_hits() {
        let messages = vec![
            GraphMessage {
                id: "m-1".into(),
                author: "Ana".into(),
                date: "20/12".into(),
                time: "09:10".into(),
                timestamp: "2026-12-20T09:10:00Z".into(),
                body: "Deploy agendado".into(),
                ..Default::default()
            },
            GraphMessage {
                id: "m-2".into(),
                author: "Bruno".into(),
                date: "21/12".into(),
                time: "14:00".into(),
                timestamp: "2026-12-21T14:00:00Z".into(),
                body: "Deploy concluído".into(),
                ..Default::default()
            },
        ];
        let server_hits = vec![
            MessageSearchResult {
                message_id: "m-2".into(),
                chat_id: "chat-1".into(),
                team_id: None,
                channel_id: None,
                sender: "Bruno".into(),
                sender_id: None,
                timestamp: "2026-12-21T14:00:00Z".into(),
                preview: "Deploy concluído".into(),
                subject: None,
            },
            MessageSearchResult {
                message_id: "m-old".into(),
                chat_id: "chat-1".into(),
                team_id: None,
                channel_id: None,
                sender: "Carla".into(),
                sender_id: Some("11111111-2222-3333-4444-555555555555".into()),
                timestamp: "2026-11-05T11:30:00Z".into(),
                preview: "Deploy antigo".into(),
                subject: None,
            },
        ];

        let hits = collect_chat_search_hits(
            &messages,
            &server_hits,
            "deploy",
            ChatSearchFilters::default(),
            "owner-id",
            "Owner Name",
        );
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].message_id, "m-2");
        assert_eq!(hits[0].loaded_index, Some(1));
        assert_eq!(hits[1].message_id, "m-1");
        assert_eq!(hits[1].loaded_index, Some(0));
        assert_eq!(hits[2].message_id, "m-old");
        assert_eq!(hits[2].loaded_index, None);
        assert_eq!(hits[2].timestamp_label, "05/11");
        assert!(!hits[2].month_group.is_empty());
    }
}
