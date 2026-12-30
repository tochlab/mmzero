use super::*;

#[test]
fn custom_status_modal_is_sized_to_720px_and_clamps_only_on_small_screens() {
    let (width, height) = custom_status_modal_layout(egui::vec2(1280.0, 800.0));
    assert_eq!(width, 720.0);
    assert_eq!(height, 720.0);
    let (wide, tall) = custom_status_modal_layout(egui::vec2(1920.0, 1080.0));
    assert_eq!(wide, 720.0);
    assert_eq!(tall, 720.0);
    let (narrow, short) = custom_status_modal_layout(egui::vec2(600.0, 500.0));
    assert_eq!(narrow, 552.0);
    assert_eq!(short, 468.0);
    let (minimum, shortest) = custom_status_modal_layout(egui::vec2(320.0, 240.0));
    assert_eq!(minimum, 272.0);
    assert_eq!(shortest, 208.0);
}

#[test]
fn editing_an_expiring_status_keeps_its_existing_expiry() {
    let current = CustomStatus {
        emoji: "palm_tree".to_owned(),
        text: "On holiday".to_owned(),
        expires_at: "2999-01-01T00:00:00Z".to_owned(),
    };
    let modal = CustomStatusModal::new(Some(&current));
    assert_eq!(
        modal.expiry.expires_at().as_deref(),
        Some("2999-01-01T00:00:00Z")
    );
    assert_eq!(modal.expiry.label(), "Keep current expiry");
}

#[test]
fn expiry_presets_use_future_iso_timestamps_and_never_has_none() {
    assert_eq!(CustomStatusExpiry::Never.expires_at(), None);
    let expires_at = CustomStatusExpiry::Minutes(30).expires_at().unwrap();
    let parsed = expires_at.parse::<jiff::Timestamp>().unwrap();
    assert!(parsed > jiff::Timestamp::now());
    assert_eq!(CustomStatusExpiry::Minutes(60).label(), "1 hour");
    assert_eq!(CustomStatusExpiry::Minutes(480).label(), "8 hours");
}

#[test]
fn modal_prefills_active_status_and_does_not_overwrite_user_edits() {
    let current = CustomStatus {
        emoji: "palm_tree".to_owned(),
        text: "On holiday".to_owned(),
        expires_at: "2999-01-01T00:00:00Z".to_owned(),
    };
    let mut modal = CustomStatusModal::new(Some(&current));
    assert_eq!(modal.emoji, "palm_tree");
    assert_eq!(modal.text, "On holiday");

    let updated = CustomStatus {
        emoji: "house".to_owned(),
        text: "Working from home".to_owned(),
        expires_at: String::new(),
    };
    modal.sync_from_loaded(Some(&updated));
    assert_eq!(modal.emoji, "house");
    assert_eq!(modal.text, "Working from home");

    modal.edited = true;
    modal.sync_from_loaded(Some(&current));
    assert_eq!(modal.emoji, "house");
    assert_eq!(modal.text, "Working from home");
}
