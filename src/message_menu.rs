//! Actions for a single chat message. Submenus reuse the floating panel so they
//! also fit when the message is against the edge of a narrow conversation.
use crate::*;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::column;

pub const WIDTH: f32 = 240.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Main,
    Forward,
    Translation,
    More,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    Show(Page),
    Reply,
    Delete,
    TogglePin,
    CopyLink,
    MarkUnread,
    Outlook,
    OpenTeams,
    ForwardTo(String),
}

pub fn shortcut(event: &iced::Event) -> Option<Action> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modifiers,
        repeat: false,
        ..
    }) = event
    else {
        return None;
    };
    if !modifiers.is_empty() {
        return None;
    }
    match key.as_ref() {
        Key::Character("q") => Some(Action::Reply),
        Key::Character("f") => Some(Action::Show(Page::Forward)),
        Key::Character("p") => Some(Action::TogglePin),
        Key::Character("u") => Some(Action::MarkUnread),
        Key::Named(Named::Delete) => Some(Action::Delete),
        _ => None,
    }
}

pub fn vertical_separator() -> Element<'static, AppMessage> {
    container(container(space::vertical()).width(1).height(20).style(ui_surface(
        Tone::MenuBorder,
        false,
        0.0,
    )))
    .padding([0, 2])
    .into()
}

fn separator() -> Element<'static, AppMessage> {
    container(divider()).padding([4, 0]).into()
}

fn item(
    icon: Option<Icon>,
    label: impl Into<String>,
    shortcut: &'static str,
    action: Action,
) -> Element<'static, AppMessage> {
    let mut content = row![].spacing(6).align_y(Alignment::Center);
    if let Some(icon) = icon {
        content = content.push(icon_tone(icon, Tone::MenuText, 18.0));
    }
    content = content.push(text(label.into()).size(14).width(Fill));
    if !shortcut.is_empty() {
        content = content.push(text(shortcut).size(12).style(ui_text(Tone::Muted)));
    }
    if matches!(action, Action::Show(Page::Forward)) {
        content = content.push(vertical_separator());
    }
    if matches!(
        action,
        Action::Show(Page::Forward | Page::Translation | Page::More)
    ) {
        content = content.push(icon_tone(Icon::ChevronRight, Tone::MenuText, 16.0));
    }
    button(content)
        .width(Fill)
        .padding([8, 10])
        .on_press(AppMessage::MessageMenu(action))
        .style(ui_button(Tone::Transparent, Tone::Hover, Tone::MenuText, 4.0))
        .into()
}

