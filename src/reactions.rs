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
#[path = "tests/reactions.rs"]
mod tests;
