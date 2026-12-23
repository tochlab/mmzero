use super::*;

#[test]
fn status_choices_map_to_api_values_and_dnd_deadlines() {
    assert_eq!(StatusChoice::Online.api_status(), "online");
    assert_eq!(StatusChoice::Away.dnd_end_time(1_000), 0);
    assert_eq!(StatusChoice::Away.api_status(), "away");
    assert_eq!(StatusChoice::Dnd(None).api_status(), "dnd");
    assert_eq!(StatusChoice::Dnd(None).dnd_end_time(1_000), 0);
    assert_eq!(StatusChoice::Dnd(Some(30)).dnd_end_time(1_000), 2_800);
    assert_eq!(StatusChoice::Dnd(Some(480)).dnd_end_time(1_000), 29_800);
}

#[test]
fn duration_labels_cover_all_presets() {
    assert_eq!(duration_label(30), "30 minutes");
    assert_eq!(duration_label(60), "1 hour");
    assert_eq!(duration_label(120), "2 hours");
    assert_eq!(duration_label(240), "4 hours");
    assert_eq!(duration_label(480), "8 hours");
    assert_eq!(
        DND_DURATION_MINUTES.map(duration_label),
        ["30 minutes", "1 hour", "2 hours", "4 hours", "8 hours"]
    );
}
