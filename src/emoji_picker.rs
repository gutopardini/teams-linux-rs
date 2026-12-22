use crate::i18n::tr;
use crate::*;
use iced::widget::column;

fn category_icon(category: emoji::Category) -> Icon {
    match category {
        emoji::Category::Recent => Icon::EmojiClock,
        emoji::Category::Faces => Icon::EmojiFace,
        emoji::Category::Hands => Icon::EmojiHands,
        emoji::Category::People => Icon::EmojiPeople,
        emoji::Category::Animals => Icon::EmojiAnimals,
        emoji::Category::Food => Icon::EmojiFood,
        emoji::Category::Places => Icon::EmojiPlaces,
        emoji::Category::Objects => Icon::EmojiObjects,
        emoji::Category::Sports => Icon::EmojiSports,
        emoji::Category::Symbols => Icon::EmojiSymbols,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Emoji,
    Gifs,
    Stickers,
}

impl Tab {
    const ALL: [Self; 4] = [Self::All, Self::Emoji, Self::Gifs, Self::Stickers];

    fn label(self) -> &'static str {
        match self {
            Self::All => tr("All"),
            Self::Emoji => "Emoji",
            Self::Gifs => "GIFs",
            Self::Stickers => tr("Stickers"),
        }
    }

    fn unavailable(self) -> Option<&'static str> {
        match self {
            Self::All | Self::Emoji | Self::Gifs => None,
            Self::Stickers => Some(tr("The sticker catalog is currently unavailable.")),
        }
    }
}

pub fn view(state: &TeamsApp) -> Element<'_, AppMessage> {
    let mut tabs = row![].spacing(4);
    for tab in Tab::ALL {
        let active = state.emoji_tab == tab;
        tabs = tabs.push(
            button(
                column![
                    text(tab.label())
                        .size(17)
                        .font(if active { semibold() } else { typography::regular() })
                        .style(ui_text(if active { Tone::Text } else { Tone::Secondary })),
                    container(space::horizontal())
                        .width(Fill)
                        .max_width(72)
                        .height(3)
                        .style(ui_surface(if active { Tone::Accent } else { Tone::Transparent }, false, 1.0)),
                ]
                .spacing(8)
                .width(Fill)
                .align_x(Alignment::Center),
            )
            .width(Fill)
            .padding([8, 2])
            .on_press(AppMessage::EmojiTabSelected(tab))
            .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Text, 4.0)),
        );
    }
    let mut panel = column![column![tabs, crate::divider()].spacing(0)].spacing(12).height(Fill);
    if let Some(status) = state.emoji_tab.unavailable() {
        panel = panel.push(
            container(text(status).size(14).style(ui_text(Tone::Secondary)))
                .center_x(Fill)
                .center_y(Fill),
        );
    } else {
        let placeholder = if state.emoji_tab == Tab::Gifs {
            tr("Search GIFs")
        } else {
            tr("Find something fun")
        };
        let search = container(
            row![
                text_input(placeholder, &state.emoji_query)
                    .id("composer-emoji-search")
                    .size(15)
                    .padding([8, 10])
                    .on_input(AppMessage::EmojiSearchChanged)
                    .style(|theme, status| text_input::Style {
                        background: Color::TRANSPARENT.into(),
                        border: Border::default(),
                        ..ui_input(false)(theme, status)
                    })
                    .width(Fill),
                container(icon_tone(Icon::Search, Tone::Secondary, 16.0))
                    .padding(iced::Padding { right: 10.0, ..Default::default() }),
            ]
            .align_y(Alignment::Center),
        )
        .style(|theme| container::Style {
            background: Some(Background::Color(tone(theme, Tone::Canvas))),
            border: Border::default()
                .rounded(4.0)
                .width(1.0)
                .color(tone(theme, Tone::MenuBorder)),
            ..Default::default()
        });
        let searching = !state.emoji_query.trim().is_empty();
        if state.emoji_tab == Tab::Gifs {
            let categories = [
                ("Trending", ""),
                ("Reactions", "Reactions"),
                ("Greetings", "Greetings"),
                ("Perfect", "Perfect"),
                ("Welcome", "Welcome"),
                ("Congratulations", "Congratulations"),
                ("Thank you", "Thank you"),
                ("Excited", "Excited"),
            ];
            let active_query = state.emoji_query.trim();
            let mut chips = row![].spacing(6).align_y(Alignment::Center);
            for (label, term) in categories {
                let active = active_query.eq_ignore_ascii_case(term);
                let bg = if active { Tone::Selected } else { Tone::Canvas };
                let fg = if active { Tone::Accent } else { Tone::Text };
                chips = chips.push(
                    button(text(tr(label)).size(12).style(ui_text(fg)))
                        .padding([4, 9])
                        .on_press(AppMessage::EmojiSearchChanged(term.to_owned()))
                        .style(ui_button(bg, Tone::Hover, fg, 12.0)),
                );
            }
            let category_bar = scrollable(chips)
                .direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new().width(4).scroller_width(2),
                ))
                .style(ui_scroll);
            let heading = if searching {
                tr("Results")
            } else {
                tr("Trending GIFs")
            };
            let mut content = column![
                text(heading).size(15).style(ui_text(Tone::Text)),
                gif_grid(state, &state.gif_results, None),
            ]
            .spacing(10);
            content = content.push(
                text(tr("Powered by GIPHY"))
                    .size(11)
                    .style(ui_text(Tone::Muted)),
            );
            panel = panel.push(search).push(category_bar).push(
                scrollable(content)
                    .id("composer-emoji-grid")
                    .direction(scroll_axis())
                    .style(ui_scroll)
                    .height(Fill),
            );
        } else {
            let overview = state.emoji_tab == Tab::All;
            let category = if overview {
                emoji::Category::Recent
            } else {
                state.emoji_category
            };
            let mut entries =
                emoji::visible(category, &state.emoji_query, &state.preferences.recent_emojis);
            let heading = if searching {
                tr("Results")
            } else if overview {
                "Emoji"
            } else if category == emoji::Category::Recent
                && state.preferences.recent_emojis.is_empty()
            {
                "Emojis"
            } else {
                category.label()
            };
            let mut header = row![text(heading).size(16).style(ui_text(Tone::Text))]
                .align_y(Alignment::Center);
            if overview && !searching {
                entries.truncate(6);
                header = header.push(space::horizontal()).push(
                    button(text(tr("See all  ›")).size(15))
                        .padding([4, 8])
                        .on_press(AppMessage::EmojiTabSelected(Tab::Emoji))
                        .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Secondary, 4.0)),
                );
            }
            let mut content = column![header, emoji_grid(state, &entries)].spacing(12);
            if overview {
                let gif_header = row![
                    text("GIFs").size(16).style(ui_text(Tone::Text)),
                    space::horizontal(),
                    button(text(tr("See all  ›")).size(15))
                        .padding([4, 8])
                        .on_press(AppMessage::EmojiTabSelected(Tab::Gifs))
                        .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Secondary, 4.0)),
                ]
                .align_y(Alignment::Center);
                content = content.push(
                    column![
                        crate::divider(),
                        gif_header,
                        gif_grid(state, &state.gif_results, Some(6)),
                    ]
                    .spacing(10),
                );
                if !searching {
                    for (tab, status) in Tab::ALL
                        .into_iter()
                        .filter_map(|tab| tab.unavailable().map(|status| (tab, status)))
                    {
                        content = content.push(
                            column![
                                crate::divider(),
                                text(tab.label()).size(16).style(ui_text(Tone::Text)),
                                text(status).size(14).style(ui_text(Tone::Secondary)),
                            ]
                            .spacing(8),
                        );
                    }
                }
            }
            panel = panel.push(search).push(
                scrollable(content)
                    .id("composer-emoji-grid")
                    .direction(scroll_axis())
                    .style(ui_scroll)
                    .height(Fill),
            );
            if !overview {
                panel = panel.push(crate::divider()).push(category_row(category));
            }
        }
    }
    container(panel)
        .padding(12)
        .width(380)
        .height(460)
        .style(crate::message_popup_style)
        .into()
}

