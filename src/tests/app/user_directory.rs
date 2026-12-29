use super::*;

fn user(id: &str, username: &str, first: &str, last: &str, nickname: &str) -> MentionUser {
    MentionUser {
        id: id.to_owned(),
        username: username.to_owned(),
        display_name: nickname.to_owned(),
        first_name: first.to_owned(),
        last_name: last.to_owned(),
        nickname: nickname.to_owned(),
    }
}

#[test]
fn directory_users_exclude_the_current_user_and_sort_by_full_name() {
    let users = vec![
        user("me", "me", "Current", "User", ""),
        user("b", "zulu", "Anna", "Zulu", ""),
        user("a", "alpha", "Bob", "Alpha", ""),
        user("a", "alpha", "Bob", "Alpha", "Bob"),
    ];
    let users = prepare_directory_users(users, Some("me"));
    assert_eq!(users.len(), 2);
    assert_eq!(users[0].id, "b");
    assert_eq!(users[1].id, "a");
    assert_eq!(users[0].full_name(), "Anna Zulu");
    assert_eq!(users[1].full_name(), "Bob Alpha");
}

#[test]
fn directory_results_flag_truncation_from_the_raw_page() {
    let build = |count: usize| {
        (0..count)
            .map(|index| {
                user(
                    &format!("u{index}"),
                    &format!("user{index}"),
                    "User",
                    &index.to_string(),
                    "",
                )
            })
            .collect::<Vec<_>>()
    };
    let (prepared, truncated) = directory_results(build(DIRECTORY_PAGE_SIZE + 1), "", None);
    assert!(truncated);
    assert_eq!(prepared.len(), DIRECTORY_PAGE_SIZE);

    let (prepared, truncated) = directory_results(build(DIRECTORY_PAGE_SIZE), "", None);
    assert!(!truncated);
    assert_eq!(prepared.len(), DIRECTORY_PAGE_SIZE);
}

#[test]
fn user_matching_uses_full_name_username_and_nickname() {
    let user = user("u1", "alice", "Alice", "Example", "Ali");
    assert!(user_matches(&user, "alice example"));
    assert!(user_matches(&user, "example alice"));
    assert!(user_matches(&user, "ali"));
    assert!(user_matches(&user, "@alice"));
    assert!(!user_matches(&user, "bob"));
    assert!(user_matches(&user, ""));
}
