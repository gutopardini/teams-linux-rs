//! Inline recipient picker. Until a destination is chosen, typed text belongs
//! only to this pane and must never send or signal typing to the previous chat.
use crate::*;
use iced::widget::{column, operation};

pub const INPUT: &str = "new-message-recipient";
const RESULTS: &str = "recipient-suggestions";
const ROW: f32 = 62.0;

#[derive(Default)]
pub struct State {
    pub text: String,
    pub important: bool,
    pub own_job_title: Option<String>,
    pub suggestions: bool,
    pub highlight: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recipient {
    Me,
    Person(String),
    Chat(String),
    Channel(String),
}

fn busy(state: &TeamsApp) -> bool {
    state.creating_person_id.is_some() || state.creating_group_chat
}

pub fn open(state: &mut TeamsApp) -> Task<AppMessage> {
    if !state.shows_chat_conversation()
        || state.group_details_open
        || busy(state)
        || (state.session.is_none() && !state.demo_mode)
    {
        return Task::none();
    }
    if state.new_conversation_open {
        return update_inner(state, AppMessage::RecipientList(true));
    }
    state.search.clear();
    state.image_viewer = None;
    state.chat_actions_open = false;
    state.sidebar_menu_open = false;
    state.message_menu_for = None;
    state.message_search_open = false;
    state.composer_emoji_open = false;
    state.composer_menu = None;
    state.new_conversation_open = true;
    state.new_conversation_group_mode = false;
    state.selected_group_people.clear();
    state.group_title_draft.clear();
    state.new_message = State::default();
    state.chat_list_offset = 0.0;
    let suggest = update_inner(state, AppMessage::PeopleSearchChanged(String::new()));
    Task::batch([
        suggest,
        operation::focus(INPUT),
        operation::snap_to("chat-list", scrollable::RelativeOffset::START),
    ])
}

// Keep locally suggested rows in place as the directory fills in their details.
pub fn merge_people(state: &mut TeamsApp, people: Vec<PersonSearchResult>) {
    merge_people_ranked(state, people, false);
}

// Merge directory results while preserving keyboard highlight. When the remote
// source is M365 affinity-ranked (3S / SearchV2 / Graph /me/people), its order
// takes precedence and any remaining local matches stay appended at the end.
pub fn merge_people_ranked(
    state: &mut TeamsApp,
    people: Vec<PersonSearchResult>,
    remote_ranked: bool,
) {
    let selected = state
        .new_message
        .highlight
        .and_then(|i| recipients(state).get(i).cloned());
    let local = std::mem::take(&mut state.people_search_results);
    state.people_search_results = crate::merge_ranked_people(local, people, remote_ranked);
    if let Some(target) = selected {
        state.new_message.highlight = recipients(state).iter().position(|row| row == &target);
    }
}

fn recipients(state: &TeamsApp) -> Vec<Recipient> {
    let query = state.people_search_query.trim().to_lowercase();
    let mut rows = Vec::new();
    let direct = !state.new_conversation_group_mode;
    if direct && !query.is_empty() && self_chat_matches_query(state, &query) {
        rows.push(Recipient::Me);
    }
    rows.extend(
        state
            .people_search_results
            .iter()
            .map(|p| Recipient::Person(p.id.clone())),
    );
    if direct && query.is_empty() {
        rows.push(Recipient::Me);
    }
    if direct && !query.is_empty() {
        rows.extend(
            state
                .chats
                .iter()
                .filter(|chat| {
                    (chat.is_group || state.chat_person_id(chat).is_none())
                        && !state.is_self_chat(chat)
                        && chat_matches_filter(chat, ChatListFilter::Recent)
                        && chat_sidebar_ui::title_matches_query(&chat.title, &query)
                })
                .take(20)
                .map(|c| Recipient::Chat(c.id.clone())),
        );
        if state.selected_team.is_some() {
            rows.extend(
                state
                    .channels
                    .iter()
                    .filter(|channel| chat_sidebar_ui::title_matches_query(&channel.name, &query))
                    .take(20)
                    .map(|c| Recipient::Channel(c.id.clone())),
            );
        }
    }
    rows
}

pub fn scroll_to_selection(state: &TeamsApp) -> Task<AppMessage> {
    operation::scroll_to(
        RESULTS,
        scrollable::AbsoluteOffset {
            x: 0.0,
            y: state.new_message.highlight.unwrap_or_default().saturating_sub(1) as f32 * ROW,
        },
    )
}

pub fn navigate(state: &mut TeamsApp, delta: i32) -> Task<AppMessage> {
    if !state.new_conversation_open || busy(state) {
        return Task::none();
    }
    let count = recipients(state).len();
    state.new_message.suggestions = true;
    let next = state
        .new_message
        .highlight
        .map_or(0, |index| index.saturating_add_signed(delta as isize));
    state.new_message.highlight = Some(next.min(count.saturating_sub(1)));
    scroll_to_selection(state)
}

pub fn choose(state: &mut TeamsApp, target: Recipient) -> Task<AppMessage> {
    if !state.new_conversation_open || busy(state) || !recipients(state).contains(&target) {
        return Task::none();
    }
    match target {
        Recipient::Me => update_inner(state, AppMessage::OpenSelfChat),
        Recipient::Person(id) => {
            let Some(person) = state.people_search_results.iter().find(|p| p.id == id).cloned() else {
                return Task::none();
            };
            let action = if state.new_conversation_group_mode {
                AppMessage::ToggleGroupPerson(person)
            } else {
                AppMessage::CreateDirectChat(person)
            };
            update_inner(state, action)
        }
        Recipient::Chat(id) => open_chat(state, id),
        Recipient::Channel(id) => {
            let draft = std::mem::take(&mut state.new_message);
            let section = update_inner(state, AppMessage::SelectSection(Section::Teams));
            let channel = update_inner(state, AppMessage::SelectChannel(id));
            Task::batch([section, channel, focus_draft(state, draft)])
        }
    }
}

pub fn open_chat(state: &mut TeamsApp, id: String) -> Task<AppMessage> {
    let draft = std::mem::take(&mut state.new_message);
    state.conversation_surface = ConversationSurface::Chat;
    let select = update_inner(state, AppMessage::SelectConversation(id));
    Task::batch([
        select,
        chat_sidebar_ui::reveal_selected(state),
        focus_draft(state, draft),
    ])
}

fn focus_draft(state: &mut TeamsApp, draft: State) -> Task<AppMessage> {
    let text = draft.text;
    if draft.important { state.set_important(true); }
    state.composer_menu = None;
    let edit = if text.is_empty() {
        Task::none()
    } else {
        let merged = if state.draft.is_empty() {
            text
        } else {
            format!("{}\n{text}", state.draft)
        };
        let task = update_inner(state, AppMessage::DraftChanged(merged));
        state.composer_content = composer_decorations::Content::with_text(&state.draft);
        task
    };
    if state.composer_uses_editor() {
        use unicode_segmentation::UnicodeSegmentation;
        state.composer_content.move_to(message_body::editor_cursor_at(
            &state.draft,
            state.draft.graphemes(true).count(),
        ));
        Task::batch([edit, operation::focus(composer_frame::RICH_EDITOR)])
    } else {
        Task::batch([
            edit,
            operation::focus(composer_frame::TEXT_INPUT),
            operation::move_cursor_to_end(composer_frame::TEXT_INPUT),
        ])
    }
}

fn identity(email: &str, job: Option<&str>) -> String {
    let alias = email.split('@').next().unwrap_or_default().trim();
    let job = job.unwrap_or_default().trim();
    if alias.is_empty() {
        job.to_uppercase()
    } else {
        format!("({alias}) {job}").trim_end().to_uppercase()
    }
}

fn line(value: &str, query: &str, size: f32, color: Tone) -> Element<'static, AppMessage> {
    let spans = search_highlight_spans(value, query)
        .into_iter()
        .map(|(part, hit)| {
            text::Span::<()>::new(part).font(if hit { semibold() } else { typography::regular() })
        })
        .collect::<Vec<_>>();
    container(
        iced::widget::rich_text(spans)
            .width(Fill)
            .size(size)
            .wrapping(text::Wrapping::None)
            .style(ui_text(color)),
    )
    .width(Fill)
    .clip(true)
    .into()
}