fn gif_grid<'a>(
    state: &'a TeamsApp,
    items: &'a [giphy::GifItem],
    limit: Option<usize>,
) -> Element<'a, AppMessage> {
    if state.gif_loading && items.is_empty() {
        return container(
            row![
                spinner(16.0),
                text(tr("Loading GIFs…"))
                    .size(13)
                    .style(ui_text(Tone::Secondary)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([12, 4])
        .into();
    }
    if let Some(err) = &state.gif_error
        && items.is_empty()
    {
        return text(err.as_str())
            .size(13)
            .style(ui_text(Tone::Secondary))
            .into();
    }
    let slice = match limit {
        Some(max) => &items[..items.len().min(max)],
        None => items,
    };
    if slice.is_empty() {
        return text(tr("No GIFs found."))
            .size(14)
            .style(ui_text(Tone::Secondary))
            .into();
    }
    let now = Instant::now();
    let mut grid = column![].spacing(6);
    for chunk in slice.chunks(3) {
        let mut line = row![].spacing(6);
        for gif in chunk {
            let tile: Element<'_, AppMessage> = if let Some(loaded) =
                state.gif_previews.get(&gif.preview_url)
            {
                container(
                    image(loaded.frame_at(now).clone())
                        .width(106)
                        .height(82)
                        .content_fit(iced::ContentFit::Cover),
                )
                .width(106)
                .height(82)
                .clip(true)
                .style(ui_surface(Tone::Canvas, false, 6.0))
                .into()
            } else {
                container(
                    text(if state.gif_previews.loading(&gif.preview_url) {
                        "…"
                    } else {
                        "GIF"
                    })
                    .size(12)
                    .style(ui_text(Tone::Muted)),
                )
                .width(106)
                .height(82)
                .center_x(106)
                .center_y(82)
                .style(ui_surface(Tone::Canvas, true, 6.0))
                .into()
            };
            line = line.push(hint(
                button(tile)
                    .padding(0)
                    .on_press(AppMessage::SelectComposerGif(gif.clone()))
                    .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Text, 6.0)),
                gif.title.clone(),
            ));
        }
        grid = grid.push(line);
    }
    grid.into()
}

