//! Pinned chat message banner, popover menu, and multi-pin list.
use crate::*;
use iced::widget::{column, container, row, scrollable, text};

const MENU_WIDTH: f32 = 228.0;
const PANEL_MAX_HEIGHT: f32 = 260.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedPinnedMessage {
    pub id: String,
    pub author: String,
    pub preview: String,
    pub date_label: String,
    pub loaded: bool,
}

pub fn resolve_pinned_messages(state: &TeamsApp, chat_id: &str) -> Vec<ResolvedPinnedMessage> {
    let Some(chat) = state.chats.iter().find(|chat| chat.id == chat_id) else {
        return Vec::new();
    };
    if chat.pinned_message_ids.is_empty() {
        return Vec::new();
    }
    let now = chrono::Local::now().fixed_offset();
    let names = state.identity_names();
    let cached = state.pinned_messages_cache.get(chat_id);
    let active_messages = (state.selected_chat.as_deref() == Some(chat_id))
        .then_some(state.messages.as_slice())
        .unwrap_or(&[]);

    chat.pinned_message_ids
        .iter()
        .filter_map(|id| {
            let found = active_messages
                .iter()
                .find(|message| message.id == *id)
                .or_else(|| cached.and_then(|list| list.iter().find(|message| message.id == *id)));
            match found {
                Some(message) if message.is_deleted => None,
                Some(message) => {
                    let author = if message.is_mine {
                        let own = state.user_name.trim();
                        if own.is_empty() {
                            tr("You").to_owned()
                        } else {
                            own.to_owned()
                        }
                    } else {
                        sender_names::resolve(
                            &message.author,
                            message.author_id.as_deref(),
                            &names,
                        )
                    };
                    Some(ResolvedPinnedMessage {
                        id: message.id.clone(),
                        author,
                        preview: preview_text(message),
                        date_label: date_label(message, now),
                        loaded: true,
                    })
                }
                None => Some(ResolvedPinnedMessage {
                    id: id.clone(),
                    author: String::new(),
                    preview: if state.pinned_messages_loading_for.as_deref() == Some(chat_id) {
                        tr("Loading pinned message…").to_owned()
                    } else {
                        tr("Pinned message").to_owned()
                    },
                    date_label: String::new(),
                    loaded: false,
                }),
            }
        })
        .collect()
}

pub fn preview_text(message: &GraphMessage) -> String {
    let raw = message_body::clipboard_payload(message.rich.as_deref(), &message.body).text;
    let collapsed = collapse_whitespace(&raw);
    if !collapsed.is_empty() {
        return collapsed;
    }
    if let Some(file) = message.files.first() {
        let name = collapse_whitespace(&file.name);
        if !name.is_empty() {
            return name;
        }
        return tr("Attachment").to_owned();
    }
    if !message.images.is_empty() {
        return tr("Image").to_owned();
    }
    if let Some(forwarded) = &message.forwarded {
        let content = collapse_whitespace(&forwarded.content);
        if !content.is_empty() {
            return content;
        }
        return tr("Forwarded message").to_owned();
    }
    tr("Pinned message").to_owned()
}

