use crate::mattermost::Reaction;

#[derive(Clone)]
pub struct ReactionReactor {
    pub user_id: String,
    pub create_at: i64,
}

#[derive(Clone)]
pub struct ReactionGroup {
    pub emoji_name: String,
    pub count: usize,
    pub own: bool,
    pub reactors: Vec<ReactionReactor>,
}

pub fn groups(reactions: &[Reaction], current_user_id: Option<&str>) -> Vec<ReactionGroup> {
    let mut groups: Vec<ReactionGroup> = Vec::new();
    for reaction in reactions {
        if reaction.emoji_name.is_empty() {
            continue;
        }
        let own = current_user_id == Some(reaction.user_id.as_str());
        let reactor = ReactionReactor {
            user_id: reaction.user_id.as_str().to_owned(),
            create_at: reaction.create_at,
        };
        match groups
            .iter_mut()
            .find(|group| group.emoji_name == reaction.emoji_name)
        {
            Some(group) => {
                group.count += 1;
                group.own |= own;
                group.reactors.push(reactor);
            }
            None => groups.push(ReactionGroup {
                emoji_name: reaction.emoji_name.clone(),
                count: 1,
                own,
                reactors: vec![reactor],
            }),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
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
}
