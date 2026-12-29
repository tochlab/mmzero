use super::*;

#[test]
fn presence_label_includes_manual_and_dnd_expiry() {
    let mut status = UserPresence {
        status: "dnd".to_owned(),
        manual: true,
        last_activity_at: 0,
        dnd_end_time: 1_700_000_000_000,
    };
    let label = presence_label(&status);
    assert!(label.contains("Do not disturb"));
    assert!(label.contains("set manually"));
    assert!(label.contains(" until "));

    status.manual = false;
    status.status = "online".to_owned();
    status.dnd_end_time = 0;
    assert_eq!(presence_label(&status), "Online");
}