fn suggestion(state: &TeamsApp, target: Recipient, active: bool) -> Element<'static, AppMessage> {
    let mut selected = false;
    let (avatar, name, detail) = match &target {
        Recipient::Me => (
            state.photo_avatar(&state.user_name, Some(&state.user_id), 40.0),
            graph::self_chat_title(&state.user_name),
            identity(&state.user_email, state.new_message.own_job_title.as_deref()),
        ),
        Recipient::Person(id) => {
            let person = state.people_search_results.iter().find(|p| &p.id == id).unwrap();
            selected =
                state.new_conversation_group_mode && state.selected_group_people.iter().any(|p| &p.id == id);
            (
                state.photo_avatar(&person.display_name, Some(id), 40.0),
                person.display_name.clone(),
                identity(&person.email, person.job_title.as_deref()),
            )
        }
        Recipient::Chat(id) => {
            let chat = state.chats.iter().find(|c| &c.id == id).unwrap();
            (
                state.chat_avatar(chat, 40.0),
                chat.title.clone(),
                chat.subtitle.clone(),
            )
        }
        Recipient::Channel(id) => {
            let channel = state.channels.iter().find(|c| &c.id == id).unwrap();
            (
                avatar(&channel.name, 40.0),
                channel.name.clone(),
                tr("Channel").to_owned(),
            )
        }
    };
    let query = &state.people_search_query;
    let mut details = column![line(&name, query, 17.0, Tone::Text)]
        .spacing(2)
        .width(Fill);
    if !detail.is_empty() {
        details = details.push(line(&detail, query, 14.0, Tone::Secondary));
    }
    let mut content = row![avatar, details].spacing(16).align_y(Alignment::Center);
    if selected {
        content = content.push(icon_tone(Icon::Check, Tone::Accent, 18.0));
    }
    button(container(content).center_y(Fill))
        .height(ROW)
        .width(Fill)
        .padding([4, 14])
        .on_press_maybe((!busy(state)).then_some(AppMessage::ChooseRecipient(target)))
        .style(move |theme, status| {
            let mut style = ui_button(
                if selected || active {
                    Tone::PickerSelected
                } else {
                    Tone::Transparent
                },
                Tone::Hover,
                Tone::Text,
                5.0,
            )(theme, status);
            if active {
                style.border = style.border.width(2).color(tone(theme, Tone::Text));
            }
            style
        })
        .into()
}

