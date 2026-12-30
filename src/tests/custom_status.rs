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
    assert_eq!(status_text(&custom("+1", "", "")), ":+1:");
    assert_eq!(
        status_text(&custom("thumbsup::skin-tone-2", "", "")),
        ":thumbsup::skin-tone-2:"
    );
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

    let plus = CustomStatusDisplay::new(&custom("+1", "", ""), &emoji_state).unwrap();
    assert!(matches!(
        plus.emoji,
        Some(CustomStatusEmoji::Image(ref uri))
            if uri.starts_with(emoji::EMOJI_SCHEME)
    ));

    let raw = CustomStatusDisplay::new(&custom("🌴", "On holiday", ""), &emoji_state).unwrap();
    assert_eq!(raw.emoji, Some(CustomStatusEmoji::Text("🌴".to_owned())));

    let unknown = CustomStatusDisplay::new(&custom("not_an_emoji", "", ""), &emoji_state).unwrap();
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
