use super::*;

fn ok(names: &[(&str, &str)]) -> Result<Vec<(String, Option<String>)>, ApiError> {
    Ok(names
        .iter()
        .map(|(id, name)| ((*id).to_owned(), Some((*name).to_owned())))
        .collect())
}

#[test]
fn resolved_names_are_served_from_cache() {
    let mut state = ReactorNamesState::default();
    state.mark_visible("u1");
    let (request_id, user_ids) = state.take_request(Instant::now()).unwrap();
    assert_eq!(user_ids, vec!["u1".to_owned()]);

    assert_eq!(state.status("u1"), ReactorNameStatus::Loading);

    assert!(state.complete_request(request_id, &ok(&[("u1", "Alice")]), Instant::now()));
    assert_eq!(state.status("u1"), ReactorNameStatus::Resolved("Alice"));
    assert_eq!(state.len(), 1);
}

#[test]
fn missing_users_are_marked_unavailable() {
    let mut state = ReactorNamesState::default();
    state.mark_visible("u1");
    state.mark_visible("u2");
    let (request_id, user_ids) = state.take_request(Instant::now()).unwrap();
    assert_eq!(user_ids.len(), 2);

    // The server only knows about u1; u2 is unavailable.
    assert!(state.complete_request(request_id, &ok(&[("u1", "Alice")]), Instant::now()));
    assert_eq!(state.status("u1"), ReactorNameStatus::Resolved("Alice"));
    assert_eq!(state.status("u2"), ReactorNameStatus::Unavailable);
}

#[test]
fn failures_keep_names_loading_and_retry_after_cooldown() {
    let mut state = ReactorNamesState::default();
    state.mark_visible("u1");
    let (request_id, _) = state.take_request(Instant::now()).unwrap();
    let error = ApiError::Decode("boom".to_owned());

    assert!(state.complete_request(request_id, &Err(error), Instant::now()));
    assert_eq!(state.status("u1"), ReactorNameStatus::Loading);

    // Still in cooldown until the retry cooldown elapses.
    state.mark_visible("u1");
    assert!(state.take_request(Instant::now()).is_none());
    let (request_id, user_ids) = state
        .take_request(Instant::now() + REACTOR_NAME_RETRY_COOLDOWN)
        .unwrap();
    assert_eq!(user_ids, vec!["u1".to_owned()]);
    assert!(state.complete_request(request_id, &ok(&[("u1", "Alice")]), Instant::now()));
    assert_eq!(state.status("u1"), ReactorNameStatus::Resolved("Alice"));
}

#[test]
fn visible_users_are_requested_once_and_not_duplicated() {
    let mut state = ReactorNamesState::default();
    state.mark_visible("u1");
    state.mark_visible("u1");
    state.mark_visible("");
    let (request_id, user_ids) = state.take_request(Instant::now()).unwrap();
    assert_eq!(user_ids, vec!["u1".to_owned()]);

    // A second request cannot start while the first is in flight.
    assert!(state.take_request(Instant::now()).is_none());
    state.complete_request(request_id, &ok(&[("u1", "Alice")]), Instant::now());
    // u1 is already resolved, so nothing new is requested.
    assert!(state.take_request(Instant::now()).is_none());
}

#[test]
fn stale_request_ids_are_ignored() {
    let mut state = ReactorNamesState::default();
    state.mark_visible("u1");
    let (request_id, _) = state.take_request(Instant::now()).unwrap();
    // A newer request supersedes the first.
    state.clear_pending();
    state.mark_visible("u1");
    let (new_request_id, _) = state.take_request(Instant::now()).unwrap();
    assert_ne!(request_id, new_request_id);

    assert!(!state.complete_request(request_id, &ok(&[("u1", "Stale")]), Instant::now()));
    assert_eq!(state.status("u1"), ReactorNameStatus::Loading);
    assert!(state.complete_request(new_request_id, &ok(&[("u1", "Fresh")]), Instant::now()));
    assert_eq!(state.status("u1"), ReactorNameStatus::Resolved("Fresh"));
}

#[test]
fn expired_entries_are_refetched() {
    let mut state = ReactorNamesState::default();
    state.mark_visible("u1");
    let (request_id, _) = state.take_request(Instant::now()).unwrap();
    state.complete_request(request_id, &ok(&[("u1", "Alice")]), Instant::now());

    let later = Instant::now() + REACTOR_NAME_TTL + Duration::from_secs(1);
    state.mark_visible("u1");
    let (request_id, user_ids) = state.take_request(later).unwrap();
    assert_eq!(user_ids, vec!["u1".to_owned()]);
    assert!(state.complete_request(request_id, &ok(&[("u1", "Alice")]), later));
    assert_eq!(state.status("u1"), ReactorNameStatus::Resolved("Alice"));
}