fn suggestions(state: &TeamsApp, rows: Vec<Recipient>, height: f32) -> Element<'static, AppMessage> {
    let mut list = column![].width(Fill);
    let empty = rows.is_empty();
    for (index, target) in rows.into_iter().enumerate() {
        let active = Some(index) == state.new_message.highlight;
        list = list.push(suggestion(state, target, active));
    }
    let status = if let Some(error) = &state.people_search_error {
        Some((error.as_str(), Tone::Danger))
    } else if state.creating_person_id.is_some() {
        Some((tr("Opening chat…"), Tone::Secondary))
    } else if empty && state.people_search_loading {
        Some((tr("Searching for people…"), Tone::Secondary))
    } else if empty {
        Some((tr("No people found."), Tone::Secondary))
    } else {
        None
    };
    let results = scrollable(list)
        .id(RESULTS)
        .direction(scroll_axis())
        .style(ui_scroll);
    let mut panel = column![].width(Fill);
    if let Some((label, tone)) = status {
        panel = panel.push(container(text(label.to_owned()).size(14).style(ui_text(tone))).padding([12, 14]));
    }
    panel = panel.push(results);
    container(panel)
        .max_height(height)
        .width(Fill)
        .padding(5)
        .style(message_popup_style)
        .into()
}

fn plain_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        border: Border::default(),
        ..ui_input(false)(theme, status)
    }
}

