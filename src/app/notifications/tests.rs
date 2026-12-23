use super::coalesced_body;

#[test]
fn coalesced_bodies_prefix_the_message_count() {
    assert_eq!(coalesced_body(1, "Alice: hi"), "Alice: hi");
    assert_eq!(coalesced_body(3, "Alice: hi"), "3 new messages\nAlice: hi");
}

#[cfg(target_os = "linux")]
#[test]
fn linux_notification_body_escapes_markup() {
    assert_eq!(
        super::backend::escape_body_markup("Alice: <a href=\"x\">click & win</a>"),
        "Alice: &lt;a href=\"x\"&gt;click &amp; win&lt;/a&gt;"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn linux_notification_hints_select_sound_or_suppression() {
    let with_sound = super::backend::notification_hints(true);
    assert!(matches!(
        with_sound.get("sound-name"),
        Some(zbus::zvariant::Value::Str(name)) if name.as_str() == "message-new-instant"
    ));
    assert!(!with_sound.contains_key("suppress-sound"));
    let muted = super::backend::notification_hints(false);
    assert!(matches!(
        muted.get("suppress-sound"),
        Some(zbus::zvariant::Value::Bool(true))
    ));
    assert!(!muted.contains_key("sound-name"));
}