pub fn panel(content: Element<'static, AppMessage>) -> Element<'static, AppMessage> {
    container(
        scrollable(content)
            .direction(scroll_axis())
            .height(iced::Length::Shrink)
            .style(ui_scroll),
    )
    .width(WIDTH)
    .padding(4)
    .style(icons::message_actions_style)
    .into()
}

fn destination(chat: &ChatSummary, source: &str) -> bool {
    chat.id != source
        && !chat.id.is_empty()
        && !chat.title.trim().is_empty()
        && chat.hidden != Some(true)
        && !graph::is_private_feed_thread(&chat.id)
}

pub fn view(state: &TeamsApp, message: &GraphMessage) -> Element<'static, AppMessage> {
    let id = &message.id;
    let mut actions = column![].width(Fill);
    if !state.shows_chat_conversation() || id.starts_with("local:") {
        if state.section == Section::Teams && !id.starts_with("local:") {
            actions = actions.push(message_menu_action(
                Icon::Reply,
                tr("Reply in thread"),
                Some(AppMessage::ReplyInChannelThread(id.clone())),
                Tone::Text,
            ));
        }
        return panel(
            actions
                .push(message_menu_action(
                    Icon::Copy,
                    tr("Copy message"),
                    Some(AppMessage::CopyMessage(id.clone())),
                    Tone::Text,
                ))
                .into(),
        );
    }
    if state.message_menu_page != Page::Main {
        actions = actions
            .push(item(
                Some(Icon::ChevronLeft),
                tr("Back"),
                "",
                Action::Show(Page::Main),
            ))
            .push(separator());
    }
    match state.message_menu_page {
        Page::Main => {
            actions = actions
                .push(item(
                    Some(Icon::QuoteReply),
                    tr("Reply with quote"),
                    "Q",
                    Action::Reply,
                ))
                .push(item(
                    Some(Icon::Forward),
                    tr("Forward message"),
                    "F",
                    Action::Show(Page::Forward),
                ))
                .push(item(Some(Icon::Link), tr("Copy link"), "", Action::CopyLink));
            if message_can_delete(message) && state.pending_message_mutation.is_none() {
                actions = actions.push(item(Some(Icon::Delete), tr("Delete"), "Del", Action::Delete));
            }
            let is_pinned = state.is_message_pinned_in_selected_chat(id);
            actions = actions
                .push(item(
                    Some(Icon::Pin),
                    if is_pinned {
                        tr("Unpin")
                    } else {
                        tr("Pin for everyone")
                    },
                    "P",
                    Action::TogglePin,
                ))
                .push(separator())
                .push(item(
                    Some(Icon::Unread),
                    tr("Mark as unread"),
                    "U",
                    Action::MarkUnread,
                ))
                .push(item(
                    Some(Icon::Mail),
                    tr("Share to Outlook"),
                    "",
                    Action::Outlook,
                ))
                .push(item(
                    Some(Icon::Translate),
                    tr("Translation"),
                    "",
                    Action::Show(Page::Translation),
                ))
                .push(separator())
                .push(item(None, tr("More actions"), "", Action::Show(Page::More)));
        }
        Page::More => {
            actions = actions
                .push(message_menu_action(
                    Icon::Copy,
                    tr("Copy message"),
                    Some(AppMessage::CopyMessage(id.clone())),
                    Tone::Text,
                ))
                .push(message_menu_action(
                    Icon::Reaction,
                    tr("React"),
                    Some(AppMessage::OpenReactionPicker(id.clone())),
                    Tone::Text,
                ));
            if !message.reactions.is_empty() {
                actions = actions.push(message_menu_action(
                    Icon::GroupMembers,
                    tr("Who reacted"),
                    Some(AppMessage::OpenReactionParticipants(id.clone())),
                    Tone::Text,
                ));
            }
            if message_can_edit(message) {
                actions = actions.push(message_menu_action(
                    Icon::Edit,
                    tr("Edit"),
                    state
                        .pending_message_mutation
                        .is_none()
                        .then(|| AppMessage::BeginMessageEdit(id.clone())),
                    Tone::Text,
                ));
            }
        }
        Page::Forward => {
            let source = state.selected_chat.as_deref().unwrap_or_default();
            let mut chats = state
                .chats
                .iter()
                .filter(|chat| destination(chat, source))
                .peekable();
            let prompt = if chats.peek().is_some() {
                tr("Choose a chat to review the draft before sending.")
            } else {
                tr("No other chats available.")
            };
            actions =
                actions.push(container(text(prompt).size(13).style(ui_text(Tone::Secondary))).padding(10));
            for chat in chats {
                actions = actions.push(item(
                    Some(Icon::Chat),
                    &chat.title,
                    "",
                    Action::ForwardTo(chat.id.clone()),
                ));
            }
        }
        Page::Translation => {
            let prompt = tr("To translate this message, open its menu in Teams on the web.");
            actions = actions
                .push(container(text(prompt).size(14).style(ui_text(Tone::MenuText))).padding(10))
                .push(item(
                    Some(Icon::External),
                    tr("Open in Teams on the web"),
                    "",
                    Action::OpenTeams,
                ));
        }
    }
    panel(actions.into())
}

fn message_link(chat: &str, id: &str) -> String {
    format!(
        "https://teams.microsoft.com/l/message/{}/{}?context=%7B%22contextType%22%3A%22chat%22%7D",
        urlencoding::encode(chat),
        urlencoding::encode(id)
    )
}

fn outlook_draft(link: &str) -> String {
    format!(
        "https://outlook.office.com/mail/deeplink/compose?body={}",
        urlencoding::encode(link)
    )
}

