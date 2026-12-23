use super::*;

fn reaction(user: &str, name: &str, create_at: i64) -> Reaction {
    Reaction {
        user_id: user.into(),
        post_id: "post".into(),
        emoji_name: name.to_owned(),
        create_at,
    }
}

#[test]
fn groups_keep_first_seen_order_and_count_users() {
    let reactions = vec![
        reaction("u1", "smile", 10),
        reaction("u2", "+1", 20),
        reaction("u3", "smile", 30),
    ];
    let groups = groups(&reactions, Some("u2"));
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].emoji_name, "smile");
    assert_eq!(groups[0].count, 2);
    assert!(!groups[0].own);
    assert_eq!(groups[1].emoji_name, "+1");
    assert_eq!(groups[1].count, 1);
    assert!(groups[1].own);
}

#[test]
fn empty_names_are_ignored() {
    let reactions = vec![reaction("u1", "", 1), reaction("u2", "heart", 2)];
    let groups = groups(&reactions, None);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].emoji_name, "heart");
}

#[test]
fn groups_retain_each_reactor_id_and_timestamp() {
    let reactions = vec![
        reaction("u1", "smile", 100),
        reaction("u2", "smile", 50),
        reaction("u3", "+1", 75),
    ];
    let groups = groups(&reactions, Some("u1"));
    assert_eq!(groups.len(), 2);

    let smile = &groups[0];
    assert_eq!(smile.emoji_name, "smile");
    assert_eq!(smile.count, 2);
    assert_eq!(smile.reactors.len(), 2);
    assert_eq!(smile.reactors[0].user_id, "u1");
    assert_eq!(smile.reactors[0].create_at, 100);
    assert_eq!(smile.reactors[1].user_id, "u2");
    assert_eq!(smile.reactors[1].create_at, 50);

    let plus_one = &groups[1];
    assert_eq!(plus_one.emoji_name, "+1");
    assert_eq!(plus_one.reactors.len(), 1);
    assert_eq!(plus_one.reactors[0].user_id, "u3");
    assert_eq!(plus_one.reactors[0].create_at, 75);
}