fn collapse_whitespace(value: &str) -> String {
    value
        .replace(['\u{200b}', '\u{feff}'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn date_label(message: &GraphMessage, now: chrono::DateTime<chrono::FixedOffset>) -> String {
    if let Some(label) = chat_time::label(Some(&message.timestamp), now) {
        return label;
    }
    let time = message.time.trim();
    if !time.is_empty() {
        return time.to_owned();
    }
    message.date.trim().to_owned()
}

fn menu_action(
    icon: Icon,
    label: String,
    action: Option<AppMessage>,
) -> Element<'static, AppMessage> {
    button(
        row![
            icon_tone(icon, Tone::MenuText, 16.0),
            text(label).size(13).width(Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .padding([8, 10])
    .on_press_maybe(action)
    .style(ui_button(Tone::Transparent, Tone::Hover, Tone::MenuText, 4.0))
    .into()
}

pub fn banner_view(
    state: &TeamsApp,
    chat_id: &str,
    width: f32,
    compact: bool,
) -> Option<Element<'static, AppMessage>> {
    let items = resolve_pinned_messages(state, chat_id);
    let primary = items.first()?;
    let total = items.len();
    let busy = state.pending_pin_mutation.is_some();
    let horizontal_pad = if compact { 12.0 } else { 20.0 };

    // Estimate the space available for the single-line preview so it truncates cleanly with `…`.
    let author_budget = if primary.author.is_empty() {
        0.0
    } else {
        (primary.author.chars().count() as f32 * 7.6).min(if compact { 120.0 } else { 200.0 })
    };
    let date_budget = if primary.date_label.is_empty() {
        0.0
    } else {
        (primary.date_label.chars().count() as f32 * 7.5).max(40.0)
    };
    let badge_budget = if total > 1 { 42.0 } else { 0.0 };
    let chrome = horizontal_pad * 2.0 + 18.0 + 12.0 + author_budget + 12.0 + badge_budget + date_budget + 48.0;
    let preview_width = (width - chrome).max(60.0);

    let author_display = if primary.author.is_empty() {
        String::new()
    } else {
        header_title::fit_with_font(
            &primary.author,
            if compact { 120.0 } else { 200.0 },
            13.0,
            typography::regular(),
        )
    };
    let preview_display = header_title::fit_with_font(
        &primary.preview,
        preview_width,
        13.0,
        typography::semibold(),
    );

    let mut summary = row![icon_tone(Icon::Pin, Tone::Secondary, 16.0)]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Fill);
    if !author_display.is_empty() {
        summary = summary.push(
            text(author_display)
                .size(13)
                .style(ui_text(Tone::Secondary))
                .wrapping(iced::widget::text::Wrapping::None),
        );
    }
    summary = summary.push(
        text(preview_display)
            .size(13)
            .font(semibold())
            .style(ui_text(if primary.loaded { Tone::Text } else { Tone::Secondary }))
            .width(Fill)
            .wrapping(iced::widget::text::Wrapping::None),
    );
    if total > 1 {
        summary = summary.push(
            container(
                text(format!("+{}", total - 1))
                    .size(11)
                    .font(semibold())
                    .style(ui_text(Tone::Accent)),
            )
            .padding([2, 6])
            .style(ui_surface(Tone::Selected, false, 10.0)),
        );
    }
    if !primary.date_label.is_empty() {
        summary = summary.push(
            text(primary.date_label.clone())
                .size(12)
                .style(ui_text(Tone::Secondary))
                .wrapping(iced::widget::text::Wrapping::None),
        );
    }

    let jump_button = button(summary)
        .width(Fill)
        .padding([6, 8])
        .on_press(AppMessage::JumpToPinnedMessage(primary.id.clone()))
        .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Text, 6.0));

    let more_popup = state.pinned_banner_menu_open.then(|| {
        let mut menu = column![
            menu_action(
                Icon::Chat,
                tr("View in chat").to_owned(),
                Some(AppMessage::JumpToPinnedMessage(primary.id.clone())),
            ),
            menu_action(
                Icon::Pin,
                tr("Unpin").to_owned(),
                (!busy).then(|| AppMessage::SetMessagePinned(primary.id.clone(), false)),
            ),
        ]
        .width(Fill);
        if total > 1 {
            menu = menu
                .push(container(divider()).padding([4, 0]))
                .push(menu_action(
                    Icon::More,
                    i18n::format("See all pinned messages ({count})", &[("count", &total)]),
                    Some(AppMessage::TogglePinnedMessagesPanel),
                ));
        }
        container(menu)
            .width(MENU_WIDTH)
            .padding(4)
            .style(icons::message_popup_style)
            .into()
    });

    let more_trigger = hint(
        button(
            container(icon_tone(
                Icon::More,
                if state.pinned_banner_menu_open {
                    Tone::Accent
                } else {
                    Tone::Secondary
                },
                18.0,
            ))
            .width(Fill)
            .height(Fill)
            .center_x(Fill)
            .center_y(Fill),
        )
        .width(30)
        .height(30)
        .padding(0)
        .on_press(AppMessage::TogglePinnedBannerMenu)
        .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Text, 6.0)),
        tr("Pinned message options"),
    );

    let more_control = composer_popover::view_below_right_with_close(
        more_trigger,
        more_popup,
        AppMessage::ClosePinnedBannerMenu,
    );

    let bar = container(
        row![jump_button, more_control]
            .spacing(4)
            .align_y(Alignment::Center)
            .width(Fill),
    )
    .width(Fill)
    .padding(if compact { [3, 8] } else { [4, 16] })
    .style(ui_surface(Tone::Canvas, false, 0.0));

    let mut stack = column![bar, divider()].spacing(0).width(Fill);

    if state.pinned_messages_panel_open {
        let header_row = row![
            icon_tone(Icon::Pin, Tone::Secondary, 15.0),
            text(i18n::format(
                "Pinned messages ({count})",
                &[("count", &total)],
            ))
            .size(13)
            .font(semibold())
            .style(ui_text(Tone::Text))
            .width(Fill),
            hint(
                button(icon_tone(Icon::Dismiss, Tone::Secondary, 14.0))
                    .padding(6)
                    .on_press(AppMessage::TogglePinnedMessagesPanel)
                    .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Secondary, 4.0)),
                tr("Close"),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Fill);

        let mut list = column![].spacing(4).width(Fill);
        let row_preview_width = (width - horizontal_pad * 2.0 - 96.0).max(120.0);
        for item in &items {
            let mut meta = row![].spacing(8).align_y(Alignment::Center);
            if !item.author.is_empty() {
                meta = meta.push(
                    text(item.author.clone())
                        .size(12)
                        .font(semibold())
                        .style(ui_text(Tone::Secondary)),
                );
            }
            if !item.date_label.is_empty() {
                meta = meta.push(
                    text(item.date_label.clone())
                        .size(11)
                        .style(ui_text(Tone::Muted)),
                );
            }
            let preview_line = header_title::fit_with_font(
                &item.preview,
                row_preview_width,
                13.0,
                typography::regular(),
            );
            let jump = button(
                column![
                    meta,
                    text(preview_line)
                        .size(13)
                        .style(ui_text(Tone::Text))
                        .wrapping(iced::widget::text::Wrapping::None),
                ]
                .spacing(3)
                .width(Fill),
            )
            .width(Fill)
            .padding([6, 10])
            .on_press(AppMessage::JumpToPinnedMessage(item.id.clone()))
            .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Text, 6.0));

            let unpin = hint(
                button(text(tr("Unpin")).size(12))
                    .padding([6, 10])
                    .on_press_maybe(
                        (!busy).then(|| AppMessage::SetMessagePinned(item.id.clone(), false)),
                    )
                    .style(ui_button(
                        Tone::Transparent,
                        Tone::Hover,
                        Tone::Secondary,
                        6.0,
                    )),
                tr("Unpin this message for everyone"),
            );

            list = list.push(
                row![jump, unpin]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .width(Fill),
            );
        }

        let panel = container(
            column![
                header_row,
                scrollable(list)
                    .direction(scroll_axis())
                    .height(iced::Length::Shrink)
                    .style(ui_scroll),
            ]
            .spacing(6)
            .max_width(appearance::metrics::HISTORY_WIDTH),
        )
        .width(Fill)
        .max_height(PANEL_MAX_HEIGHT)
        .padding([10, if compact { 12 } else { 20 }])
        .style(ui_surface(Tone::Surface, false, 0.0));

        stack = stack.push(panel).push(divider());
    }

    Some(stack.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_text_collapses_whitespace_and_falls_back_to_attachments() {
        let text_msg = GraphMessage {
            id: "1".into(),
            body: "Hello,\n\nAna   and\tBruno!".into(),
            ..Default::default()
        };
        assert_eq!(preview_text(&text_msg), "Hello, Ana and Bruno!");

        let file_msg = GraphMessage {
            id: "2".into(),
            files: vec![ost::api::ChatFileRef {
                preview: None,
                attachment_id: Some("f1".into()),
                name: "relatorio-q4.pdf".into(),
                object_url: String::new(),
                share_url: None,
                file_type: Some("pdf".into()),
                sender: None,
                time: None,
            }],
            ..Default::default()
        };
        assert_eq!(preview_text(&file_msg), "relatorio-q4.pdf");

        let img_msg = GraphMessage {
            id: "3".into(),
            images: vec![crate::images::InlineImage {
                id: "i1".into(),
                url: "https://example.test/a.png".into(),
                width: 100,
                height: 100,
            }],
            ..Default::default()
        };
        assert_eq!(preview_text(&img_msg), tr("Image"));
    }

    #[test]
    fn demo_pin_unpin_jump_and_delete_keep_pinned_state_in_sync() {
        let mut state = TeamsApp::from_client_id(String::new());
        drop(update_inner(
            &mut state,
            AppMessage::SelectConversation("chat-projeto".into()),
        ));
        assert!(state.is_message_pinned_in_selected_chat("demo-chat-projeto-0"));
        let resolved = resolve_pinned_messages(&state, "chat-projeto");
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].id, "demo-chat-projeto-0");
        assert_eq!(resolved[0].author, "Bruno Lima");
        assert!(resolved[0].loaded);

        // Pin a second message via the message menu: newest pinned moves to front.
        drop(update_inner(
            &mut state,
            AppMessage::OpenMessageMenu("demo-chat-projeto-1".into()),
        ));
        drop(message_menu::update(
            &mut state,
            message_menu::Action::TogglePin,
        ));
        let resolved = resolve_pinned_messages(&state, "chat-projeto");
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].id, "demo-chat-projeto-1");
        assert_eq!(resolved[1].id, "demo-chat-projeto-0");

        // Clicking JumpToPinnedMessage closes banner menus and selects the target message.
        state.pinned_banner_menu_open = true;
        state.pinned_messages_panel_open = true;
        drop(update_inner(
            &mut state,
            AppMessage::JumpToPinnedMessage("demo-chat-projeto-0".into()),
        ));
        assert!(!state.pinned_banner_menu_open);
        assert!(!state.pinned_messages_panel_open);
        assert_eq!(
            state.selected_message.as_deref(),
            Some("demo-chat-projeto-0")
        );

        // Unpinning via the message menu removes the message.
        drop(update_inner(
            &mut state,
            AppMessage::OpenMessageMenu("demo-chat-projeto-1".into()),
        ));
        drop(message_menu::update(
            &mut state,
            message_menu::Action::TogglePin,
        ));
        assert!(!state.is_message_pinned_in_selected_chat("demo-chat-projeto-1"));
        assert!(state.is_message_pinned_in_selected_chat("demo-chat-projeto-0"));

        // Pinning own message and deleting it automatically removes it from pinned items.
        drop(update_inner(
            &mut state,
            AppMessage::SetMessagePinned("demo-chat-projeto-2".into(), true),
        ));
        assert!(state.is_message_pinned_in_selected_chat("demo-chat-projeto-2"));
        drop(update_inner(
            &mut state,
            AppMessage::RequestMessageDelete("demo-chat-projeto-2".into()),
        ));
        drop(update_inner(
            &mut state,
            AppMessage::ConfirmMessageDelete("demo-chat-projeto-2".into()),
        ));
        assert!(!state.is_message_pinned_in_selected_chat("demo-chat-projeto-2"));
    }

    #[test]
    fn resolve_pinned_messages_falls_back_to_cache_and_skips_deleted() {
        let mut state = TeamsApp::from_client_id(String::new());
        drop(update_inner(
            &mut state,
            AppMessage::SelectConversation("chat-projeto".into()),
        ));
        if let Some(chat) = state.chats.iter_mut().find(|c| c.id == "chat-projeto") {
            chat.pinned_message_ids = vec!["older-pin".into(), "deleted-pin".into()];
        }
        state.pinned_messages_cache.insert(
            "chat-projeto".into(),
            vec![
                GraphMessage {
                    id: "older-pin".into(),
                    author: "Bruno Lima".into(),
                    body: "Sprint summary for Project Aurora".into(),
                    timestamp: "2026-10-23T15:00:00Z".into(),
                    ..Default::default()
                },
                GraphMessage {
                    id: "deleted-pin".into(),
                    is_deleted: true,
                    ..Default::default()
                },
            ],
        );
        let resolved = resolve_pinned_messages(&state, "chat-projeto");
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].id, "older-pin");
        assert_eq!(resolved[0].author, "Bruno Lima");
        assert_eq!(resolved[0].preview, "Sprint summary for Project Aurora");
        assert!(resolved[0].loaded);
    }

    #[test]
    fn date_label_uses_day_month_for_older_dates_and_clock_for_today() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-28T15:00:00-03:00").unwrap();
        let older = GraphMessage {
            timestamp: "2026-10-23T14:20:00Z".into(),
            time: "11:20".into(),
            ..Default::default()
        };
        assert_eq!(date_label(&older, now), "23/10");
        let today = GraphMessage {
            timestamp: "2026-10-28T17:45:00Z".into(),
            time: "14:45".into(),
            ..Default::default()
        };
        assert_eq!(date_label(&today, now), "14:45");
    }
}