fn composer(state: &TeamsApp, compact: bool) -> Element<'_, AppMessage> {
    let input = text_input(tr("Type a message"), &state.new_message.text)
        .id(composer_frame::TEXT_INPUT)
        .on_input_maybe(
            (state.demo_mode || state.drafts_loaded)
                .then_some(AppMessage::NewMessageText as fn(String) -> AppMessage),
        )
        .on_submit(AppMessage::RecipientList(true))
        .style(plain_input)
        .size(u32::from(state.preferences.message_size))
        .padding([8, 8])
        .width(Fill);
    let input = mouse_area(input).on_release(AppMessage::RecipientList(false));
    let mut controls = row![input].spacing(2).align_y(Alignment::Center);
    if !compact {
        let tools = row![
            icon_tone(Icon::ComposeFormat, Tone::Muted, 24.0),
            icon_tone(Icon::ComposeEmoji, Tone::Muted, 24.0),
            icon_tone(Icon::ComposeAttach, Tone::Muted, 24.0),
            icon_tone(Icon::LoopComponent, Tone::Muted, 24.0)
        ]
        .spacing(14)
        .align_y(Alignment::Center);
        controls = controls.push(hint(
            button(tools)
                .padding(6)
                .on_press(AppMessage::RecipientList(true))
                .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Secondary, 4.0)),
            tr("Select a recipient"),
        ));
    }
    controls = controls.push(delivery::more(state)).push(composer_send_separator()).push(hint(
        button(icon_tone(Icon::ComposeSend, Tone::Secondary, 24.0))
            .padding(6)
            .on_press(AppMessage::RecipientList(true))
            .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Secondary, 4.0)),
        tr("Select a recipient"),
    ));
    let mut content = column![];
    if state.new_message.important { content = content.push(delivery::banner()); }
    let frame = composer_frame::view(
        container(content.push(controls))
            .width(Fill)
            .max_width(appearance::metrics::COMPOSER_WIDTH)
            .padding([8, 8]),
        state.window_focused,
        state.demo_mode,
        false,
    );
    container(frame)
        .center_x(Fill)
        .padding(if compact { [8, 12] } else { [22, 24] })
        .into()
}