pub fn update(state: &mut TeamsApp, action: Action) -> Task<AppMessage> {
    let (Some(chat), Some(id)) = (state.selected_chat.clone(), state.message_menu_for.clone()) else {
        return Task::none();
    };
    if !state.shows_chat_conversation()
        || id.starts_with("local:")
        || id.is_empty()
        || state.reaction_picker_for.is_some()
        || state.reaction_participants_for.is_some()
        || state.delete_confirmation_for.is_some()
    {
        return Task::none();
    }
    let Some(message) = state
        .messages
        .iter()
        .find(|message| message.id == id && !message.is_deleted)
    else {
        return Task::none();
    };
    match action {
        Action::Show(page) if page == Page::Main || state.message_menu_page == Page::Main => {
            state.message_menu_page = page;
            Task::none()
        }
        Action::ForwardTo(target)
            if state.message_menu_page == Page::Forward
                && state
                    .chats
                    .iter()
                    .any(|c| c.id == target && destination(c, &chat)) =>
        {
            let body = message_body::clipboard_payload(message.rich.as_deref(), &message.body).text;
            let mut quote = format!("{} · {}", tr("Forwarded message"), message.author);
            if !body.trim().is_empty() {
                quote.push('\n');
                quote.push_str(&body);
            }
            if body.trim().is_empty()
                || !message.files.is_empty()
                || !message.images.is_empty()
                || message.forwarded.is_some()
            {
                quote.push('\n');
                quote.push_str(&message_link(&chat, &id));
            }
            state.section = Section::Chats;
            let open = update_inner(state, AppMessage::SelectConversation(target));
            let draft = if state.draft.is_empty() {
                quote
            } else {
                format!("{}\n\n{quote}", state.draft)
            };
            let edit = update_inner(state, AppMessage::DraftChanged(draft));
            state.composer_content = composer_decorations::Content::with_text(&state.draft);
            let end =
                unicode_segmentation::UnicodeSegmentation::graphemes(state.draft.as_str(), true).count();
            state
                .composer_content
                .move_to(message_body::editor_cursor_at(&state.draft, end));
            Task::batch([open, edit, state.restore_composer_selection((end, end))])
        }
        Action::OpenTeams if state.message_menu_page == Page::Translation => {
            drop(update_inner(state, AppMessage::CloseMessageMenu));
            update_inner(state, AppMessage::OpenMessageLink(message_link(&chat, &id)))
        }
        _ if state.message_menu_page != Page::Main => Task::none(),
        Action::Reply => update_inner(state, AppMessage::ReplyToMessage(id)),
        Action::Delete => update_inner(state, AppMessage::RequestMessageDelete(id)),
        Action::TogglePin => {
            let target_pinned = !state.is_message_pinned_in_selected_chat(&id);
            drop(update_inner(state, AppMessage::CloseMessageMenu));
            update_inner(state, AppMessage::SetMessagePinned(id, target_pinned))
        }
        Action::MarkUnread => {
            if let Some(summary) = state.chats.iter_mut().find(|summary| summary.id == chat) {
                summary.unread = Some(true);
                state.manual_unread.insert(chat, id);
                state.unread_state_revision = state.unread_state_revision.wrapping_add(1);
            }
            update_inner(state, AppMessage::CloseMessageMenu)
        }
        Action::CopyLink | Action::Outlook => {
            drop(update_inner(state, AppMessage::CloseMessageMenu));
            let link = message_link(&chat, &id);
            if action == Action::CopyLink {
                update_inner(state, AppMessage::CopyPlainText(link))
            } else {
                update_inner(state, AppMessage::OpenMessageLink(outlook_draft(&link)))
            }
        }
        _ => Task::none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_keep_chat_and_message_ids_in_separate_segments() {
        let link = message_link("19:demo@thread.v2", "42?#/abc");
        let url = url::Url::parse(&link).unwrap();
        assert_eq!(url.host_str(), Some("teams.microsoft.com"));
        assert_eq!(url.path(), "/l/message/19%3Ademo%40thread.v2/42%3F%23%2Fabc");
        assert_eq!(url.query_pairs().next().unwrap().1, r#"{"contextType":"chat"}"#);
        let outlook = url::Url::parse(&outlook_draft(&link)).unwrap();
        assert_eq!(outlook.host_str(), Some("outlook.office.com"));
        assert_eq!(outlook.query_pairs().next().unwrap().1, link);
    }

    #[test]
    fn forward_preserves_both_drafts_and_waits_for_send() {
        let mut state = TeamsApp::from_client_id(String::new());
        let origin = state.selected_chat.clone().unwrap();
        let target = "chat-projeto".to_owned();
        state.drafts.insert(format!("chat:{target}"), "existing".into());
        drop(update_inner(
            &mut state,
            AppMessage::DraftChanged("origin".into()),
        ));
        let message = state.messages.last().unwrap().clone();
        drop(update_inner(&mut state, AppMessage::OpenMessageMenu(message.id)));
        drop(update(&mut state, Action::Show(Page::Forward)));
        drop(update(&mut state, Action::ForwardTo("unknown".into())));
        assert_eq!(state.draft, "origin");
        drop(update(&mut state, Action::ForwardTo(target.clone())));
        assert_eq!(state.selected_chat, Some(target));
        assert!(state.draft.starts_with("existing\n\n"));
        assert!(state.draft.ends_with(&message.body));
        assert!(!state.sending_message);
        assert!(state.message_menu_for.is_none());
        drop(update_inner(&mut state, AppMessage::SelectConversation(origin)));
        assert_eq!(state.draft, "origin");
    }

    #[test]
    fn manual_unread_survives_late_receipts_until_reopening() {
        let mut state = TeamsApp::from_client_id(String::new());
        let chat = state.selected_chat.clone().unwrap();
        let id = state.messages[0].id.clone();
        drop(update_inner(&mut state, AppMessage::OpenMessageMenu(id.clone())));
        drop(update(&mut state, Action::MarkUnread));
        assert_eq!(state.manual_unread.get(&chat), Some(&id));
        record_successful_chat_read(&mut state, &chat, &id);
        drop(mark_chat_read_task(&mut state, &chat));
        assert_eq!(state.chats[0].unread, Some(true));
        drop(update_inner(
            &mut state,
            AppMessage::SelectConversation(chat.clone()),
        ));
        assert!(!state.manual_unread.contains_key(&chat));
        assert_eq!(state.chats[0].unread, Some(false));
    }

    #[test]
    fn delete_shortcut_respects_ownership_and_requires_confirmation() {
        let mut state = TeamsApp::from_client_id(String::new());
        for mine in [false, true] {
            let id = state
                .messages
                .iter()
                .find(|m| m.is_mine == mine)
                .unwrap()
                .id
                .clone();
            drop(update_inner(&mut state, AppMessage::OpenMessageMenu(id.clone())));
            drop(update(&mut state, Action::Delete));
            assert_eq!(state.delete_confirmation_for, mine.then_some(id));
            assert!(state.pending_message_mutation.is_none());
        }
    }
}