fn emoji_grid(state: &TeamsApp, entries: &[&'static emoji::Entry]) -> Element<'static, AppMessage> {
    let mut grid = column![].spacing(4);
    for entries in entries.chunks(6) {
        let mut line = row![].spacing(8);
        for entry in entries {
            let value = state.preferences.skin_tone.apply(entry.value);
            line = line.push(hint(
                button(
                    text(value)
                        .size(30)
                        .font(typography::EMOJI)
                        .shaping(iced::widget::text::Shaping::Advanced),
                )
                .width(48)
                .height(48)
                .padding(4)
                .on_press(AppMessage::InsertComposerEmoji(entry.value.into()))
                .style(ui_button(Tone::Transparent, Tone::Hover, Tone::Text, 4.0)),
                entry.label(),
            ));
        }
        grid = grid.push(line);
    }
    if entries.is_empty() {
        grid = grid.push(
            text(tr("No emoji found."))
                .size(14)
                .style(ui_text(Tone::Secondary)),
        );
    }
    grid.into()
}

fn category_row(selected: emoji::Category) -> Element<'static, AppMessage> {
    let mut categories = row![].spacing(2).align_y(Alignment::Center);
    for category in emoji::Category::ALL {
        let active = selected == category;
        let tone = if active { Tone::Accent } else { Tone::Secondary };
        let background = if active { Tone::Selected } else { Tone::Transparent };
        categories = categories.push(hint(
            button(icon_tone(category_icon(category), tone, 20.0))
                .width(32)
                .height(36)
                .padding(6)
                .on_press(AppMessage::EmojiCategorySelected(category))
                .style(ui_button(background, Tone::Hover, Tone::Text, 4.0)),
            category.label(),
        ));
    }
    categories.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searching_and_choosing_an_emoji_preserve_the_captured_draft_range_and_history() {
        let mut state = TeamsApp::from_client_id(String::new());
        let _ = update(&mut state, AppMessage::DraftChanged("Olá mundo".into()));
        let key = state.draft_key().unwrap();
        state.draft_selection = Some((key, 4, 9));
        let history = state.chat_render_revision;
        let _ = update(&mut state, AppMessage::ToggleComposerEmoji);
        assert!(state.composer_emoji_open);
        assert_eq!(state.emoji_tab, Tab::All);
        let _ = update(&mut state, AppMessage::EmojiSearchChanged("programadora".into()));
        assert_eq!(state.emoji_query, "programadora");
        for tab in [Tab::Gifs, Tab::Stickers, Tab::Emoji] {
            let _ = update(&mut state, AppMessage::EmojiTabSelected(tab));
            assert_eq!(state.emoji_tab, tab);
            assert_eq!(state.emoji_query, "programadora");
        }
        let _ = update(&mut state, AppMessage::EmojiCategorySelected(emoji::Category::People));
        assert!(state.emoji_query.is_empty());
        let _ = update(&mut state, AppMessage::InsertComposerEmoji("👩‍💻".into()));
        assert_eq!(state.draft, "Olá 👩‍💻");
        assert_eq!(state.composer_content.text(), "Olá 👩‍💻");
        assert_eq!(state.preferences.recent_emojis, ["👩‍💻"]);
        assert!(!state.composer_emoji_open);
        assert!(!state.preferences_saving);
        assert_eq!(state.chat_render_revision, history);
        let _ = update(&mut state, AppMessage::ToggleComposerEmoji);
        assert_eq!(state.emoji_tab, Tab::All);
    }

    #[test]
    fn gif_picker_searches_stages_and_sends_giphy_message_in_demo_mode() {
        let mut state = TeamsApp::from_client_id(String::new());
        state.demo_mode = true;
        let _ = update(&mut state, AppMessage::ToggleComposerEmoji);
        let _ = update(&mut state, AppMessage::EmojiTabSelected(Tab::Gifs));
        assert!(!state.gif_results.is_empty());

        let _ = update(&mut state, AppMessage::EmojiSearchChanged("rocket".into()));
        assert_eq!(state.gif_results.len(), 1);
        let chosen = state.gif_results[0].clone();

        let _ = update(&mut state, AppMessage::SelectComposerGif(chosen.clone()));
        assert!(!state.composer_emoji_open);
        let key = state.draft_key().expect("active draft key");
        assert_eq!(state.gif_drafts.get(&key), Some(&chosen));

        let before = state.messages.len();
        let _ = update(&mut state, AppMessage::DraftChanged("Deploy!".into()));
        let _ = update(&mut state, AppMessage::SendMessage);
        assert!(state.gif_drafts.get(&key).is_none());
        assert_eq!(state.messages.len(), before + 1);
        let sent = state.messages.last().expect("sent gif message");
        assert_eq!(sent.body, "Deploy!");
        assert_eq!(sent.images.len(), 1);
        assert_eq!(sent.images[0].url, chosen.compose_url);
    }
}
