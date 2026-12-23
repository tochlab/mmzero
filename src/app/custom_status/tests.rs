use super::*;

#[test]
fn expiry_presets_use_future_iso_timestamps_and_never_has_none() {
    assert_eq!(CustomStatusExpiry::Never.expires_at(), None);
    let expires_at = CustomStatusExpiry::Minutes(30).expires_at().unwrap();
    let parsed = chrono::DateTime::parse_from_rfc3339(&expires_at).unwrap();
    assert!(parsed > chrono::Utc::now());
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
