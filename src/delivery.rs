//! Delivery options belong to a single draft. The label is never part of its text.
use crate::composer_ui::Menu;
use crate::*;
use iced::widget::column;
use ost::api::MessageImportance;

impl TeamsApp {
    pub fn draft_importance(&self) -> MessageImportance {
        let important = if self.new_conversation_open {
            self.new_message.important
        } else {
            self.draft_key()
                .is_some_and(|key| self.important_drafts.contains(&key))
        };
        if important {
            MessageImportance::High
        } else {
            MessageImportance::Normal
        }
    }

    pub fn set_important(&mut self, important: bool) {
        if self.editing_message_id.is_some() && !self.new_conversation_open {
            self.editing_importance = if important {
                MessageImportance::High
            } else {
                MessageImportance::Normal
            };
        } else if self.new_conversation_open {
            self.new_message.important = important;
        } else if let Some(key) = self.draft_key() {
            let changed = if important {
                self.important_drafts.insert(key.clone())
            } else {
                self.important_drafts.remove(&key)
            };
            if changed {
                let revision = self.draft_versions.entry(key).or_default();
                *revision = revision.wrapping_add(1);
                self.mark_drafts_dirty();
            }
        }
    }

    pub fn delivery_fingerprint(&self, fingerprint: String) -> String {
        if self.draft_importance() == MessageImportance::High {
            format!("high\0{fingerprint}")
        } else {
            fingerprint
        }
    }

    pub fn focus_after_delivery(&self) -> Task<AppMessage> {
        iced::widget::operation::focus(
            if self.editing_message_id.is_some() && !self.new_conversation_open {
                "message-edit"
            } else if !self.new_conversation_open && self.composer_uses_editor() {
                composer_frame::RICH_EDITOR
            } else {
                composer_frame::TEXT_INPUT
            },
        )
    }
}

pub fn open_web(state: &mut TeamsApp) -> Task<AppMessage> {
    state.composer_menu = None;
    if state.new_conversation_open {
        return update_inner(state, AppMessage::RecipientList(true));
    }
    if state.demo_mode {
        return Task::none();
    }
    let url = if state.shows_chat_conversation() {
        state.selected_chat.as_ref().map(|id| {
            format!(
                "https://teams.microsoft.com/l/chat/{}/conversations",
                urlencoding::encode(id)
            )
        })
    } else {
        state
            .selected_channel
            .as_ref()
            .zip(state.selected_team.as_ref())
            .and_then(|(id, team)| {
                let channel = state.channels.iter().find(|channel| &channel.id == id)?;
                Some(format!(
                    "https://teams.microsoft.com/l/channel/{}/{}?groupId={}",
                    urlencoding::encode(id),
                    urlencoding::encode(&channel.name),
                    urlencoding::encode(team)
                ))
            })
    };
    url.map_or_else(Task::none, |link| {
        update_inner(state, AppMessage::OpenMessageLink(link))
    })
}

pub fn banner() -> Element<'static, AppMessage> {
    container(
        text(tr("IMPORTANT!"))
            .size(17)
            .font(semibold())
            .style(ui_text(Tone::ImportantDraft)),
    )
    .padding(iced::Padding {
        left: 12.0,
        top: 1.0,
        bottom: 8.0,
        right: 0.0,
    })
    .into()
}

fn choice(important: bool, selected: bool) -> Element<'static, AppMessage> {
    let (icon, color, title, detail) = if important {
        (
            Icon::Importance,
            Tone::Important,
            tr("Important"),
            tr("The message will be marked as important"),
        )
    } else {
        (
            Icon::Chat,
            Tone::Text,
            tr("Standard"),
            tr("The message will be sent as usual"),
        )
    };
    let mut line = row![
        icon_tone(icon, color, 23.0),
        column![text(title).size(16), text(detail).size(14)].width(Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if selected {
        line = line.push(icon_tone(Icon::Check, Tone::Text, 22.0));
    }
    button(line)
        .width(Fill)
        .padding([9, 15])
        .on_press(AppMessage::SetImportant(important))
        .style(ui_button(
            if selected {
                Tone::PickerSelected
            } else {
                Tone::Transparent
            },
            Tone::PickerSelected,
            Tone::Text,
            0.0,
        ))
        .into()
}

fn action(icon: Icon, color: Tone, label: &'static str, message: AppMessage) -> Element<'static, AppMessage> {
    button(
        row![icon_tone(icon, color, 23.0), text(label).size(17)]
            .spacing(14)
            .align_y(Alignment::Center),
    )
    .width(Fill)
    .padding([10, 10])
    .on_press(message)
    .style(ui_button(
        Tone::Transparent,
        Tone::PickerSelected,
        Tone::Text,
        4.0,
    ))
    .into()
}

pub fn loop_button() -> Element<'static, AppMessage> {
    hint(
        button(icon_tone(Icon::LoopComponent, Tone::Secondary, 24.0))
            .padding(6)
            .on_press(AppMessage::OpenComposerInTeams)
            .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Secondary, 6.0)),
        tr("Loop components in Teams on the web"),
    )
}

