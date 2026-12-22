//! Teams Giphy input-extension search and message payload helpers.
//!
//! Endpoint and HTML structure follow the official Teams desktop client
//! (`services-giphy` + `schema.skype.com/Giphy` compose extension):
//! `POST {middleTier}/beta/commands/com.microsoft.teamspace.inputextension.giphy/execute?version=1.0`
//! authenticated with the existing Middle-Tier AAD bearer token and Skype token.

use crate::auth::TeamsSession;
use crate::i18n::tr;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

pub const GIPHY_RESULT_LIMIT: &str = "27";
pub const MAX_GIF_HEIGHT: u32 = 250;
const DEFAULT_GIF_WIDTH: u32 = 240;
const DEFAULT_GIF_HEIGHT: u32 = 180;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GifItem {
    pub id: String,
    pub title: String,
    pub preview_url: String,
    pub compose_url: String,
    pub width: u32,
    pub height: u32,
}

pub fn giphy_endpoint(middle_tier_root: &str) -> String {
    format!(
        "{}/beta/commands/com.microsoft.teamspace.inputextension.giphy/execute?version=1.0",
        middle_tier_root.trim_end_matches('/')
    )
}

pub fn giphy_request_body(query: &str, locale: &str) -> Value {
    let locale = match locale.trim() {
        "" => "pt-br",
        "en" => "en-us",
        other => other,
    };
    json!([
        { "name": "query", "value": query.trim() },
        { "name": "rating", "value": "g" },
        { "name": "limit", "value": GIPHY_RESULT_LIMIT },
        { "name": "lang", "value": locale.to_ascii_lowercase() }
    ])
}

pub fn scale_gif_dimensions(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = if width > 0 && height > 0 {
        (width, height)
    } else {
        (DEFAULT_GIF_WIDTH, DEFAULT_GIF_HEIGHT)
    };
    if h > MAX_GIF_HEIGHT {
        let scaled_w = ((u64::from(w) * u64::from(MAX_GIF_HEIGHT)) / u64::from(h)).max(1) as u32;
        (scaled_w, MAX_GIF_HEIGHT)
    } else {
        (w, h)
    }
}

fn field_value<'a>(item: &'a Value, name: &str) -> Option<&'a str> {
    item.get("fieldValues")
        .and_then(Value::as_array)?
        .iter()
        .find(|entry| {
            entry
                .get("fieldName")
                .and_then(Value::as_str)
                .is_some_and(|field| field.eq_ignore_ascii_case(name))
        })
        .and_then(|entry| entry.get("fieldValue").and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn parse_dim(raw: Option<&str>) -> u32 {
    raw.and_then(|v| v.parse::<u32>().ok())
        .filter(|v| (1..=4096).contains(v))
        .unwrap_or(0)
}

fn normalize_giphy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let upgraded = if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    };
    crate::images::valid_media_url(&upgraded).then_some(upgraded)
}

fn extract_giphy_entries(value: &Value) -> Vec<&Value> {
    let top = value
        .get("result")
        .or_else(|| value.get("Result"))
        .unwrap_or(value);
    let Some(list) = top.as_array() else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in list {
        if let Some(nested) = item
            .get("result")
            .or_else(|| item.get("Result"))
            .and_then(Value::as_array)
        {
            entries.extend(nested.iter());
        } else {
            entries.push(item);
        }
    }
    entries
}

