use super::*;

fn user(username: &str, display_name: &str, first_name: &str) -> crate::mattermost::MentionUser {
    crate::mattermost::MentionUser {
        id: username.to_owned(),
        username: username.to_owned(),
        display_name: display_name.to_owned(),
        first_name: first_name.to_owned(),
        last_name: String::new(),
        nickname: String::new(),
    }
}

#[test]
fn mention_filter_matches_substrings_case_insensitively_across_profile_fields() {
    let users = vec![
        user("alice", "Alice Example", "Alice"),
        user("bob", "Bob Builder", "Bob"),
    ];
    assert_eq!(filter_mention_users(&users, "EXAM"), vec![&users[0]]);
    assert_eq!(filter_mention_users(&users, "bui"), vec![&users[1]]);
    assert_eq!(filter_mention_users(&users, "ali"), vec![&users[0]]);
    assert!(filter_mention_users(&users, "missing").is_empty());
    assert_eq!(filter_mention_users(&users, ""), vec![&users[0], &users[1]]);
}

#[test]
fn byte_index_at_char_handles_unicode_and_end_of_text() {
    assert_eq!(byte_index_at_char("é@фи", 1), 2);
    assert_eq!(byte_index_at_char("é@фи", 4), "é@фи".len());
}

#[test]
fn mention_trigger_is_at_word_boundary_and_tracks_full_token() {
    let query = mention_query_at_cursor("hello @алица tail", 10).unwrap();
    assert_eq!(query.needle, "али");
    assert_eq!(query.raw, "@алица");
    assert_eq!((query.start, query.end), (6, 12));
    assert!(mention_query_at_cursor("a@alice", 7).is_none());
    assert!(mention_query_at_cursor("hello @alice", 4).is_none());
    assert_eq!(mention_query_at_cursor("@ alice", 1).unwrap().needle, "");
    assert_eq!(mention_query_at_cursor("@", 1).unwrap().needle, "");
}
