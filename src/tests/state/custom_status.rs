use super::*;

fn status(text: &str) -> Option<CustomStatus> {
    Some(CustomStatus {
        emoji: "palm_tree".to_owned(),
        text: text.to_owned(),
        expires_at: String::new(),
    })
}

#[test]
fn visible_users_are_fetched_once_and_refreshed_after_the_ttl() {
    let now = Instant::now();
    let mut state = CustomStatusState::default();
    state.mark_visible("b");
    state.mark_visible("a");
    let (request_id, ids) = state.take_request(now).unwrap();
    assert_eq!(ids, vec!["a".to_owned(), "b".to_owned()]);
    assert!(state.take_request(now).is_none());

    let result = Ok(vec![
        ("a".to_owned(), status("On holiday")),
        ("b".to_owned(), None),
    ]);
    assert!(state.complete_request(request_id, &result, now));
    assert_eq!(state.get("a").unwrap().text, "On holiday");
    assert!(state.get("b").is_none());

    state.mark_visible("a");
    assert!(state.take_request(now).is_none());
    state.mark_visible("a");
    let (request_id, ids) = state.take_request(now + CUSTOM_STATUS_TTL).unwrap();
    assert_eq!(ids, vec!["a".to_owned()]);
    assert!(state.complete_request(request_id, &Ok(Vec::new()), now + CUSTOM_STATUS_TTL));
    assert!(state.get("a").is_none());
}

#[test]
fn failed_request_waits_for_the_retry_cooldown() {
    let now = Instant::now();
    let mut state = CustomStatusState::default();
    state.mark_visible("a");
    let (request_id, _) = state.take_request(now).unwrap();
    let result: Result<Vec<(String, Option<CustomStatus>)>, ApiError> =
        Err(ApiError::Internal("failed".to_owned()));
    assert!(state.complete_request(request_id, &result, now));
    state.mark_visible("a");
    assert!(
        state
            .take_request(now + CUSTOM_STATUS_RETRY_COOLDOWN / 2)
            .is_none()
    );
    state.mark_visible("a");
    assert!(
        state
            .take_request(now + CUSTOM_STATUS_RETRY_COOLDOWN)
            .is_some()
    );
}

#[test]
fn realtime_updates_and_reconnect_invalidation_keep_the_last_known_status() {
    let now = Instant::now();
    let mut state = CustomStatusState::default();
    state.apply_status("a", status("First"), now);
    assert_eq!(state.get("a").unwrap().text, "First");
    state.apply_status("a", status("Second"), now);
    assert_eq!(state.get("a").unwrap().text, "Second");
    state.apply_status("a", None, now);
    assert!(state.get("a").is_none());

    state.apply_status("b", status("Holiday"), now);
    state.invalidate(now + Duration::from_millis(1));
    state.mark_visible("b");
    assert!(state.take_request(now + Duration::from_millis(2)).is_some());
    assert_eq!(state.get("b").unwrap().text, "Holiday");
}

#[test]
fn entries_are_bounded() {
    let now = Instant::now();
    let mut state = CustomStatusState::default();
    for index in 0..MAX_CUSTOM_STATUS_ENTRIES + 10 {
        state.apply_status(&format!("u{index}"), status("Busy"), now);
    }
    assert_eq!(state.len(), MAX_CUSTOM_STATUS_ENTRIES);
    assert!(state.get("u0").is_none());
    assert_eq!(
        state
            .get(&format!("u{}", MAX_CUSTOM_STATUS_ENTRIES + 9))
            .unwrap()
            .text,
        "Busy"
    );
}