pub fn parse_giphy_response(value: &Value) -> Vec<GifItem> {
    let entries = extract_giphy_entries(value);
    if entries.is_empty() {
        return Vec::new();
    }
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for (index, item) in entries.into_iter().enumerate() {
        let compose = item
            .get("composeValue")
            .or_else(|| item.get("ComposeValue"))
            .and_then(Value::as_str)
            .and_then(normalize_giphy_url);
        let image = field_value(item, "image")
            .or_else(|| field_value(item, "url"))
            .and_then(normalize_giphy_url);
        let preview = field_value(item, "previewImage")
            .or_else(|| field_value(item, "preview"))
            .and_then(normalize_giphy_url);
        let Some(compose_url) = compose.or_else(|| image.clone()).or_else(|| preview.clone()) else {
            continue;
        };
        let preview_url = image
            .or(preview)
            .unwrap_or_else(|| compose_url.clone());
        if !seen.insert(compose_url.clone()) {
            continue;
        }
        let title = field_value(item, "title")
            .filter(|value| !value.is_empty())
            .unwrap_or("GIF")
            .to_owned();
        let (width, height) = scale_gif_dimensions(
            parse_dim(field_value(item, "width")),
            parse_dim(field_value(item, "height")),
        );
        items.push(GifItem {
            id: format!("gif-{index}"),
            title,
            preview_url,
            compose_url,
            width,
            height,
        });
    }
    items
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn giphy_message_html(gif: &GifItem, caption: &str) -> String {
    let (width, height) = scale_gif_dimensions(gif.width, gif.height);
    let title = if gif.title.trim().is_empty() {
        "GIF"
    } else {
        gif.title.trim()
    };
    let alt = escape_html(title);
    let url = escape_html(&gif.compose_url);
    let mut html = String::new();
    let caption = caption.trim();
    if !caption.is_empty() {
        html.push_str("<p>");
        html.push_str(&escape_html(caption).replace('\n', "<br/>"));
        html.push_str("</p>");
    }
    html.push_str(&format!(
        "<p><readonly aria-label=\"{alt}\" contenteditable=\"false\" itemtype=\"http://schema.skype.com/Giphy\" title=\"{alt}\"><img src=\"{url}\" width=\"{width}\" height=\"{height}\" style=\"margin-top:4px;max-width:100%;height:auto;\" alt=\"{alt}\" /></readonly></p>"
    ));
    html
}

pub fn demo_gifs(query: &str) -> Vec<GifItem> {
    let catalog = [
        (
            "demo-gif-party",
            "Party Celebration",
            "https://media0.giphy.com/media/demo01/200w.gif",
            "https://media0.giphy.com/media/demo01/giphy.gif",
            320,
            240,
        ),
        (
            "demo-gif-thumbs-up",
            "Thumbs Up Approved",
            "https://media1.giphy.com/media/demo02/200w.gif",
            "https://media1.giphy.com/media/demo02/giphy.gif",
            300,
            200,
        ),
        (
            "demo-gif-coding",
            "Coding Cat Fast",
            "https://media2.giphy.com/media/demo03/200w.gif",
            "https://media2.giphy.com/media/demo03/giphy.gif",
            320,
            180,
        ),
        (
            "demo-gif-coffee",
            "Morning Coffee",
            "https://media3.giphy.com/media/demo04/200w.gif",
            "https://media3.giphy.com/media/demo04/giphy.gif",
            280,
            210,
        ),
        (
            "demo-gif-ship-it",
            "Ship It Rocket",
            "https://media4.giphy.com/media/demo05/200w.gif",
            "https://media4.giphy.com/media/demo05/giphy.gif",
            320,
            240,
        ),
        (
            "demo-gif-high-five",
            "High Five Team",
            "https://media0.giphy.com/media/demo06/200w.gif",
            "https://media0.giphy.com/media/demo06/giphy.gif",
            300,
            225,
        ),
    ];
    let q = query.trim().to_lowercase();
    catalog
        .into_iter()
        .filter(|(_, title, _, _, _, _)| q.is_empty() || title.to_lowercase().contains(&q))
        .map(|(id, title, preview_url, compose_url, width, height)| GifItem {
            id: id.into(),
            title: title.into(),
            preview_url: preview_url.into(),
            compose_url: compose_url.into(),
            width,
            height,
        })
        .collect()
}

pub async fn search_gifs_cancellable(
    session: TeamsSession,
    query: &str,
    locale: &str,
    cancellation: tokio::sync::oneshot::Receiver<()>,
) -> Result<(TeamsSession, Vec<GifItem>), String> {
    let query = query.trim().to_owned();
    let locale = locale.to_owned();
    let request = async {
        let creds = session.calendar_credentials()?;
        let url = giphy_endpoint(&creds.root);
        let body = giphy_request_body(&query, &locale);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| tr("Could not load GIFs right now.").to_owned())?;
        let response = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", creds.aad))
            .header("X-Skypetoken", &creds.skype)
            .header("Content-Type", "application/json;charset=UTF-8")
            .header("Accept", "application/json")
            .header("x-ms-client-type", "desktop")
            .json(&body)
            .send()
            .await
            .map_err(|_| tr("Could not load GIFs right now.").to_owned())?;
        if response.status().as_u16() == 403 {
            return Err(tr("GIFs are disabled by your organization policy.").to_owned());
        }
        if !response.status().is_success() {
            return Err(tr("Could not load GIFs right now.").to_owned());
        }
        let value = response
            .json::<Value>()
            .await
            .map_err(|_| tr("Could not load GIFs right now.").to_owned())?;
        Ok(parse_giphy_response(&value))
    };
    let items = tokio::select! {
        biased;
        _ = cancellation => return Err(tr("Search canceled.").to_owned()),
        result = request => result?,
    };
    Ok((session, items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_teams_giphy_response_scales_dimensions_and_rejects_untrusted_hosts() {
        let payload = json!({
            "result": [
                {
                    "composeType": "Giphy",
                    "composeValue": "https://media2.giphy.com/media/abc123/giphy.gif",
                    "fieldValues": [
                        { "fieldName": "image", "fieldValue": "https://media2.giphy.com/media/abc123/200w.gif" },
                        { "fieldName": "title", "fieldValue": "Celebration" },
                        { "fieldName": "width", "fieldValue": "500" },
                        { "fieldName": "height", "fieldValue": "500" }
                    ]
                },
                {
                    "composeType": "Giphy",
                    "composeValue": "https://evil.example.com/payload.gif",
                    "fieldValues": [
                        { "fieldName": "image", "fieldValue": "https://evil.example.com/preview.gif" },
                        { "fieldName": "title", "fieldValue": "Untrusted" }
                    ]
                }
            ]
        });

        let items = parse_giphy_response(&payload);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Celebration");
        assert_eq!(
            items[0].preview_url,
            "https://media2.giphy.com/media/abc123/200w.gif"
        );
        assert_eq!(
            items[0].compose_url,
            "https://media2.giphy.com/media/abc123/giphy.gif"
        );
        assert_eq!((items[0].width, items[0].height), (250, 250));
    }

    #[test]
    fn giphy_message_html_matches_official_schema_and_parses_as_inline_image() {
        let gif = GifItem {
            id: "gif-0".into(),
            title: "Ship it <now>".into(),
            preview_url: "https://media0.giphy.com/media/xyz/200w.gif".into(),
            compose_url: "https://media0.giphy.com/media/xyz/giphy.gif".into(),
            width: 480,
            height: 360,
        };
        let html = giphy_message_html(&gif, "Deploy pronto!");
        assert!(html.contains("itemtype=\"http://schema.skype.com/Giphy\""));
        assert!(html.contains("src=\"https://media0.giphy.com/media/xyz/giphy.gif\""));
        assert!(html.contains("alt=\"Ship it &lt;now&gt;\""));
        assert!(html.contains("<p>Deploy pronto!</p>"));

        let parsed = crate::message_body::Document::from_html(&html).expect("valid gif html");
        let images = parsed.inline_images();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].url, "https://media0.giphy.com/media/xyz/giphy.gif");
        assert_eq!((images[0].width, images[0].height), (333, 250));
    }

    #[test]
    fn giphy_request_body_includes_expected_teams_fields() {
        let body = giphy_request_body("  coffee  ", "pt-BR");
        let list = body.as_array().expect("array payload");
        assert_eq!(list.len(), 4);
        assert_eq!(list[0]["name"], "query");
        assert_eq!(list[0]["value"], "coffee");
        assert_eq!(list[1]["name"], "rating");
        assert_eq!(list[2]["name"], "limit");
        assert_eq!(list[3]["name"], "lang");
        assert_eq!(list[3]["value"], "pt-br");
    }

    #[test]
    fn parses_nested_middle_tier_command_result_array_and_upgrades_http_giphy_urls() {
        let payload = json!({
            "result": [
                {
                    "result": [
                        {
                            "composeType": "Giphy",
                            "composeValue": "http://media0.giphy.com/media/nested1/giphy.gif?cid=test",
                            "fieldValues": [
                                { "fieldName": "image", "fieldValue": "https://media0.giphy.com/media/nested1/200w.gif?cid=test" },
                                { "fieldName": "title", "fieldValue": "Nested Party" },
                                { "fieldName": "width", "fieldValue": "400" },
                                { "fieldName": "height", "fieldValue": "200" }
                            ]
                        }
                    ]
                }
            ]
        });

        let items = parse_giphy_response(&payload);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Nested Party");
        assert_eq!(
            items[0].compose_url,
            "https://media0.giphy.com/media/nested1/giphy.gif?cid=test"
        );
        assert_eq!((items[0].width, items[0].height), (400, 200));
    }
}
