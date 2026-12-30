use super::*;

#[test]
fn visible_users_are_fetched_once_and_refreshed_after_the_ttl() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    presence.mark_visible("b");
    presence.mark_visible("a");
    presence.mark_visible("a");
    let (request_id, ids) = presence.take_request(now).unwrap();
    assert_eq!(ids, vec!["a".to_owned(), "b".to_owned()]);
    assert!(presence.take_request(now).is_none());
    let result = Ok(vec![
        ("a".to_owned(), PresenceStatus::Online),
        ("b".to_owned(), PresenceStatus::Dnd),
    ]);
    assert!(presence.complete_request(request_id, &result, now));
    assert_eq!(presence.status("a"), Some(PresenceStatus::Online));
    assert_eq!(presence.status("b"), Some(PresenceStatus::Dnd));

    presence.mark_visible("a");
    assert!(presence.take_request(now).is_none());
    presence.mark_visible("a");
    let (request_id, ids) = presence.take_request(now + PRESENCE_TTL).unwrap();
    assert_eq!(ids, vec!["a".to_owned()]);
    assert!(presence.complete_request(request_id, &Ok(Vec::new()), now + PRESENCE_TTL));
    assert_eq!(presence.status("a"), Some(PresenceStatus::Online));
}

#[test]
fn failed_request_waits_for_the_retry_cooldown() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    presence.mark_visible("a");
    let (request_id, _) = presence.take_request(now).unwrap();
    assert!(presence.complete_request(
        request_id,
        &Err(ApiError::Internal("failed".to_owned())),
        now
    ));
    assert_eq!(presence.status("a"), None);
    presence.mark_visible("a");
    assert!(
        presence
            .take_request(now + PRESENCE_RETRY_COOLDOWN / 2)
            .is_none()
    );
    presence.mark_visible("a");
    assert!(
        presence
            .take_request(now + PRESENCE_RETRY_COOLDOWN)
            .is_some()
    );
}

#[test]
fn stale_or_outdated_responses_are_ignored() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    presence.mark_visible("a");
    let (request_id, _) = presence.take_request(now).unwrap();
    presence.clear_pending();
    let result = Ok(vec![("a".to_owned(), PresenceStatus::Online)]);
    assert!(!presence.complete_request(request_id, &result, now));
    assert_eq!(presence.status("a"), None);
}

#[test]
fn reconnect_marks_cached_statuses_for_refresh_but_keeps_them_visible() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    presence.apply_status("a", PresenceStatus::Away, now);
    assert_eq!(presence.status("a"), Some(PresenceStatus::Away));
    presence.invalidate(now + Duration::from_millis(1));
    presence.mark_visible("a");
    assert!(
        presence
            .take_request(now + Duration::from_millis(2))
            .is_some()
    );
    assert_eq!(presence.status("a"), Some(PresenceStatus::Away));
}

#[test]
fn realtime_updates_are_not_overwritten_by_slower_batch_responses() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    presence.mark_visible("a");
    let (request_id, _) = presence.take_request(now).unwrap();
    presence.apply_status("a", PresenceStatus::Dnd, now + Duration::from_millis(1));
    assert!(presence.complete_request(
        request_id,
        &Ok(vec![("a".to_owned(), PresenceStatus::Online)]),
        now + Duration::from_millis(2)
    ));
    assert_eq!(presence.status("a"), Some(PresenceStatus::Dnd));
}

#[test]
fn invalidating_during_a_request_forces_another_refresh() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    presence.mark_visible("a");
    let (request_id, _) = presence.take_request(now).unwrap();
    presence.invalidate(now + Duration::from_millis(1));
    assert!(presence.complete_request(
        request_id,
        &Ok(vec![("a".to_owned(), PresenceStatus::Online)]),
        now + Duration::from_millis(2)
    ));
    presence.mark_visible("a");
    assert!(
        presence
            .take_request(now + Duration::from_millis(3))
            .is_some()
    );
}

#[test]
fn entries_are_bounded() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    for index in 0..MAX_PRESENCE_ENTRIES + 10 {
        presence.apply_status(&format!("u{index}"), PresenceStatus::Online, now);
    }
    assert_eq!(presence.len(), MAX_PRESENCE_ENTRIES);
    assert_eq!(presence.status("u0"), None);
    assert_eq!(
        presence.status(&format!("u{}", MAX_PRESENCE_ENTRIES + 9)),
        Some(PresenceStatus::Online)
    );
}

#[test]
fn visible_users_are_kept_while_a_request_is_in_flight() {
    let now = Instant::now();
    let mut presence = PresenceState::default();
    presence.mark_visible("a");
    let (request_id, _) = presence.take_request(now).unwrap();
    presence.mark_visible("b");
    assert!(presence.take_request(now).is_none());
    assert!(presence.complete_request(
        request_id,
        &Ok(vec![("a".to_owned(), PresenceStatus::Online)]),
        now
    ));
    let (_, ids) = presence.take_request(now).unwrap();
    assert_eq!(ids, vec!["b".to_owned()]);
}
