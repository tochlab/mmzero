use super::*;

#[test]
fn favorite_ids_come_from_the_wrapped_categories_response() {
    let response = serde_json::json!({
        "order": ["favorites", "channels"],
        "categories": [
            { "id": "favorites", "type": "favorites", "channel_ids": ["c1", "c2"] },
            { "id": "channels", "type": "channels", "channel_ids": ["c3"] }
        ]
    });
    let ids = favorite_channel_ids_from_categories(&response);
    assert_eq!(ids, HashSet::from(["c1".to_owned(), "c2".to_owned()]));
}

#[test]
fn favorite_ids_come_from_a_bare_category_array() {
    let response = serde_json::json!([
        { "id": "favorites", "type": "favorites", "channel_ids": ["dm1"] },
        { "id": "direct_messages", "type": "direct_messages", "channel_ids": ["dm2"] }
    ]);
    let ids = favorite_channel_ids_from_categories(&response);
    assert_eq!(ids, HashSet::from(["dm1".to_owned()]));
}

#[test]
fn a_response_without_favorites_yields_nothing() {
    let response = serde_json::json!({ "categories": [] });
    assert!(favorite_channel_ids_from_categories(&response).is_empty());
}