pub fn view(state: &TeamsApp, size: iced::Size, compact: bool) -> Element<'_, AppMessage> {
    let group = state.new_conversation_group_mode;
    let rows = recipients(state);
    let show = state.new_message.suggestions || state.people_search_error.is_some() || busy(state);
    let submit = state
        .new_message
        .highlight
        .and_then(|index| rows.get(index))
        .cloned()
        .filter(|_| show)
        .map(AppMessage::ChooseRecipient)
        .unwrap_or(AppMessage::RecipientList(true));
    let input = text_input(
        tr("Enter a name, chat, channel, email or tag"),
        &state.people_search_query,
    )
    .id(INPUT)
    .on_input(AppMessage::PeopleSearchChanged)
    .on_submit(submit)
    .size(17)
    .padding([10, 2])
    .width(Fill)
    .style(plain_input);
    let mut to = row![].spacing(12).align_y(Alignment::Center);
    if compact {
        to = to.push(hint(
            button(icon_tone(Icon::Back, Tone::Secondary, 18.0))
                .on_press(AppMessage::CloseNewConversation)
                .padding(7)
                .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Text, 4.0)),
            tr("Back to chats"),
        ));
    }
    to = to
        .push(text(tr("To:")).size(17).style(ui_text(Tone::Text)))
        .push(mouse_area(input).on_release(AppMessage::RecipientList(true)))
        .push(hint(
            button(icon_tone(
                if group { Icon::Dismiss } else { Icon::ChevronDown },
                Tone::Secondary,
                18.0,
            ))
            .padding(8)
            .on_press_maybe((!busy(state)).then_some(AppMessage::SetNewConversationGroupMode(!group)))
            .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Secondary, 4.0)),
            if group { tr("Direct chat") } else { tr("New group") },
        ));
    let mut header = column![].width(Fill);
    if group {
        let can_create = state.selected_group_people.len() >= 2
            && !state.group_title_draft.trim().is_empty()
            && !busy(state);
        header = header.push(
            row![
                text_input(tr("Group name"), &state.group_title_draft)
                    .padding(8)
                    .size(15)
                    .style(ui_input(true))
                    .on_input(AppMessage::GroupTitleChanged),
                text(state.selected_group_people.len().to_string())
                    .size(15)
                    .style(ui_text(Tone::Secondary)),
                button(
                    text(if state.creating_group_chat {
                        tr("Creating group…")
                    } else {
                        tr("Create group")
                    })
                    .size(14)
                )
                .on_press_maybe(can_create.then_some(AppMessage::CreateGroupChat))
                .padding([8, 12])
                .style(ui_button(
                    Tone::Primary,
                    Tone::SelectedHover,
                    Tone::OnPrimary,
                    5.0
                ))
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }
    header = header.push(to);
    let height = appearance::metrics::CHAT_HEADER + if group { 42.0 } else { 0.0 };
    let header = container(header)
        .center_y(height)
        .width(Fill)
        .padding([0, if compact { 12 } else { 32 }])
        .style(ui_surface(Tone::Surface, false, 0.0));
    let art_size = ((size.height - height - 270.0) * 0.52).clamp(0.0, 240.0);
    let illustration = svg(svg::Handle::from_memory(
        include_bytes!("../assets/new-message.svg").as_slice(),
    ))
    .width(art_size)
    .height(art_size);
    let welcome = column![
        illustration,
        text(tr("You're starting a new conversation"))
            .size(19)
            .font(semibold())
            .style(ui_text(Tone::Text))
            .center(),
        text(tr("Type the first message below."))
            .size(17)
            .style(ui_text(Tone::Secondary))
            .center()
    ]
    .align_x(Alignment::Center)
    .spacing(if compact { 12 } else { 26 });
    let empty = container(welcome).padding(16).center_x(Fill).center_y(Fill);
    let base = column![
        mouse_area(empty).on_press(AppMessage::RecipientList(false)),
        composer(state, compact)
    ]
    .height(Fill);
    let mut body = stack![base].height(Fill).width(Fill);
    if show {
        let inset = if compact {
            12.0
        } else {
            (size.width * 0.07).min(80.0)
        };
        let popup = suggestions(state, rows, (size.height - height - 180.0).clamp(80.0, 272.0));
        body = body.push(container(opaque(popup)).padding([2.0, inset]).width(Fill));
    }
    let rule = container(space::horizontal()).height(1).style(ui_surface(
        if show { Tone::Accent } else { Tone::Border },
        false,
        0.0,
    ));
    container(column![header, rule, body])
        .height(Fill)
        .width(Fill)
        .style(ui_surface(Tone::Canvas, false, 0.0))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(state: &mut TeamsApp, action: AppMessage) {
        drop(update_inner(state, action));
    }

    #[test]
    fn recent_people_and_typed_text_are_isolated_from_the_previous_chat() {
        let mut state = TeamsApp::from_client_id(String::new());
        act(&mut state, AppMessage::DraftChanged("Previous".into()));
        state.drafts.insert("chat:chat-mariana".into(), "Saved".into());
        act(&mut state, AppMessage::OpenNewConversation);
        assert!(state.new_message.suggestions);
        assert_eq!(state.people_search_results.len(), 2);
        assert!(state.people_search_query.is_empty());
        assert!(!state.people_search_loading);
        act(&mut state, AppMessage::NewMessageText("New".into()));
        act(&mut state, AppMessage::SetImportant(true));
        act(&mut state, AppMessage::SendMessage);
        assert_eq!(state.draft, "Previous");
        assert!(!state.sending_message);
        assert!(state.new_message.suggestions);
        act(&mut state, AppMessage::PeopleSearchChanged("mariana".into()));
        let rows = recipients(&state);
        assert_eq!(rows.len(), 1);
        act(&mut state, AppMessage::ChooseRecipient(rows[0].clone()));
        assert_eq!(state.selected_chat.as_deref(), Some("chat-mariana"));
        assert!(!state.new_conversation_open);
        assert_eq!(state.draft, "Saved\nNew");
        assert_eq!(state.draft_importance(), ost::api::MessageImportance::High);
        assert!(!state.messages.is_empty());
        act(&mut state, AppMessage::SelectConversation("chat-ana".into()));
        assert_eq!(state.draft, "Previous");
    }

    #[test]
    fn choosing_yourself_reuses_notes_and_restores_cached_history() {
        let mut state = TeamsApp::from_client_id(String::new());
        state.demo_mode = false;
        state.session = Some(TeamsSession::test_fixture());
        state.user_id = "aaaaaaaa-1111-2222-3333-444444444444".into();
        state
            .chats
            .push(graph::self_chat_summary(&state.user_id, &state.user_name));
        state.selected_chat = Some(graph::SELF_CHAT_ID.into());
        state.chat_messages_loaded_for = state.selected_chat.clone();
        let saved = state.messages[0].id.clone();
        act(&mut state, AppMessage::SelectConversation("chat-ana".into()));
        act(&mut state, AppMessage::OpenNewConversation);
        act(&mut state, AppMessage::PeopleSearchChanged("alEx".into()));
        assert_eq!(recipients(&state).first(), Some(&Recipient::Me));
        assert!(state.people_search_loading);
        act(&mut state, AppMessage::ChooseRecipient(Recipient::Me));
        assert_eq!(state.selected_chat.as_deref(), Some(graph::SELF_CHAT_ID));
        assert_eq!(
            state
                .chats
                .iter()
                .filter(|chat| graph::is_self_chat_thread(&chat.id))
                .count(),
            1
        );
        assert_eq!(state.messages[0].id, saved);
        assert!(!state.new_conversation_open);
        assert!(!state.people_search_loading);
    }

    #[test]
    fn keyboard_navigation_and_directory_results_preserve_contact_identity() {
        let mut state = TeamsApp::from_client_id(String::new());
        act(&mut state, AppMessage::OpenNewConversation);
        act(&mut state, AppMessage::PeopleSearchChanged("ana".into()));
        act(&mut state, AppMessage::NavigateRecipient(1));
        let mut person = state.people_search_results[1].clone();
        person.job_title = Some("Engineer".into());
        merge_people(&mut state, vec![person.clone()]);
        assert_eq!(state.people_search_results.len(), 2);
        assert_eq!(state.people_search_results[1], person);
        assert_eq!(
            recipients(&state)[state.new_message.highlight.unwrap()],
            Recipient::Person(person.id.clone())
        );
        act(&mut state, AppMessage::SetNewConversationGroupMode(true));
        assert!(!recipients(&state).contains(&Recipient::Me));
        act(
            &mut state,
            AppMessage::ChooseRecipient(Recipient::Person(person.id.clone())),
        );
        assert_eq!(state.selected_group_people, vec![person]);
        assert!(state.new_conversation_open);
    }

    #[test]
    fn cancellation_keeps_the_draft_and_ignores_late_selections() {
        let mut state = TeamsApp::from_client_id(String::new());
        state.show_conversation_list = true;
        act(&mut state, AppMessage::DraftChanged("Untouched".into()));
        act(&mut state, AppMessage::OpenNewConversation);
        let target = recipients(&state)[1].clone();
        act(&mut state, AppMessage::PeopleSearchChanged("nonexistent".into()));
        assert!(recipients(&state).is_empty());
        act(&mut state, AppMessage::ChooseRecipient(target));
        assert!(state.new_conversation_open);
        act(&mut state, AppMessage::CloseNewConversation);
        act(&mut state, AppMessage::ChooseRecipient(Recipient::Me));
        assert!(state.show_conversation_list);
        assert_eq!(state.selected_chat.as_deref(), Some("chat-ana"));
        assert_eq!(state.draft, "Untouched");
    }

    #[test]
    fn group_and_channel_results_open_the_selected_history() {
        let mut state = TeamsApp::from_client_id(String::new());
        act(&mut state, AppMessage::OpenNewConversation);
        act(&mut state, AppMessage::PeopleSearchChanged("aurora".into()));
        act(
            &mut state,
            AppMessage::ChooseRecipient(Recipient::Chat("chat-projeto".into())),
        );
        assert_eq!(state.selected_chat.as_deref(), Some("chat-projeto"));
        act(&mut state, AppMessage::OpenNewConversation);
        let channel = state.channels[0].clone();
        act(&mut state, AppMessage::PeopleSearchChanged(channel.name));
        act(
            &mut state,
            AppMessage::ChooseRecipient(Recipient::Channel(channel.id.clone())),
        );
        assert_eq!(state.section, Section::Teams);
        assert_eq!(state.selected_channel, Some(channel.id));
        assert!(!state.new_conversation_open);
    }

    #[test]
    #[ignore = "requires a local wgpu adapter"]
    fn keyboard_selects_a_recipient_in_the_rendered_pane() {
        use iced::advanced::{Layout, Shell, layout, mouse, widget};
        use iced::keyboard::{
            Key, Location, Modifiers,
            key::{Named, NativeCode, Physical},
        };
        let renderer = chat_render_tests::headless_renderer();
        let mut state = TeamsApp::from_client_id(String::new());
        drop(update(&mut state, AppMessage::OpenNewConversation));
        let mut tree = widget::Tree::empty();
        let viewport = iced::Rectangle::with_size(iced::Size::new(1440.0, 920.0));
        for key in [
            Key::Character("a".into()),
            Key::Named(Named::ArrowDown),
            Key::Named(Named::Enter),
        ] {
            let mut pane = view_impl(&state);
            tree.diff(pane.as_widget());
            let node = pane.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(iced::Size::ZERO, viewport.size()),
            );
            let mut events = Vec::new();
            if matches!(key, Key::Character(_)) {
                pane.as_widget_mut().operate(
                    &mut tree,
                    Layout::new(&node),
                    &renderer,
                    &mut widget::operation::focusable::focus(widget::Id::new(INPUT)),
                );
            }
            let keypress = iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                modified_key: key.clone(),
                physical_key: Physical::Unidentified(NativeCode::Unidentified),
                location: Location::Standard,
                modifiers: Modifiers::empty(),
                text: if let Key::Character(c) = &key {
                    Some(c.clone())
                } else {
                    None
                },
                key,
                repeat: false,
            });
            pane.as_widget_mut().update(
                &mut tree,
                &keypress,
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut Shell::new(&mut events),
                &viewport,
            );
            drop(pane);
            for event in events {
                drop(update(&mut state, event));
            }
        }
        // "a" matches Alex (self) first, and Ana second.
        assert!(!state.new_conversation_open);
        assert_eq!(state.selected_chat.as_deref(), Some("chat-ana"));
        assert!(
            !state
                .chats
                .iter()
                .any(|chat| graph::is_self_chat_thread(&chat.id))
        );
    }
}
