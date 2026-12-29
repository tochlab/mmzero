use super::*;

fn custom(text: &str) -> CustomStatus {
    CustomStatus {
        emoji: "palm_tree".to_owned(),
        text: text.to_owned(),
        expires_at: String::new(),
    }
}

#[test]
fn loading_own_status_applies_presence_dnd_deadline_and_custom_status() {
    let mut state = OwnStatusState::default();
    assert!(!state.is_dnd());
    state.apply_loaded(OwnStatus {
        presence: PresenceStatus::Dnd,
        dnd_end_time: 1_800_000_000,
        custom_status: Some(custom("Away from desk")),
    });
    assert!(state.is_dnd());
    assert_eq!(state.dnd_until(), Some(1_800_000_000));
    assert_eq!(state.custom_status.as_ref().unwrap().text, "Away from desk");
}

#[test]
fn non_dnd_statuses_clear_the_dnd_deadline() {
    let mut state = OwnStatusState::default();
    state.apply_presence(PresenceStatus::Dnd, 1_800_000_000);
    state.apply_presence(PresenceStatus::Away, 1_800_000_000);
    assert_eq!(state.dnd_until(), None);
    assert_eq!(state.dnd_end_time, 0);
    state.apply_presence(PresenceStatus::Dnd, 0);
    assert_eq!(state.dnd_until(), None);
    assert!(state.is_dnd());
}

#[test]
fn realtime_changes_update_presence_and_custom_status() {
    let mut state = OwnStatusState::default();
    state.apply_presence(PresenceStatus::Dnd, 1_800_000_000);
    state.apply_realtime_presence(PresenceStatus::Online);
    assert_eq!(state.presence, PresenceStatus::Online);
    assert_eq!(state.dnd_end_time, 0);
    state.apply_custom_status(Some(custom("Busy")));
    assert_eq!(state.custom_status.as_ref().unwrap().text, "Busy");
    state.apply_custom_status(None);
    assert!(state.custom_status.is_none());
}
