use crate::mattermost::models::{
    CustomEmoji, CustomStatus, MAX_POST_MESSAGE_CHARS, Post, PresenceStatus, Reaction, parse_nested,
};

#[derive(Debug, Clone, PartialEq)]
pub enum RealtimeEvent {
    Posted(Post),
    PostEdited(Post),
    PostDeleted {
        post_id: String,
        channel_id: String,
        root_id: Option<String>,
    },
    ReactionAdded(Reaction),
    ReactionRemoved(Reaction),
    CustomEmojiAdded(CustomEmoji),
    ChannelsChanged,
    UserAdded {
        user_id: String,
    },
    UserRemoved {
        user_id: String,
    },
    ThreadsChanged,
    FavoritesChanged,
    StatusChanged {
        user_id: String,
        status: PresenceStatus,
    },
    CustomStatusUpdated {
        user_id: String,
        custom_status: Option<CustomStatus>,
    },
}

pub fn parse_realtime_event(text: &str) -> Option<RealtimeEvent> {
    let event: serde_json::Value = serde_json::from_str(text).ok()?;
    let event_name = event.get("event")?.as_str()?;
    let data = event.get("data");
    match event_name {
        "posted" => parse_post_data(data).map(RealtimeEvent::Posted),
        "post_edited" => parse_post_data(data).map(RealtimeEvent::PostEdited),
        "reaction_added" => parse_reaction_data(data).map(RealtimeEvent::ReactionAdded),
        "reaction_removed" => parse_reaction_data(data).map(RealtimeEvent::ReactionRemoved),
        "emoji_added" => parse_emoji_data(data).map(RealtimeEvent::CustomEmojiAdded),
        "post_deleted" => {
            if let Some(post) = parse_post_data(data) {
                let root_id = (!post.root_id.is_empty()).then(|| post.root_id.to_string());
                Some(RealtimeEvent::PostDeleted {
                    post_id: post.id.to_string(),
                    channel_id: post.channel_id.to_string(),
                    root_id,
                })
            } else {
                let post_id = data?.get("post_id")?.as_str()?.to_owned();
                let channel_id = data
                    .and_then(|data| data.get("channel_id"))
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_owned();
                Some(RealtimeEvent::PostDeleted {
                    post_id,
                    channel_id,
                    root_id: None,
                })
            }
        }
        "direct_added" | "group_added" | "channel_created" | "channel_updated"
        | "channel_deleted" | "channel_restored" => Some(RealtimeEvent::ChannelsChanged),
        "user_added" => {
            let user_id = data?.get("user_id")?.as_str()?.to_owned();
            Some(RealtimeEvent::UserAdded { user_id })
        }
        "user_removed" => {
            let user_id = data?.get("user_id")?.as_str()?.to_owned();
            Some(RealtimeEvent::UserRemoved { user_id })
        }
        "thread_updated" | "thread_follow_changed" | "thread_read_changed" => {
            Some(RealtimeEvent::ThreadsChanged)
        }
        "status_change" => {
            let user_id = data?.get("user_id")?.as_str()?.to_owned();
            let status = PresenceStatus::parse(data?.get("status")?.as_str()?);
            (!user_id.is_empty() && status != PresenceStatus::Unknown)
                .then_some(RealtimeEvent::StatusChanged { user_id, status })
        }
        "custom_status_updated" => {
            let user_id = data?.get("user_id")?.as_str()?.to_owned();
            let value = data?
                .get("custom_status")
                .or_else(|| data?.get("customStatus"))?;
            let custom_status = if value.is_null() {
                None
            } else if let Some(encoded) = value.as_str() {
                serde_json::from_str::<CustomStatus>(encoded).ok()
            } else {
                serde_json::from_value::<CustomStatus>(value.clone()).ok()
            }
            .filter(|status| !status.emoji.trim().is_empty() || !status.text.trim().is_empty());
            (!user_id.is_empty()).then_some(RealtimeEvent::CustomStatusUpdated {
                user_id,
                custom_status,
            })
        }
        "preference_changed" | "preferences_changed" | "preferences_deleted" => {
            preference_event_touches_favorites(data).then_some(RealtimeEvent::FavoritesChanged)
        }
        "sidebar_category_created"
        | "sidebar_category_updated"
        | "sidebar_category_deleted"
        | "sidebar_category_order_updated" => Some(RealtimeEvent::FavoritesChanged),
        _ => None,
    }
}

pub(crate) fn clamp_post_message(message: &mut crate::mattermost::models::SharedString) {
    message.truncate_chars(MAX_POST_MESSAGE_CHARS);
}

fn parse_reaction_data(data: Option<&serde_json::Value>) -> Option<Reaction> {
    parse_nested(data, "reaction")
}

fn parse_emoji_data(data: Option<&serde_json::Value>) -> Option<CustomEmoji> {
    parse_nested(data, "emoji")
}

fn parse_post_data(data: Option<&serde_json::Value>) -> Option<Post> {
    let mut post: Post = parse_nested(data, "post")?;
    if post.username.trim().is_empty() {
        post.username = data
            .and_then(|data| data.get("sender_name"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| name.strip_prefix('@').unwrap_or(name).trim().to_owned())
            .map(crate::mattermost::models::SharedString::from)
            .unwrap_or_default();
    }
    clamp_post_message(&mut post.message);
    post.props.clamp();
    post.clamp_metadata();
    Some(post)
}

fn preference_event_touches_favorites(data: Option<&serde_json::Value>) -> bool {
    let Some(data) = data else {
        return false;
    };
    ["preference", "preferences"]
        .iter()
        .filter_map(|key| data.get(*key))
        .any(preference_value_has_favorite)
}

fn preference_value_has_favorite(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(serialized) => {
            serde_json::from_str::<serde_json::Value>(serialized)
                .ok()
                .is_some_and(|parsed| preference_value_has_favorite(&parsed))
        }
        serde_json::Value::Array(items) => items.iter().any(preference_is_favorite),
        _ => preference_is_favorite(value),
    }
}

fn preference_is_favorite(value: &serde_json::Value) -> bool {
    value.get("category").and_then(serde_json::Value::as_str)
        == Some(super::client::FAVORITE_CHANNEL_CATEGORY)
}
