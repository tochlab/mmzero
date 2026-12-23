use super::*;

fn emoji(name: &str, id: &str) -> CustomEmoji {
    CustomEmoji {
        id: id.into(),
        name: name.to_owned(),
    }
}

fn truncated_catalog() -> CustomEmojiState {
    let mut state = CustomEmojiState::default();
    let generation = state.begin_load().unwrap();
    let emojis = (0..CUSTOM_EMOJI_CATALOG_LIMIT)
        .map(|index| emoji(&format!("emoji_{index}"), &format!("id-{index}")))
        .collect();
    assert!(state.loaded(generation, emojis));
    state
}

#[test]
fn complete_catalog_does_not_queue_unknown_names() {
    let mut state = CustomEmojiState::default();
    let generation = state.begin_load().unwrap();
    assert!(state.loaded(generation, vec![emoji("alpha", "id-1")]));

    assert!(state.get_or_request("missing").is_none());
    assert!(state.take_lookup_requests().is_empty());
}

#[test]
fn truncated_catalog_queues_unknown_names_once() {
    let mut state = truncated_catalog();

    assert!(state.get_or_request("outside").is_none());
    assert!(state.get_or_request("outside").is_none());
    assert_eq!(state.take_lookup_requests(), ["outside"]);
    assert!(state.get_or_request("outside").is_none());
    assert!(state.take_lookup_requests().is_empty());
}

#[test]
fn successful_lookup_adds_the_emoji_and_clears_the_claim() {
    let mut state = truncated_catalog();
    assert!(state.get_or_request("outside").is_none());
    assert_eq!(state.take_lookup_requests(), ["outside"]);

    assert!(state.lookup_succeeded(emoji("outside", "id-outside")));

    assert_eq!(state.get("outside").unwrap().id, "id-outside");
    assert!(state.get_or_request("outside").is_some());
    assert!(state.take_lookup_requests().is_empty());
}

#[test]
fn failed_lookup_is_not_repeated() {
    let mut state = truncated_catalog();
    assert!(state.get_or_request("missing").is_none());
    assert_eq!(state.take_lookup_requests(), ["missing"]);

    state.lookup_failed("missing");

    assert!(state.get_or_request("missing").is_none());
    assert!(state.take_lookup_requests().is_empty());
}

#[test]
fn failed_bulk_load_allows_individual_lookups() {
    let mut state = CustomEmojiState::default();
    let generation = state.begin_load().unwrap();
    assert!(state.failed(generation));

    assert!(state.get_or_request("outside").is_none());
    assert_eq!(state.take_lookup_requests(), ["outside"]);
}

#[test]
fn pending_lookup_queue_is_bounded() {
    let mut state = truncated_catalog();
    for index in 0..MAX_PENDING_LOOKUPS + 5 {
        assert!(state.get_or_request(&format!("missing_{index}")).is_none());
    }

    assert_eq!(state.take_lookup_requests().len(), MAX_PENDING_LOOKUPS);
}
