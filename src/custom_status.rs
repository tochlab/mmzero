use std::time::Duration;

use crate::display;
use crate::emoji;
use crate::mattermost::CustomStatus;
use crate::state::CustomEmojiState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomStatusEmoji {
    Image(String),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomStatusDisplay {
    pub emoji: Option<CustomStatusEmoji>,
    pub text: String,
    pub tooltip: String,
    pub expiry: Option<String>,
    pub remaining: Option<Duration>,
}

impl CustomStatusDisplay {
    pub fn new(custom: &CustomStatus, custom_emoji: &CustomEmojiState) -> Option<Self> {
        if !is_active(custom) {
            return None;
        }
        let text = custom.text.trim().to_owned();
        let emoji = resolve_emoji(custom, custom_emoji);
        if emoji.is_none() && text.is_empty() {
            return None;
        }
        let expiry = expiry_label(custom);
        let remaining = expiry_at(custom).and_then(|expires_at| {
            let remaining = expires_at.timestamp_millis() - chrono::Utc::now().timestamp_millis();
            (remaining > 0).then(|| Duration::from_millis(remaining as u64))
        });
        let tooltip = match &expiry {
            Some(expiry) if text.is_empty() => format!("Until {expiry}"),
            Some(expiry) => format!("{text}\nUntil {expiry}"),
            None => text.clone(),
        };
        Some(Self {
            emoji,
            text,
            tooltip,
            expiry,
            remaining,
        })
    }

    pub fn emoji_response(&self, ui: &mut egui::Ui, size: f32) -> Option<egui::Response> {
        let emoji = self.emoji.as_ref()?;
        Some(match emoji {
            CustomStatusEmoji::Image(uri) => ui.add(
                egui::Image::new(uri.clone())
                    .fit_to_exact_size(egui::vec2(size, size))
                    .sense(egui::Sense::hover()),
            ),
            CustomStatusEmoji::Text(text) => ui.add(
                egui::Label::new(egui::RichText::new(text).size(size))
                    .selectable(false)
                    .sense(egui::Sense::hover()),
            ),
        })
    }

    pub fn request_expiry_repaint(&self, ctx: &egui::Context) {
        if let Some(remaining) = self.remaining {
            ctx.request_repaint_after(remaining);
        }
    }
}

pub fn is_active(custom: &CustomStatus) -> bool {
    expiry_at(custom).is_none_or(|expires_at| expires_at > chrono::Utc::now())
}

pub fn expiry_at(custom: &CustomStatus) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let expires_at = custom.expires_at.trim();
    if expires_at.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(expires_at).ok()
}

pub fn expiry_label(custom: &CustomStatus) -> Option<String> {
    expiry_at(custom).map(|expires_at| display::format_full_local(expires_at.timestamp_millis()))
}

pub fn status_text(custom: &CustomStatus) -> String {
    let emoji = custom.emoji.trim();
    let emoji = if !emoji.is_empty()
        && emoji.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        }) {
        format!(":{emoji}:")
    } else {
        emoji.to_owned()
    };
    match (emoji.is_empty(), custom.text.trim().is_empty()) {
        (true, true) => String::new(),
        (true, false) => custom.text.trim().to_owned(),
        (false, true) => emoji,
        (false, false) => format!("{emoji} {}", custom.text.trim()),
    }
}

fn resolve_emoji(
    custom: &CustomStatus,
    custom_emoji: &CustomEmojiState,
) -> Option<CustomStatusEmoji> {
    let raw = custom.emoji.trim();
    if raw.is_empty() {
        return None;
    }
    let name = raw.trim_matches(':');
    let shortcode = !name.is_empty()
        && raw
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || ":_-".contains(character));
    if shortcode {
        if let Some(entry) = emoji::find_display(name) {
            return Some(CustomStatusEmoji::Image(format!(
                "{}{}",
                emoji::EMOJI_SCHEME,
                entry.id()
            )));
        }
        if let Some(custom) = custom_emoji.get(name) {
            return Some(CustomStatusEmoji::Image(format!(
                "{}{}",
                emoji::CUSTOM_EMOJI_SCHEME,
                custom.id.as_str()
            )));
        }
    }
    let text = if shortcode {
        format!(":{name}:")
    } else {
        raw.to_owned()
    };
    Some(CustomStatusEmoji::Text(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(emoji: &str, text: &str, expires_at: &str) -> CustomStatus {
        CustomStatus {
            emoji: emoji.to_owned(),
            text: text.to_owned(),
            expires_at: expires_at.to_owned(),
        }
    }

    #[test]
    fn status_text_combines_the_shortcode_and_text() {
        assert_eq!(
            status_text(&custom("palm_tree", "On holiday", "")),
            ":palm_tree: On holiday"
        );
        assert_eq!(
            status_text(&custom("🌴", "On holiday", "")),
            "🌴 On holiday"
        );
        assert_eq!(status_text(&custom("palm_tree", "", "")), ":palm_tree:");
        assert_eq!(status_text(&custom("", "Busy", "")), "Busy");
    }

    #[test]
    fn expired_statuses_are_inactive() {
        assert!(is_active(&custom("palm_tree", "On holiday", "")));
        assert!(!is_active(&custom(
            "palm_tree",
            "On holiday",
            "2000-01-01T00:00:00Z"
        )));
        assert!(is_active(&custom(
            "palm_tree",
            "On holiday",
            "2999-01-01T00:00:00Z"
        )));
    }

    #[test]
    fn display_resolves_known_emojis_and_keeps_raw_ones() {
        let emoji_state = CustomEmojiState::default();
        let known = CustomStatusDisplay::new(
            &custom("palm_tree", "On holiday", "2999-01-01T00:00:00Z"),
            &emoji_state,
        )
        .unwrap();
        assert!(matches!(
            known.emoji,
            Some(CustomStatusEmoji::Image(ref uri))
                if uri.starts_with(emoji::EMOJI_SCHEME)
        ));
        assert_eq!(known.text, "On holiday");
        assert!(known.expiry.is_some());
        assert!(known.tooltip.contains("On holiday"));
        assert!(!known.tooltip.contains("palm_tree"));
        assert!(!known.tooltip.contains(":palm_tree:"));
        assert!(known.tooltip.contains("Until "));
        assert!(known.remaining.is_some());

        let raw = CustomStatusDisplay::new(&custom("🌴", "On holiday", ""), &emoji_state).unwrap();
        assert_eq!(raw.emoji, Some(CustomStatusEmoji::Text("🌴".to_owned())));

        let unknown =
            CustomStatusDisplay::new(&custom("not_an_emoji", "", ""), &emoji_state).unwrap();
        assert_eq!(
            unknown.emoji,
            Some(CustomStatusEmoji::Text(":not_an_emoji:".to_owned()))
        );
    }

    #[test]
    fn expired_or_empty_statuses_have_no_display() {
        let emoji_state = CustomEmojiState::default();
        assert!(
            CustomStatusDisplay::new(
                &custom("palm_tree", "On holiday", "2000-01-01T00:00:00Z"),
                &emoji_state
            )
            .is_none()
        );
        assert!(CustomStatusDisplay::new(&custom("", "", ""), &emoji_state).is_none());
    }
}
