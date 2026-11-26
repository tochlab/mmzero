use crate::mattermost::Reaction;

#[derive(Clone)]
pub struct ReactionGroup {
    pub emoji_name: String,
    pub count: usize,
    pub own: bool,
}

pub fn groups(reactions: &[Reaction], current_user_id: Option<&str>) -> Vec<ReactionGroup> {
    let mut groups: Vec<ReactionGroup> = Vec::new();
    for reaction in reactions {
        if reaction.emoji_name.is_empty() {
            continue;
        }
        let own = current_user_id == Some(reaction.user_id.as_str());
        match groups
            .iter_mut()
            .find(|group| group.emoji_name == reaction.emoji_name)
        {
            Some(group) => {
                group.count += 1;
                group.own |= own;
            }
            None => groups.push(ReactionGroup {
                emoji_name: reaction.emoji_name.clone(),
                count: 1,
                own,
            }),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reaction(user: &str, name: &str) -> Reaction {
        Reaction {
            user_id: user.into(),
            post_id: "post".into(),
            emoji_name: name.to_owned(),
            create_at: 0,
        }
    }

    #[test]
    fn groups_keep_first_seen_order_and_count_users() {
        let reactions = vec![
            reaction("u1", "smile"),
            reaction("u2", "+1"),
            reaction("u3", "smile"),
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
        let reactions = vec![reaction("u1", ""), reaction("u2", "heart")];
        let groups = groups(&reactions, None);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].emoji_name, "heart");
    }
}