pub fn more(state: &TeamsApp) -> Element<'static, AppMessage> {
    let popup: Option<Element<'static, AppMessage>> = match state.composer_menu {
        Some(Menu::Actions) => Some(
            container(column![
                action(
                    Icon::Importance,
                    Tone::Accent,
                    tr("Set delivery options"),
                    AppMessage::ToggleComposerMenu(Menu::Delivery)
                ),
                hint(
                    action(
                        Icon::VideoClip,
                        Tone::Text,
                        tr("Record a video clip"),
                        AppMessage::OpenComposerInTeams
                    ),
                    tr("Open in Teams on the web")
                ),
            ])
            .padding([15, 10])
            .width(282)
            .style(icons::message_actions_style)
            .into(),
        ),
        Some(Menu::Delivery) => {
            let high = if state.editing_message_id.is_some() && !state.new_conversation_open {
                state.editing_importance == MessageImportance::High
            } else {
                state.draft_importance() == MessageImportance::High
            };
            Some(
                container(column![choice(false, !high), choice(true, high)])
                    .padding([10, 0])
                    .width(380)
                    .style(icons::message_actions_style)
                    .into(),
            )
        }
        _ => None,
    };
    let color = if popup.is_some() {
        Tone::Accent
    } else {
        Tone::Secondary
    };
    let plus = hint(
        button(icon_tone(Icon::ComposeAdd, color, 24.0))
            .padding(6)
            .on_press_maybe(
                ((state.demo_mode || state.drafts_loaded) && state.document_upload.is_none())
                    .then_some(AppMessage::ToggleComposerMenu(Menu::Actions)),
            )
            .style(ui_button(Tone::Transparent, Tone::Hover, color, 6.0)),
        tr("More compose options"),
    );
    composer_popover::view_above_right(plus, popup)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(state: &mut TeamsApp, message: AppMessage) {
        drop(update_inner(state, message));
    }

    #[test]
    fn delivery_menu_marks_one_message_and_resets_without_touching_text() {
        let mut state = TeamsApp::from_client_id(String::new());
        act(&mut state, AppMessage::DraftChanged("Olá!".into()));
        let normal = state.current_send_fingerprint();
        for menu in [Menu::Actions, Menu::Delivery] {
            act(&mut state, AppMessage::ToggleComposerMenu(menu));
            assert_eq!(state.composer_menu, Some(menu));
        }
        act(&mut state, AppMessage::SetImportant(true));
        assert_eq!(state.draft, "Olá!");
        assert!(state.composer_menu.is_none());
        assert_ne!(normal, state.current_send_fingerprint());
        act(&mut state, AppMessage::SetImportant(false));
        assert_eq!(normal, state.current_send_fingerprint());
        act(&mut state, AppMessage::SetImportant(true));
        act(&mut state, AppMessage::SendMessage);
        let message = state.messages.last().unwrap();
        assert_eq!(message.body, "Olá!");
        assert_eq!(message.importance, MessageImportance::High);
        assert_eq!(state.draft_importance(), MessageImportance::Normal);
        assert!(state.draft.is_empty());
    }

    #[test]
    fn failed_send_restores_only_an_untouched_draft() {
        let mut state = TeamsApp::from_client_id(String::new());
        act(&mut state, AppMessage::DraftChanged("Teste".into()));
        state.set_important(true);
        let fingerprint = state.current_send_fingerprint();
        let id = state.begin_send_with_fingerprint("Teste", &fingerprint);
        state.show_outgoing_now(&id, "Teste", None, None, None, None, None);
        assert_eq!(state.messages.last().unwrap().importance, MessageImportance::High);
        assert_eq!(state.draft_importance(), MessageImportance::Normal);
        state.restore_unedited_composer();
        assert_eq!(state.draft_importance(), MessageImportance::High);
        assert_eq!(state.draft, "Teste");
        assert_eq!(state.begin_send_with_fingerprint("Teste", &fingerprint), id);
        act(&mut state, AppMessage::DraftChanged("Outro".into()));
        state.restore_unedited_composer();
        assert_eq!(state.draft, "Outro");
        assert_eq!(state.draft_importance(), MessageImportance::Normal);
    }

    #[test]
    fn edit_only_importance_preserves_the_unsent_message() {
        let mut state = TeamsApp::from_client_id(String::new());
        state.messages = vec![GraphMessage {
            id: "fixture".into(),
            body: "Teste".into(),
            is_mine: true,
            ..Default::default()
        }];
        act(&mut state, AppMessage::DraftChanged("Rascunho".into()));
        for high in [true, false] {
            act(&mut state, AppMessage::BeginMessageEdit("fixture".into()));
            act(&mut state, AppMessage::SetImportant(high));
            act(&mut state, AppMessage::SaveMessageEdit("fixture".into()));
            assert_eq!(state.messages[0].importance == MessageImportance::High, high);
            assert_eq!(state.messages[0].body, "Teste");
            assert_eq!(state.draft, "Rascunho");
            assert_eq!(state.draft_importance(), MessageImportance::Normal);
        }
    }
}
