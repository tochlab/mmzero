use crate::mattermost::models::{MAX_POST_MESSAGE_CHARS, Post};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealtimeEvent {
    Posted(Post),
    PostEdited(Post),
    PostDeleted { post_id: String, channel_id: String },
    ChannelsChanged,
    UserAdded { user_id: String },
    UserRemoved { user_id: String },
    ThreadsChanged,
}

/// Parses the Mattermost WebSocket messages that affect the visible state.
/// Unknown events are ignored deliberately: the client keeps a small
/// subscription instead of trying to mirror the whole protocol.
pub fn parse_realtime_event(text: &str) -> Option<RealtimeEvent> {
    let event: serde_json::Value = serde_json::from_str(text).ok()?;
    let event_name = event.get("event")?.as_str()?;
    let data = event.get("data");
    match event_name {
        "posted" => parse_post_data(data).map(RealtimeEvent::Posted),
        "post_edited" => parse_post_data(data).map(RealtimeEvent::PostEdited),
        "post_deleted" => {
            if let Some(post) = parse_post_data(data) {
                Some(RealtimeEvent::PostDeleted {
                    post_id: post.id,
                    channel_id: post.channel_id,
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
        _ => None,
    }
}

/// Trims a post message to [`MAX_POST_MESSAGE_CHARS`]. Applied to REST responses
/// and WebSocket payloads alike so a pathological message cannot exhaust memory
/// or CPU during rendering regardless of how it arrived.
pub(crate) fn clamp_post_message(message: &mut String) {
    if message.chars().count() > MAX_POST_MESSAGE_CHARS {
        *message = message.chars().take(MAX_POST_MESSAGE_CHARS).collect();
    }
}

fn parse_post_data(data: Option<&serde_json::Value>) -> Option<Post> {
    let post = data?.get("post")?;
    let mut post: Post = if let Some(serialized) = post.as_str() {
        serde_json::from_str(serialized).ok()?
    } else {
        serde_json::from_value(post.clone()).ok()?
    };
    // The event-level sender name is the server's already formatted display
    // name. Prefer it over an extra profile lookup when the post itself did
    // not carry a name.
    if post.username.trim().is_empty()
        && let Some(sender_name) = data
            .and_then(|data| data.get("sender_name"))
            .and_then(serde_json::Value::as_str)
    {
        let sender_name = sender_name.trim();
        post.username = sender_name
            .strip_prefix('@')
            .unwrap_or(sender_name)
            .trim()
            .to_owned();
    }
    clamp_post_message(&mut post.message);
    Some(post)
}
