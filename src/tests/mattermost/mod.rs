use super::*;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use reqwest::{StatusCode, Url};

use super::models::{PostProps, User, UserStatus};
fn test_post(user_id: &str, create_at: i64, post_type: &str, root_id: &str) -> Post {
    Post {
        id: format!("{user_id}-{create_at}").into(),
        user_id: user_id.to_owned().into(),
        channel_id: "channel".to_owned().into(),
        message: "message".to_owned().into(),
        create_at,
        edit_at: 0,
        root_id: root_id.to_owned().into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: PostMetadata::default(),
        props: Default::default(),
        post_type: post_type.to_owned(),
        username: String::new().into(),
    }
}
#[test]
fn unread_root_count_ignores_membership_and_own_posts() {
    let posts = vec![
        test_post("other", 11, "", ""),
        test_post("other", 12, "system_join_channel", ""),
        test_post("other", 13, "system_add_to_channel", ""),
        test_post("me", 14, "", ""),
        test_post("other", 15, "", "root"),
        test_post("other", 9, "", ""),
    ];
    assert_eq!(count_unread_root_posts(&posts, 10, "me"), 1);
    assert_eq!(count_unread_posts(&posts, 10, "me"), 2);
}
#[test]
fn all_membership_system_post_types_are_recognized() {
    for post_type in [
        "system_join_leave",
        "system_add_remove",
        "system_join_channel",
        "system_guest_join_channel",
        "system_leave_channel",
        "system_add_to_channel",
        "system_add_guest_to_chan",
        "system_remove_from_channel",
        "system_join_team",
        "system_leave_team",
        "system_add_to_team",
        "system_remove_from_team",
    ] {
        assert!(
            test_post("other", 10, post_type, "").is_membership_system_post(),
            "{post_type} must be filtered"
        );
    }
    assert!(!test_post("other", 10, "", "").is_membership_system_post());
    assert!(!test_post("other", 10, "system_header_change", "").is_membership_system_post());
}
#[test]
fn every_system_post_type_is_recognized() {
    for post_type in [
        "",
        "system_join_leave",
        "system_add_remove",
        "system_join_channel",
        "system_guest_join_channel",
        "system_leave_channel",
        "system_add_to_channel",
        "system_add_guest_to_chan",
        "system_remove_from_channel",
        "system_join_team",
        "system_leave_team",
        "system_add_to_team",
        "system_remove_from_team",
        "system_header_change",
        "system_purpose_change",
        "system_displayname_change",
        "system_channel_restored",
        "system_shared_chan_state",
    ] {
        let post = test_post("other", 10, post_type, "");
        assert_eq!(
            post.is_system_post(),
            !post_type.is_empty(),
            "{post_type} system detection"
        );
    }
    assert!(!test_post("other", 10, "custom_plugin_event", "").is_system_post());
    assert!(!test_post("other", 10, "me", "").is_system_post());
}
#[test]
fn mention_user_full_name_prefers_full_name_then_username_then_nickname() {
    let mut user = MentionUser {
        id: "u1".to_owned(),
        username: "username".to_owned(),
        display_name: "Nick".to_owned(),
        first_name: "First".to_owned(),
        last_name: "Last".to_owned(),
        nickname: "Nick".to_owned(),
    };
    assert_eq!(user.full_name(), "First Last");
    user.first_name.clear();
    user.last_name.clear();
    assert_eq!(user.full_name(), "username");
    user.username.clear();
    assert_eq!(user.full_name(), "Nick");
    user.nickname.clear();
    assert_eq!(user.full_name(), "Unknown user");
}
#[test]
fn post_attachments_deserialize_from_an_array_or_a_json_string() {
    let attachment = serde_json::json!({
        "fallback": "Summary",
        "color": "",
        "pretext": "",
        "author_name": "",
        "author_link": "",
        "title": "",
        "title_link": "",
        "text": "**Title**\n\nBody\n[Link](https://example.org/page)",
        "fields": null,
        "image_url": "",
        "thumb_url": "",
        "footer": "",
        "footer_icon": "",
        "ts": null
    });
    let as_array = serde_json::json!({
        "id": "p1",
        "user_id": "u1",
        "channel_id": "c1",
        "message": "",
        "create_at": 1,
        "props": { "attachments": [attachment.clone()], "from_bot": "true" },
        "metadata": { "embeds": [{ "type": "message_attachment" }] }
    });
    let post: Post = serde_json::from_value(as_array).unwrap();
    assert_eq!(post.props.attachments.len(), 1);
    assert_eq!(
        post.props.attachments[0].text.as_str(),
        "**Title**\n\nBody\n[Link](https://example.org/page)"
    );

    let as_string = serde_json::json!({
        "id": "p2",
        "user_id": "u1",
        "channel_id": "c1",
        "message": "",
        "create_at": 1,
        "props": { "attachments": serde_json::json!([attachment.clone()]).to_string() }
    });
    let post: Post = serde_json::from_value(as_string).unwrap();
    assert_eq!(post.props.attachments.len(), 1);
}
#[test]
fn attachment_ts_accepts_numbers_and_strings_and_ignores_non_finite_values() {
    let with_ts = |value: serde_json::Value| {
        serde_json::from_value::<Post>(serde_json::json!({
            "id": "p1",
            "user_id": "u1",
            "channel_id": "c1",
            "message": "",
            "create_at": 1,
            "props": {
                "attachments": [{
                    "fallback": "",
                    "color": "",
                    "pretext": "",
                    "author_name": "",
                    "author_link": "",
                    "title": "",
                    "title_link": "",
                    "text": "Body",
                    "fields": null,
                    "footer": "",
                    "ts": value
                }]
            }
        }))
        .unwrap()
        .props
        .attachments[0]
            .ts
    };
    assert_eq!(with_ts(serde_json::json!(1700000000.5)), Some(1700000000.5));
    assert_eq!(
        with_ts(serde_json::json!("1700000000.5")),
        Some(1700000000.5)
    );
    assert_eq!(with_ts(serde_json::json!(null)), None);
    assert_eq!(with_ts(serde_json::json!("not-a-number")), None);
}
#[test]
fn appends_api_path_to_base_url() {
    let client = ApiClient::new("https://chat.example.org/").unwrap();
    assert_eq!(client.api_base.as_str(), "https://chat.example.org/api/v4/");
}
#[test]
fn post_payload_contains_uploaded_file_ids_and_thread_root_when_present() {
    let file_ids = vec!["file-a".to_owned(), "file-b".to_owned()];
    let channel_post = serde_json::to_value(CreatePost {
        channel_id: "channel-id",
        message: "caption",
        root_id: None,
        file_ids: &file_ids,
    })
    .unwrap();
    assert_eq!(channel_post["channel_id"], "channel-id");
    assert_eq!(channel_post["message"], "caption");
    assert_eq!(
        channel_post["file_ids"],
        serde_json::json!(["file-a", "file-b"])
    );
    assert!(channel_post.get("root_id").is_none());

    let thread_post = serde_json::to_value(CreatePost {
        channel_id: "channel-id",
        message: "reply",
        root_id: Some("root-id"),
        file_ids: &file_ids,
    })
    .unwrap();
    assert_eq!(thread_post["root_id"], "root-id");
    assert_eq!(thread_post["file_ids"], channel_post["file_ids"]);

    let text_only = serde_json::to_value(CreatePost {
        channel_id: "channel-id",
        message: "just text",
        root_id: None,
        file_ids: &[],
    })
    .unwrap();
    assert!(text_only.get("file_ids").is_none());
}
#[test]
fn upload_response_requires_one_non_empty_id_per_file() {
    let response = UploadResponse {
        file_infos: vec![
            UploadedFileId {
                id: "file-a".to_owned(),
            },
            UploadedFileId {
                id: "file-b".to_owned(),
            },
        ],
    };
    assert_eq!(
        upload_file_ids(response, 2).unwrap(),
        vec!["file-a".to_owned(), "file-b".to_owned()]
    );

    let short = UploadResponse {
        file_infos: vec![UploadedFileId {
            id: "file-a".to_owned(),
        }],
    };
    assert!(matches!(
        upload_file_ids(short, 2),
        Err(ApiError::InvalidUploadResponse)
    ));

    let empty_id = UploadResponse {
        file_infos: vec![
            UploadedFileId {
                id: "file-a".to_owned(),
            },
            UploadedFileId {
                id: "  ".to_owned(),
            },
        ],
    };
    assert!(matches!(
        upload_file_ids(empty_id, 2),
        Err(ApiError::InvalidUploadResponse)
    ));
}
#[test]
fn adds_https_when_scheme_is_missing() {
    let client = ApiClient::new(" chat.example.org ").unwrap();
    assert_eq!(client.api_base.as_str(), "https://chat.example.org/api/v4/");
    assert_eq!(
        normalize_server_url("chat.example.org"),
        "https://chat.example.org"
    );
}
#[test]
fn preserves_reverse_proxy_path() {
    let client = ApiClient::new("https://example.org/mattermost/").unwrap();
    assert_eq!(
        client.api_base.as_str(),
        "https://example.org/mattermost/api/v4/"
    );
}
#[test]
fn site_base_strips_the_api_path_and_keeps_reverse_proxy_paths() {
    for (input, expected) in [
        ("https://chat.example.org", "https://chat.example.org/"),
        (
            "https://example.org/mattermost/",
            "https://example.org/mattermost",
        ),
        (
            "https://chat.example.org/api/v4",
            "https://chat.example.org/",
        ),
    ] {
        let client = ApiClient::new(input).unwrap();
        assert_eq!(client.site_base().as_str(), expected, "{input}");
    }
}
#[test]
fn does_not_duplicate_api_path() {
    let client = ApiClient::new("https://chat.example.org/api/v4").unwrap();
    assert_eq!(client.api_base.as_str(), "https://chat.example.org/api/v4/");
}
#[test]
fn rejects_non_http_urls() {
    assert!(ApiClient::new("ftp://chat.example.org").is_err());
}
#[test]
fn rejects_plain_http_server_url() {
    assert!(ApiClient::new("http://chat.example.org").is_err());
    assert!(ApiClient::new("http://chat.example.org/api/v4").is_err());
}
#[test]
fn rejects_url_with_query_or_fragment() {
    assert!(ApiClient::new("https://chat.example.org/?redirect=elsewhere").is_err());
    assert!(ApiClient::new("https://chat.example.org/#section").is_err());
}
#[test]
fn not_found_errors_are_recognised() {
    assert!(
        ApiError::Server {
            status: StatusCode::NOT_FOUND,
            message: "User thread membership doesn't exist".to_owned(),
        }
        .is_not_found()
    );
    assert!(
        !ApiError::Server {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: "boom".to_owned(),
        }
        .is_not_found()
    );
    assert!(!ApiError::Unauthorized.is_not_found());
}
#[test]
fn user_threads_query_uses_page_cursor() {
    let first_page = threads_query(THREADS_PAGE_SIZE, 0);
    assert_eq!(
        first_page,
        vec![
            ("per_page", THREADS_PAGE_SIZE.to_string()),
            ("page", "0".to_owned())
        ]
    );
    let next_page = threads_query(THREADS_PAGE_SIZE, 1);
    assert_eq!(
        next_page,
        vec![
            ("per_page", THREADS_PAGE_SIZE.to_string()),
            ("page", "1".to_owned())
        ]
    );
}
#[test]
fn initial_thread_query_requests_the_newest_replies() {
    let query = thread_query(PAGE_SIZE + 2);
    assert_eq!(query[0], ("perPage", (PAGE_SIZE + 2).to_string()));
    assert_eq!(query[1], ("direction", "up".to_owned()));
}
#[test]
fn older_thread_query_includes_post_id_and_create_timestamp() {
    let query = older_thread_query("reply-id", 1_735_000_000_123);
    assert_eq!(query[0], ("fromPost", "reply-id".to_owned()));
    assert_eq!(query[1], ("fromCreateAt", "1735000000123".to_owned()));
    assert_eq!(query[2], ("direction", "up".to_owned()));
    assert_eq!(query[3], ("perPage", (PAGE_SIZE + 2).to_string()));
}
#[test]
fn thread_following_path_matches_the_documented_thread_route() {
    assert_eq!(
        thread_following_path("user-id", "team-id", "thread-id"),
        "users/user-id/teams/team-id/threads/thread-id/following"
    );
}
#[test]
fn thread_read_path_advances_past_the_last_reply() {
    assert_eq!(
        thread_read_path("user-id", "team-id", "thread-id", 1_735_000_000_123),
        "users/user-id/teams/team-id/threads/thread-id/read/1735000000124"
    );
}
#[test]
fn thread_read_path_does_not_overflow_at_max_timestamp() {
    assert_eq!(
        thread_read_path("u", "t", "th", i64::MAX),
        "users/u/teams/t/threads/th/read/9223372036854775807"
    );
}
#[test]
fn unread_count_uses_the_membership_message_watermark() {
    assert_eq!(unread_count(10, 7, "all"), 3);
    assert_eq!(unread_count(10, 10, "all"), 0);
    assert_eq!(unread_count(10, 12, "all"), 0);
    assert_eq!(unread_count(10, 7, "mention"), 0);
}
#[test]
fn channel_member_parses_mute_notification_props() {
    let member: ChannelMember = serde_json::from_value(serde_json::json!({
        "channel_id": "abc123",
        "notify_props": { "mark_unread": "mention", "desktop": "none" },
    }))
    .unwrap();
    assert!(member.notify_props.is_muted());
    assert_eq!(member.notify_props.desktop, "none");

    let member: ChannelMember = serde_json::from_value(serde_json::json!({
        "channel_id": "abc123",
        "notify_props": { "mark_unread": "all" },
    }))
    .unwrap();
    assert!(!member.notify_props.is_muted());

    let member: ChannelMember =
        serde_json::from_value(serde_json::json!({ "channel_id": "abc123" })).unwrap();
    assert!(!member.notify_props.is_muted());
    assert!(member.notify_props.desktop.is_empty());
}
#[test]
fn post_parses_the_pinned_flag() {
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post",
        "user_id": "user",
        "message": "hello",
        "create_at": 1,
        "is_pinned": true,
    }))
    .unwrap();
    assert!(post.is_pinned);

    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post",
        "user_id": "user",
        "message": "hello",
        "create_at": 1,
    }))
    .unwrap();
    assert!(!post.is_pinned);
}
#[test]
fn muted_threads_stay_visible_only_for_mentions() {
    use std::collections::HashSet;

    let thread: UserThread = serde_json::from_value(serde_json::json!({
        "id": "root",
        "unread_replies": 2,
        "unread_mentions": 0,
        "post": {
            "id": "root",
            "user_id": "user",
            "channel_id": "muted",
            "message": "hello",
            "create_at": 1,
        },
    }))
    .unwrap();
    let muted = HashSet::from(["muted".to_owned()]);
    assert!(thread.is_unread());
    assert!(!thread.is_unread_for(&muted));
    assert!(thread.is_unread_for(&HashSet::new()));

    let mut mentioned = thread;
    mentioned.unread_mentions = 1;
    assert!(mentioned.is_unread_for(&muted));
}
#[test]
fn channel_parses_total_message_count() {
    let channel: Channel = serde_json::from_value(serde_json::json!({
        "id": "abc123",
        "name": "town-square",
        "total_msg_count": 42,
        "total_msg_count_root": 40,
    }))
    .unwrap();
    assert_eq!(channel.total_msg_count, 42);
    assert_eq!(channel.total_msg_count_root, Some(40));
}
#[test]
fn channel_parses_header_and_purpose_and_handles_nulls() {
    let channel: Channel = serde_json::from_value(serde_json::json!({
        "id": "abc123",
        "name": "ops",
        "header": "  [Runbook](https://example.com)  ",
        "purpose": "  On-call coordination  "
    }))
    .unwrap();
    assert_eq!(
        channel.trimmed_header(),
        Some("[Runbook](https://example.com)")
    );
    assert_eq!(channel.trimmed_purpose(), Some("On-call coordination"));

    let empty: Channel = serde_json::from_value(serde_json::json!({
        "id": "empty",
        "name": "empty",
        "header": null,
        "purpose": "   "
    }))
    .unwrap();
    assert_eq!(empty.trimmed_header(), None);
    assert_eq!(empty.trimmed_purpose(), None);
}
#[test]
fn channel_member_accepts_null_view_and_notify_fields() {
    let member: ChannelMember = serde_json::from_value(serde_json::json!({
        "channel_id": "c",
        "user_id": "u",
        "last_viewed_at": null,
        "msg_count": null,
        "mention_count": null,
        "mention_count_root": null,
        "notify_props": null
    }))
    .unwrap();
    assert_eq!(member.last_viewed_at, 0);
    assert_eq!(member.msg_count, 0);
    assert_eq!(member.mention_count, 0);
    assert!(!member.notify_props.is_muted());
}

#[test]
fn channel_member_parses_root_mention_counter() {
    let member: ChannelMember = serde_json::from_value(serde_json::json!({
        "channel_id": "abc123",
        "msg_count": 10,
        "msg_count_root": 8,
        "mention_count": 3,
        "mention_count_root": 1,
    }))
    .unwrap();
    assert_eq!(member.msg_count_root, Some(8));
    assert_eq!(member.mention_count, 3);
    assert_eq!(member.mention_count_root, 1);
}
#[test]
fn channel_without_root_counters_is_detected() {
    let channel: Channel = serde_json::from_value(serde_json::json!({
        "id": "abc123",
        "name": "town-square",
        "total_msg_count": 42,
    }))
    .unwrap();
    assert_eq!(channel.total_msg_count_root, None);
}
#[test]
fn channel_unread_response_exposes_root_counter() {
    let unread: ChannelUnreadResponse = serde_json::from_value(serde_json::json!({
        "msg_count": 5,
        "msg_count_root": 3,
        "mention_count": 4,
        "mention_count_root": 1,
    }))
    .unwrap();
    assert_eq!(unread.msg_count_root, Some(3));
    assert_eq!(unread.mention_count, 4);
    assert_eq!(unread.mention_count_root, 1);
    assert_eq!(unread.channel_mention_count(), 1);
}
#[test]
fn unread_response_falls_back_to_all_mentions_without_root_counters() {
    let unread: ChannelUnreadResponse = serde_json::from_value(serde_json::json!({
        "msg_count": 5,
        "mention_count": 4,
    }))
    .unwrap();
    assert_eq!(unread.channel_mention_count(), 4);
}
#[test]
fn channel_unread_response_without_root_counter_falls_back() {
    let unread: ChannelUnreadResponse = serde_json::from_value(serde_json::json!({
        "msg_count": 5,
        "mention_count": 1,
    }))
    .unwrap();
    assert_eq!(unread.msg_count_root, None);
    assert_eq!(unread.msg_count_root.unwrap_or(unread.msg_count), 5);
}
#[test]
fn parses_user_threads_response() {
    let response: ThreadsResponse = serde_json::from_value(serde_json::json!({
        "total": 42,
        "total_unread_threads": 1,
        "threads": [{
            "id": "root",
            "reply_count": 3,
            "last_reply_at": 100,
            "last_viewed_at": 50,
            "unread_replies": 2,
            "unread_mentions": 1,
            "post": {
                "id": "root",
                "user_id": "u",
                "channel_id": "c",
                "message": "hello",
                "create_at": 10
            }
        }]
    }))
    .unwrap();
    assert_eq!(response.total, 42);
    assert_eq!(response.total_unread_threads, 1);
    assert_eq!(response.threads.len(), 1);
    let thread = &response.threads[0];
    assert_eq!(thread.id, "root");
    assert_eq!(thread.post.channel_id, "c");
    assert_eq!(thread.reply_count, 3);
    assert!(thread.is_unread());
}
#[test]
fn thread_without_unread_counters_is_not_unread() {
    let thread: UserThread = serde_json::from_value(serde_json::json!({
        "id": "root",
        "post": { "id": "root", "user_id": "u", "message": "hello", "create_at": 10 }
    }))
    .unwrap();
    assert!(!thread.is_unread());
    assert_eq!(thread.last_reply_at, 0);
}
#[test]
fn post_list_preserves_server_order() {
    let body = serde_json::json!({
        "order": ["new", "old"],
        "posts": {
            "new": { "id": "new", "user_id": "u", "message": "new", "create_at": 2 },
            "old": { "id": "old", "user_id": "u", "message": "old", "create_at": 1 }
        }
    });
    let list: PostList = serde_json::from_value(body).unwrap();
    let posts = list.ordered_posts();
    assert_eq!(posts[0].id, "new");
    assert_eq!(posts[1].id, "old");
}
#[test]
fn post_list_interns_repeated_ids_and_clones_share_message() {
    let post_json = |id: &str, create_at: i64| {
        serde_json::json!({
            "id": id,
            "user_id": "same-user",
            "channel_id": "same-channel",
            "message": "shared body",
            "create_at": create_at,
            "root_id": "",
            "file_ids": ["same-file"],
            "username": "Alice"
        })
    };
    let list: PostList = serde_json::from_value(serde_json::json!({
        "order": ["p1", "p2"],
        "posts": {
            "p1": post_json("p1", 1),
            "p2": post_json("p2", 2)
        }
    }))
    .unwrap();
    let posts = list.ordered_posts();
    assert!(posts[0].user_id.shares_storage_with(&posts[1].user_id));
    assert!(
        posts[0]
            .channel_id
            .shares_storage_with(&posts[1].channel_id)
    );
    assert!(posts[0].file_ids[0].shares_storage_with(&posts[1].file_ids[0]));
    assert_eq!(posts[0].username, "Alice");
    let clone = posts[0].clone();
    assert!(posts[0].message.shares_storage_with(&clone.message));
    assert!(posts[0].username.shares_storage_with(&clone.username));
}
#[test]
fn shared_strings_cache_a_content_hash() {
    use crate::mattermost::models::SharedString;
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let hash = |value: &SharedString| {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    };

    let from_str = SharedString::from("hello");
    let from_string = SharedString::from(String::from("hello"));
    assert_eq!(from_str, from_string);
    assert_eq!(from_str.content_hash(), from_string.content_hash());
    assert_eq!(hash(&from_str), hash(&from_string));
    assert_ne!(hash(&from_str), hash(&SharedString::from("other")));
    assert_eq!(SharedString::default(), SharedString::from(""));
    assert_eq!(
        SharedString::default().content_hash(),
        SharedString::from("").content_hash()
    );
}
#[test]
fn truncating_a_shared_string_refreshes_its_hash() {
    use crate::mattermost::models::SharedString;

    let mut value = SharedString::from("abcdef");
    value.truncate_chars(3);
    assert_eq!(value, "abc");
    assert_eq!(
        value.content_hash(),
        SharedString::from("abc").content_hash()
    );
}
#[test]
fn deserialized_posts_use_strings_with_consistent_hashes() {
    use crate::mattermost::models::SharedString;

    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "p1",
        "user_id": "u1",
        "channel_id": "c1",
        "message": "body",
        "create_at": 1,
        "root_id": "",
        "username": "Alice"
    }))
    .unwrap();
    assert_eq!(
        post.message.content_hash(),
        SharedString::from("body").content_hash()
    );
    assert_eq!(
        post.username.content_hash(),
        SharedString::from("Alice").content_hash()
    );
    assert_eq!(post.root_id, SharedString::default());
}

#[test]
fn thread_page_excludes_root_and_reports_older_replies() {
    let mut posts = vec![Post {
        id: "root".to_owned().into(),
        user_id: "user".to_owned().into(),
        channel_id: "channel".to_owned().into(),
        message: "root message".to_owned().into(),
        create_at: 0,
        edit_at: 0,
        root_id: String::new().into(),
        reply_count: 51,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "User".to_owned().into(),
    }];
    posts.extend((0..51).map(|index| Post {
        id: format!("reply-{index}").into(),
        user_id: "user".to_owned().into(),
        channel_id: "channel".to_owned().into(),
        message: format!("reply {index}").into(),
        create_at: index as i64 + 1,
        edit_at: 0,
        root_id: "root".to_owned().into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "User".to_owned().into(),
    }));
    let page = thread_page(posts, "root");
    assert!(page.has_older);
    assert_eq!(page.posts.len(), PAGE_SIZE);
    assert!(page.posts.iter().all(|post| post.id != "root"));
    assert_eq!(
        page.posts.first().map(|post| post.id.as_str()),
        Some("reply-1")
    );
    assert_eq!(
        page.posts.last().map(|post| post.id.as_str()),
        Some("reply-50")
    );
}
#[test]
fn thread_page_sorts_replies_chronologically() {
    let reply = |id: &str, create_at: i64| Post {
        id: id.to_owned().into(),
        user_id: "user".to_owned().into(),
        channel_id: "channel".to_owned().into(),
        message: id.to_owned().into(),
        create_at,
        edit_at: 0,
        root_id: "root".to_owned().into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "User".to_owned().into(),
    };
    let page = thread_page(
        vec![reply("late", 30), reply("early", 10), reply("middle", 20)],
        "root",
    );
    let ids = page
        .posts
        .iter()
        .map(|post| post.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, vec!["early", "middle", "late"]);
    assert!(!page.has_older);
}
#[test]
fn short_thread_page_does_not_report_older_replies() {
    let posts = vec![Post {
        id: "root".to_owned().into(),
        user_id: "user".to_owned().into(),
        channel_id: "channel".to_owned().into(),
        message: "root message".to_owned().into(),
        create_at: 0,
        edit_at: 0,
        root_id: String::new().into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "User".to_owned().into(),
    }];
    let page = thread_page(posts, "root");
    assert!(!page.has_older);
    assert!(page.posts.is_empty());
}
#[test]
fn exactly_one_page_of_replies_has_no_older_page() {
    let mut posts = vec![Post {
        id: "root".to_owned().into(),
        user_id: "user".to_owned().into(),
        channel_id: "channel".to_owned().into(),
        message: "root message".to_owned().into(),
        create_at: 0,
        edit_at: 0,
        root_id: String::new().into(),
        reply_count: PAGE_SIZE as i64,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "User".to_owned().into(),
    }];
    posts.extend((0..PAGE_SIZE).map(|index| Post {
        id: format!("reply-{index}").into(),
        user_id: "user".to_owned().into(),
        channel_id: "channel".to_owned().into(),
        message: format!("reply {index}").into(),
        create_at: index as i64 + 1,
        edit_at: 0,
        root_id: "root".to_owned().into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "User".to_owned().into(),
    }));
    let page = thread_page(posts, "root");
    assert!(!page.has_older);
    assert_eq!(page.posts.len(), PAGE_SIZE);
}
#[test]
fn unread_state_checks_message_and_mention_counts() {
    let unread_message = ChannelUnread {
        msg_count: 2,
        mention_count: 0,
        last_viewed_at: 10,
        ..ChannelUnread::default()
    };
    let unread_mention = ChannelUnread {
        msg_count: 0,
        mention_count: 1,
        last_viewed_at: 10,
        ..ChannelUnread::default()
    };
    let read = ChannelUnread::default();
    assert!(unread_message.is_unread());
    assert!(unread_mention.is_unread());
    assert!(!read.is_unread());
}
#[test]
fn team_channel_filter_excludes_direct_messages() {
    let channels: Vec<Channel> = serde_json::from_value(serde_json::json!([
        {"id": "public", "name": "town-square", "type": "O"},
        {"id": "private", "name": "private-channel", "type": "P"},
        {"id": "direct", "name": "user1__user2", "type": "D"}
    ]))
    .unwrap();
    let team_channels = channels
        .into_iter()
        .filter(Channel::is_team_channel)
        .collect::<Vec<_>>();
    assert_eq!(team_channels.len(), 2);
    assert!(
        team_channels
            .iter()
            .all(|channel| channel.channel_type != "D")
    );
}
#[test]
fn deserializes_last_post_and_last_root_post_timestamps_from_mattermost_channel() {
    let channel: Channel = serde_json::from_value(serde_json::json!({
        "id": "channel-id",
        "name": "town-square",
        "display_name": "Town Square",
        "type": "O",
        "last_post_at": 1_735_000_000_000_i64
    }))
    .unwrap();
    assert_eq!(channel.last_post_at, 1_735_000_000_000);
    assert_eq!(channel.last_root_post_at, None);
    assert_eq!(channel.latest_root_post_at, 0);
    assert_eq!(channel.root_activity_timestamp(), 1_735_000_000_000);

    let with_root: Channel = serde_json::from_value(serde_json::json!({
        "id": "channel-id",
        "name": "town-square",
        "display_name": "Town Square",
        "type": "O",
        "last_post_at": 1_735_000_999_000_i64,
        "last_root_post_at": 1_735_000_000_000_i64
    }))
    .unwrap();
    assert_eq!(with_root.last_post_at, 1_735_000_999_000);
    assert_eq!(with_root.last_root_post_at, Some(1_735_000_000_000));
    assert_eq!(with_root.root_activity_timestamp(), 1_735_000_000_000);

    let null_root: Channel = serde_json::from_value(serde_json::json!({
        "id": "channel-id",
        "name": "town-square",
        "display_name": "Town Square",
        "type": "O",
        "last_post_at": 1_735_000_500_000_i64,
        "last_root_post_at": null
    }))
    .unwrap();
    assert_eq!(null_root.last_root_post_at, None);
    assert_eq!(null_root.root_activity_timestamp(), 1_735_000_500_000);

    let zero_empty_root: Channel = serde_json::from_value(serde_json::json!({
        "id": "channel-id",
        "name": "town-square",
        "display_name": "Town Square",
        "type": "O",
        "last_post_at": 1_735_000_500_000_i64,
        "last_root_post_at": 0,
        "total_msg_count_root": 0
    }))
    .unwrap();
    assert_eq!(zero_empty_root.root_activity_timestamp(), 0);

    let zero_unmigrated_root: Channel = serde_json::from_value(serde_json::json!({
        "id": "channel-id",
        "name": "town-square",
        "display_name": "Town Square",
        "type": "O",
        "last_post_at": 1_735_000_500_000_i64,
        "last_root_post_at": 0,
        "total_msg_count_root": 5
    }))
    .unwrap();
    assert_eq!(
        zero_unmigrated_root.root_activity_timestamp(),
        1_735_000_500_000
    );
}
#[test]
fn unauthorized_and_retryable_errors_are_classified() {
    assert!(ApiError::Unauthorized.is_unauthorized());
    assert!(
        !ApiError::Server {
            status: StatusCode::FORBIDDEN,
            message: "forbidden".to_owned(),
        }
        .is_unauthorized()
    );
    assert!(
        ApiError::RateLimited {
            retry_after: Some(3)
        }
        .is_retryable()
    );
    assert!(
        !ApiError::RateLimited {
            retry_after: Some(31)
        }
        .is_retryable()
    );
    assert!(
        ApiError::Server {
            status: StatusCode::BAD_GATEWAY,
            message: "bad gateway".to_owned(),
        }
        .is_retryable()
    );
    assert!(
        !ApiError::Server {
            status: StatusCode::BAD_REQUEST,
            message: "bad request".to_owned(),
        }
        .is_retryable()
    );
    assert_eq!(
        ApiError::RateLimited {
            retry_after: Some(7)
        }
        .retry_delay(),
        Some(Duration::from_secs(7))
    );
}
#[test]
fn parses_posted_websocket_event_from_string_payload() {
    let event = serde_json::json!({
        "event": "posted",
        "data": {
            "post": serde_json::json!({
                "id": "post-id",
                "user_id": "user-id",
                "channel_id": "channel-id",
                "message": "hello",
                "create_at": 123
            }).to_string()
        }
    });
    let parsed = parse_realtime_event(&event.to_string()).unwrap();
    let RealtimeEvent::Posted(post) = parsed else {
        panic!("expected posted event");
    };
    assert_eq!(post.id, "post-id");
    assert_eq!(post.channel_id, "channel-id");
}
#[test]
fn attachment_ts_ignores_unexpected_types_without_dropping_attachments() {
    let props: PostProps = serde_json::from_value(serde_json::json!({
        "attachments": [{ "text": "hello", "ts": true }]
    }))
    .unwrap();
    assert_eq!(props.attachments.len(), 1);
    assert_eq!(props.attachments[0].text.as_str(), "hello");
    assert!(props.attachments[0].ts.is_none());
}

#[test]
fn post_username_is_read_from_json() {
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post-id",
        "user_id": "user-id",
        "message": "hello",
        "create_at": 123,
        "username": "Alice"
    }))
    .unwrap();
    assert_eq!(post.username, "Alice");
}
#[test]
fn posted_event_uses_sender_name_when_post_has_no_username() {
    let event = serde_json::json!({
        "event": "posted",
        "data": {
            "sender_name": "@alice",
            "post": serde_json::json!({
                "id": "post-id",
                "user_id": "user-id",
                "message": "hello",
                "create_at": 123
            }).to_string()
        }
    });
    let parsed = parse_realtime_event(&event.to_string()).unwrap();
    let RealtimeEvent::Posted(post) = parsed else {
        panic!("expected posted event");
    };
    assert_eq!(post.username, "alice");
}
#[test]
fn post_username_from_json_wins_over_sender_name() {
    let event = serde_json::json!({
        "event": "posted",
        "data": {
            "sender_name": "@server-name",
            "post": {
                "id": "post-id",
                "user_id": "user-id",
                "message": "hello",
                "create_at": 123,
                "username": "JSON name"
            }
        }
    });
    let parsed = parse_realtime_event(&event.to_string()).unwrap();
    let RealtimeEvent::Posted(post) = parsed else {
        panic!("expected posted event");
    };
    assert_eq!(post.username, "JSON name");
}
#[test]
fn parses_posted_websocket_event_from_object_payload() {
    let event = serde_json::json!({
        "event": "posted",
        "data": {
            "post": {
                "id": "post-id",
                "user_id": "user-id",
                "message": "hello",
                "create_at": 123
            }
        }
    });
    let parsed = parse_realtime_event(&event.to_string()).unwrap();
    assert!(matches!(parsed, RealtimeEvent::Posted(_)));
}
#[test]
fn parses_post_edited_and_deleted_events() {
    let edited = serde_json::json!({
        "event": "post_edited",
        "data": { "post": serde_json::json!({
            "id": "post-id",
            "user_id": "user-id",
            "channel_id": "channel-id",
            "message": "edited",
            "create_at": 1,
            "edit_at": 2
        }).to_string() }
    });
    let Some(RealtimeEvent::PostEdited(post)) = parse_realtime_event(&edited.to_string()) else {
        panic!("expected an edited post event");
    };
    assert_eq!(post.message, "edited");
    assert_eq!(post.edit_at, 2);
    let deleted = serde_json::json!({
        "event": "post_deleted",
        "data": { "post_id": "post-id", "channel_id": "channel-id" }
    });
    assert_eq!(
        parse_realtime_event(&deleted.to_string()),
        Some(RealtimeEvent::PostDeleted {
            post_id: "post-id".to_owned(),
            channel_id: "channel-id".to_owned(),
            root_id: None
        })
    );
}
#[test]
fn parses_navigation_and_membership_events() {
    let direct = serde_json::json!({
        "event": "direct_added",
        "data": { "channel_id": "channel-id" }
    });
    assert_eq!(
        parse_realtime_event(&direct.to_string()),
        Some(RealtimeEvent::ChannelsChanged)
    );
    let added = serde_json::json!({
        "event": "user_added",
        "data": { "user_id": "user-id", "channel_id": "channel-id" }
    });
    assert_eq!(
        parse_realtime_event(&added.to_string()),
        Some(RealtimeEvent::UserAdded {
            user_id: "user-id".to_owned()
        })
    );
    let removed = serde_json::json!({
        "event": "user_removed",
        "data": { "user_id": "user-id", "channel_id": "channel-id" }
    });
    assert_eq!(
        parse_realtime_event(&removed.to_string()),
        Some(RealtimeEvent::UserRemoved {
            user_id: "user-id".to_owned()
        })
    );
}
#[test]
fn parses_post_file_attachments() {
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post-id",
        "user_id": "user-id",
        "channel_id": "channel-id",
        "message": "",
        "create_at": 123,
        "file_ids": ["file-id"],
        "metadata": {
            "files": [{
                "id": "file-id",
                "name": "photo.jpg",
                "extension": "jpg",
                "mime_type": "image/jpeg",
                "size": 12345,
                "width": 800,
                "height": 600
            }]
        }
    }))
    .unwrap();
    assert_eq!(post.file_ids, vec!["file-id".to_owned()]);
    assert_eq!(post.metadata.files.len(), 1);
    let file = &post.metadata.files[0];
    assert_eq!(file.display_name(), "photo.jpg");
    assert!(file.is_displayable_image());
    assert_eq!(file.width, 800);
    assert_eq!(file.height, 600);
}
#[test]
fn post_without_attachments_has_empty_metadata() {
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post-id",
        "user_id": "user-id",
        "message": "hello",
        "create_at": 123
    }))
    .unwrap();
    assert!(post.file_ids.is_empty());
    assert!(post.metadata.files.is_empty());
}
#[test]
fn null_attachment_collections_are_treated_as_empty() {
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post-id",
        "user_id": "user-id",
        "message": "hello",
        "create_at": 123,
        "file_ids": null,
        "metadata": { "files": null }
    }))
    .unwrap();
    assert!(post.file_ids.is_empty());
    assert!(post.metadata.files.is_empty());
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post-id",
        "user_id": "user-id",
        "message": "hello",
        "create_at": 123,
        "metadata": null
    }))
    .unwrap();
    assert!(post.metadata.files.is_empty());
}
#[test]
fn file_attachment_accepts_null_metadata_fields() {
    let file: FileAttachment = serde_json::from_value(serde_json::json!({
        "id": "file",
        "name": null,
        "extension": null,
        "mime_type": null,
        "size": null,
        "width": null,
        "height": null
    }))
    .unwrap();
    assert!(file.name.is_empty());
    assert_eq!(file.size, 0);
    assert_eq!(file.width, 0);
    assert_eq!(file.height, 0);
}

#[test]
fn classifies_only_supported_raster_images() {
    let image = |mime: &str, extension: &str| FileAttachment {
        id: "file".to_owned(),
        name: "file".to_owned(),
        extension: extension.to_owned(),
        mime_type: mime.to_owned(),
        ..FileAttachment::default()
    };
    assert!(image("image/jpeg", "").is_displayable_image());
    assert!(image("image/png; charset=binary", "").is_displayable_image());
    assert!(image("image/gif", "").is_displayable_image());
    assert!(image("image/webp", "").is_displayable_image());
    assert!(image("image/bmp", "").is_displayable_image());
    assert!(image("", "JPG").is_displayable_image());
    assert!(!image("image/svg+xml", "svg").is_displayable_image());
    assert!(!image("application/pdf", "pdf").is_displayable_image());
    assert!(!image("text/plain", "").is_displayable_image());
}
#[test]
fn file_variants_use_expected_endpoints_and_limits() {
    assert_eq!(FileVariant::Preview.path("file"), "files/file/preview");
    assert_eq!(FileVariant::Original.path("file"), "files/file");
    assert_eq!(FileVariant::UserAvatar.path("user"), "users/user/image");
    assert!(FileVariant::Preview.byte_limit() < FileVariant::Original.byte_limit());
}
#[test]
fn preview_errors_are_detected_as_unavailable() {
    assert!(
        ApiError::Server {
            status: StatusCode::BAD_REQUEST,
            message: "no preview".to_owned(),
        }
        .is_preview_unavailable()
    );
    assert!(
        ApiError::Server {
            status: StatusCode::NOT_FOUND,
            message: "missing".to_owned(),
        }
        .is_preview_unavailable()
    );
    assert!(
        !ApiError::Server {
            status: StatusCode::FORBIDDEN,
            message: "denied".to_owned(),
        }
        .is_preview_unavailable()
    );
    assert!(!ApiError::Unauthorized.is_preview_unavailable());
}
#[test]
fn ignores_other_websocket_events() {
    assert!(parse_realtime_event(r#"{"event":"typing","data":{}}"#).is_none());
    assert!(parse_realtime_event(r#"{"event":"hello","data":{}}"#).is_none());
}

#[test]
fn status_change_events_are_parsed_and_unknown_statuses_are_ignored() {
    assert_eq!(
        parse_realtime_event(r#"{"event":"status_change","data":{"user_id":"u1","status":"dnd"}}"#),
        Some(RealtimeEvent::StatusChanged {
            user_id: "u1".to_owned(),
            status: PresenceStatus::Dnd,
        })
    );
    assert_eq!(
        parse_realtime_event(r#"{"event":"status_change","data":{"user_id":"u1","status":"ooo"}}"#),
        Some(RealtimeEvent::StatusChanged {
            user_id: "u1".to_owned(),
            status: PresenceStatus::OutOfOffice,
        })
    );
    assert!(
        parse_realtime_event(
            r#"{"event":"status_change","data":{"user_id":"u1","status":"mystery"}}"#
        )
        .is_none()
    );
    assert!(
        parse_realtime_event(
            r#"{"event":"status_change","data":{"user_id":"","status":"online"}}"#
        )
        .is_none()
    );
    assert_eq!(
        parse_realtime_event(
            r#"{"event":"custom_status_updated","data":{"user_id":"u1","custom_status":"{\"emoji\":\"palm_tree\",\"text\":\"On holiday\",\"expires_at\":\"\"}"}}"#
        ),
        Some(RealtimeEvent::CustomStatusUpdated {
            user_id: "u1".to_owned(),
            custom_status: Some(CustomStatus {
                emoji: "palm_tree".to_owned(),
                text: "On holiday".to_owned(),
                expires_at: String::new(),
            }),
        })
    );
    assert_eq!(
        parse_realtime_event(
            r#"{"event":"custom_status_updated","data":{"user_id":"u1","custom_status":null}}"#
        ),
        Some(RealtimeEvent::CustomStatusUpdated {
            user_id: "u1".to_owned(),
            custom_status: None,
        })
    );
}

#[test]
fn post_metadata_reactions_are_parsed() {
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post-id",
        "user_id": "user-id",
        "message": "hello",
        "create_at": 123,
        "metadata": {
            "reactions": [
                {"user_id": "u1", "post_id": "post-id", "emoji_name": "+1", "create_at": 1},
                {"user_id": "u2", "post_id": "post-id", "emoji_name": "smile"}
            ]
        }
    }))
    .unwrap();
    assert_eq!(post.metadata.reactions.len(), 2);
    assert_eq!(post.metadata.reactions[0].user_id, "u1");
    assert_eq!(post.metadata.reactions[0].emoji_name, "+1");
    assert_eq!(post.metadata.reactions[1].create_at, 0);
}

#[test]
fn post_metadata_accepts_null_reactions() {
    let post: Post = serde_json::from_value(serde_json::json!({
        "id": "post-id",
        "user_id": "user-id",
        "message": "hello",
        "create_at": 123,
        "metadata": {"reactions": null}
    }))
    .unwrap();
    assert!(post.metadata.reactions.is_empty());
}

#[test]
fn parses_custom_emoji_added_websocket_event() {
    let event = serde_json::json!({
        "event": "emoji_added",
        "data": {
            "emoji": serde_json::json!({
                "id": "emoji-id",
                "name": "parrot",
                "creator_id": "user-id"
            }).to_string()
        }
    });
    let Some(RealtimeEvent::CustomEmojiAdded(emoji)) = parse_realtime_event(&event.to_string())
    else {
        panic!("expected emoji_added");
    };
    assert_eq!(emoji.id, "emoji-id");
    assert_eq!(emoji.name, "parrot");
}

#[test]
fn parses_reaction_websocket_events() {
    let added = serde_json::json!({
        "event": "reaction_added",
        "data": {
            "reaction": serde_json::json!({
                "user_id": "u1",
                "post_id": "p1",
                "emoji_name": "smile",
                "create_at": 5
            }).to_string()
        }
    });
    let Some(RealtimeEvent::ReactionAdded(reaction)) = parse_realtime_event(&added.to_string())
    else {
        panic!("expected reaction_added");
    };
    assert_eq!(reaction.user_id, "u1");
    assert_eq!(reaction.post_id, "p1");
    assert_eq!(reaction.emoji_name, "smile");

    let removed = serde_json::json!({
        "event": "reaction_removed",
        "data": {
            "reaction": {"user_id": "u1", "post_id": "p1", "emoji_name": "smile"}
        }
    });
    assert!(matches!(
        parse_realtime_event(&removed.to_string()),
        Some(RealtimeEvent::ReactionRemoved(reaction)) if reaction.emoji_name == "smile"
    ));
}

mod test_server {
    use super::*;
    use crate::mattermost::models::SharedString;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone)]
    pub struct Response {
        pub status: &'static str,
        pub headers: Vec<(&'static str, String)>,
        pub body: Vec<u8>,
        pub chunk_delay: Option<Duration>,
        pub chunk_size: usize,
        pub stall_after: Option<usize>,
    }
    impl Response {
        pub fn ok(body: Vec<u8>) -> Self {
            Self {
                status: "200 OK",
                headers: Vec::new(),
                chunk_size: body.len().max(1),
                chunk_delay: None,
                stall_after: None,
                body,
            }
        }
        pub fn with_status(mut self, status: &'static str) -> Self {
            self.status = status;
            self
        }
        pub fn with_header(mut self, name: &'static str, value: &str) -> Self {
            self.headers.push((name, value.to_owned()));
            self
        }
        pub fn chunked(mut self, chunk_size: usize, delay: Duration) -> Self {
            self.chunk_size = chunk_size.max(1);
            self.chunk_delay = Some(delay);
            self
        }
        pub fn stalled_after(mut self, bytes: usize) -> Self {
            self.stall_after = Some(bytes);
            self
        }
    }

    pub async fn serve(responses: impl IntoIterator<Item = Response>, n: usize) -> String {
        spawn_server(responses, n, None).await
    }

    pub async fn serve_capturing(
        responses: impl IntoIterator<Item = Response>,
        n: usize,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>) {
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let base = spawn_server(responses, n, Some(captured.clone())).await;
        (base, captured)
    }
    async fn spawn_server(
        responses: impl IntoIterator<Item = Response>,
        n: usize,
        captured: Option<std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>>,
    ) -> String {
        let responses = responses.into_iter().collect::<Vec<_>>();
        assert!(responses.len() == n);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for response in responses {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            request.extend_from_slice(&buf[..read]);
                            if request.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }

                if let Some(header_end) = request
                    .windows(4)
                    .position(|window| window == b"\r\n\r\n")
                    .map(|index| index + 4)
                {
                    let head = String::from_utf8_lossy(&request[..header_end]);
                    let expected = head.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    });
                    if let Some(expected) = expected {
                        while request.len() - header_end < expected {
                            match socket.read(&mut buf).await {
                                Ok(0) | Err(_) => break,
                                Ok(read) => request.extend_from_slice(&buf[..read]),
                            }
                        }
                    }
                }
                if let Some(captured) = &captured {
                    captured
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push(request.clone());
                }
                let mut head = format!("HTTP/1.1 {}\r\n", response.status).into_bytes();
                let has_content_length = response
                    .headers
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("content-length"));
                for (name, value) in &response.headers {
                    head.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
                }
                if !has_content_length {
                    head.extend_from_slice(
                        format!("Content-Length: {}\r\n", response.body.len()).as_bytes(),
                    );
                }
                head.extend_from_slice(b"Connection: close\r\n\r\n");
                if socket.write_all(&head).await.is_err() {
                    return;
                }
                let send_until = response.stall_after.unwrap_or(response.body.len());
                let mut written = 0;
                while written < send_until {
                    if let Some(delay) = response.chunk_delay {
                        tokio::time::sleep(delay).await;
                    }
                    let end = (written + response.chunk_size).min(send_until);
                    if socket
                        .write_all(&response.body[written..end])
                        .await
                        .is_err()
                    {
                        return;
                    }
                    written = end;
                }
                if response.stall_after.is_some() {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                }
            }
        });
        format!("http://{addr}")
    }

    fn test_client(base: &str, timeouts: Timeouts) -> ApiClient {
        let url = Url::parse(&format!("{base}/api/v4/")).unwrap();
        ApiClient::for_test(url, timeouts)
            .unwrap()
            .with_user_id_for_test("me")
            .with_token_for_test("token")
    }
    fn fast_timeouts() -> Timeouts {
        Timeouts {
            connect: Duration::from_secs(5),
            read: Duration::from_secs(5),
            request: Duration::from_secs(5),
            preview_total: Duration::from_secs(5),
            original_total: Duration::from_secs(5),
            upload_total: Duration::from_secs(5),
        }
    }
    #[tokio::test]
    async fn download_file_streams_longer_than_the_json_request_timeout() {
        let body = vec![b'x'; 8];
        let base = serve(
            [Response::ok(body.clone()).chunked(1, Duration::from_millis(50))],
            1,
        )
        .await;
        let client = test_client(
            &base,
            Timeouts {
                request: Duration::from_millis(200),
                ..fast_timeouts()
            },
        );
        let mut out = Vec::new();
        let written = client
            .download_file("file-id", &mut out, 1024)
            .await
            .unwrap();
        assert_eq!(written, 8);
        assert_eq!(out, body);
    }
    #[tokio::test]
    async fn user_profile_fetches_profile_and_presence_in_parallel() {
        let (base, captured) = serve_capturing(
            [
                Response::ok(
                    serde_json::json!({
                        "id": "u1",
                        "username": "alice",
                        "first_name": "Alice",
                        "last_name": "Example"
                    })
                    .to_string()
                    .into_bytes(),
                ),
                Response::ok(
                    serde_json::json!({"status": "online", "manual": false})
                        .to_string()
                        .into_bytes(),
                ),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let profile = client.user_profile("u1").await.unwrap();

        assert_eq!(profile.id, "u1");
        assert_eq!(profile.author_name, "Alice Example");
        assert_eq!(profile.status.unwrap().status, "online");
        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let targets = requests
            .iter()
            .filter_map(|request| {
                let request = String::from_utf8_lossy(request);
                request
                    .lines()
                    .next()?
                    .split_whitespace()
                    .nth(1)
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>();
        assert!(targets.iter().any(|target| target == "/api/v4/users/u1"));
        assert!(
            targets
                .iter()
                .any(|target| target == "/api/v4/users/u1/status")
        );
    }

    #[tokio::test]
    async fn user_statuses_posts_unique_ids_and_maps_presence() {
        let (base, captured) = serve_capturing(
            [Response::ok(
                serde_json::json!([
                    {"user_id": "u1", "status": "online"},
                    {"user_id": "u2", "status": "ooo"},
                    {"user_id": "u3", "status": "weird"},
                ])
                .to_string()
                .into_bytes(),
            )],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let ids = vec![
            "u1".to_owned(),
            "u2".to_owned(),
            "u1".to_owned(),
            String::new(),
        ];
        let mut statuses = client.user_statuses(&ids).await.unwrap();
        statuses.sort_by(|first, second| first.0.cmp(&second.0));
        assert_eq!(
            statuses,
            vec![
                ("u1".to_owned(), PresenceStatus::Online),
                ("u2".to_owned(), PresenceStatus::OutOfOffice),
            ]
        );
        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        let mut lines = request.lines();
        assert_eq!(
            lines.next().unwrap().split_whitespace().nth(1),
            Some("/api/v4/users/status/ids")
        );
        assert!(
            request
                .to_ascii_lowercase()
                .starts_with("post /api/v4/users/status/ids")
        );
        let body = request.split("\r\n\r\n").nth(1).unwrap();
        let mut body: Vec<String> = serde_json::from_str(body).unwrap();
        body.sort();
        assert_eq!(body, vec!["u1".to_owned(), "u2".to_owned()]);
    }

    #[tokio::test]
    async fn user_custom_statuses_loads_users_and_parses_props() {
        let (base, captured) = serve_capturing(
            [Response::ok(
                serde_json::json!([
                    {
                        "id": "u1",
                        "username": "alice",
                        "props": {
                            "customStatus": "{\"emoji\":\"palm_tree\",\"text\":\"On holiday\",\"expires_at\":\"2999-01-01T00:00:00Z\"}"
                        }
                    },
                    {
                        "id": "u2",
                        "username": "bob",
                        "props": {}
                    }
                ])
                .to_string()
                .into_bytes(),
            )],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let mut statuses = client
            .user_custom_statuses(&["u1".to_owned(), "u2".to_owned(), "u1".to_owned()])
            .await
            .unwrap();
        statuses.sort_by(|first, second| first.0.cmp(&second.0));
        assert_eq!(statuses.len(), 2);
        let first = statuses[0].1.as_ref().expect("u1 has a custom status");
        assert_eq!(first.emoji, "palm_tree");
        assert_eq!(first.text, "On holiday");
        assert!(statuses[1].1.is_none());
        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.starts_with("POST /api/v4/users/ids"));
        let body = request.split("\r\n\r\n").nth(1).unwrap();
        let mut body: Vec<String> = serde_json::from_str(body).unwrap();
        body.sort();
        assert_eq!(body, vec!["u1".to_owned(), "u2".to_owned()]);
    }

    #[tokio::test]
    async fn own_status_loads_presence_deadline_and_custom_status() {
        let (base, captured) = serve_capturing(
            [
                Response::ok(
                    serde_json::json!({
                        "user_id": "me",
                        "status": "dnd",
                        "manual": true,
                        "dnd_end_time": 1_800_000_000
                    })
                    .to_string()
                    .into_bytes(),
                ),
                Response::ok(
                    serde_json::json!({
                        "id": "me",
                        "username": "alice",
                        "props": {
                            "customStatus": "{\"emoji\":\"palm_tree\",\"text\":\"On holiday\",\"expires_at\":\"\"}"
                        }
                    })
                    .to_string()
                    .into_bytes(),
                ),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let status = client.own_status().await.unwrap();
        assert_eq!(status.presence, PresenceStatus::Dnd);
        assert_eq!(status.dnd_end_time, 1_800_000_000);
        assert_eq!(status.custom_status.unwrap().text, "On holiday");
        let requests = captured.lock().unwrap();
        let request_lines = requests
            .iter()
            .map(|request| {
                String::from_utf8_lossy(request)
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert!(
            request_lines
                .iter()
                .any(|line| line == "GET /api/v4/users/me/status HTTP/1.1")
        );
        assert!(
            request_lines
                .iter()
                .any(|line| line == "GET /api/v4/users/me HTTP/1.1")
        );
    }

    #[tokio::test]
    async fn set_own_status_puts_status_and_dnd_deadline() {
        let (base, captured) = serve_capturing(
            [Response::ok(
                serde_json::json!({
                    "user_id": "me",
                    "status": "dnd",
                    "dnd_end_time": 1_800_000_000
                })
                .to_string()
                .into_bytes(),
            )],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let updated = client.set_own_status("dnd", 1_800_000_000).await.unwrap();
        assert_eq!(updated, (PresenceStatus::Dnd, 1_800_000_000));
        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.starts_with("PUT /api/v4/users/me/status HTTP/1.1"));
        let body: serde_json::Value =
            serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["user_id"], "me");
        assert_eq!(body["status"], "dnd");
        assert_eq!(body["dnd_end_time"], 1_800_000_000_i64);
    }

    #[tokio::test]
    async fn custom_status_update_sends_optional_expiration_and_clear_deletes() {
        let (base, captured) = serve_capturing(
            [Response::ok(b"{}".to_vec()), Response::ok(b"{}".to_vec())],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        client
            .set_own_custom_status("palm_tree", "On holiday", Some("2999-01-01T00:00:00Z"))
            .await
            .unwrap();
        client.clear_own_custom_status().await.unwrap();
        let requests = captured.lock().unwrap();
        let put = String::from_utf8_lossy(&requests[0]);
        assert!(put.starts_with("PUT /api/v4/users/me/status/custom HTTP/1.1"));
        let body: serde_json::Value =
            serde_json::from_str(put.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["emoji"], "palm_tree");
        assert_eq!(body["text"], "On holiday");
        assert_eq!(body["duration"], "date_and_time");
        assert_eq!(body["expires_at"], "2999-01-01T00:00:00Z");
        let delete = String::from_utf8_lossy(&requests[1]);
        assert!(delete.starts_with("DELETE /api/v4/users/me/status/custom HTTP/1.1"));
    }

    #[tokio::test]
    async fn user_custom_statuses_skips_the_request_for_no_ids() {
        let base = serve([], 0).await;
        let client = test_client(&base, fast_timeouts());
        assert!(client.user_custom_statuses(&[]).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn user_statuses_skips_the_request_for_no_ids() {
        let base = serve([], 0).await;
        let client = test_client(&base, fast_timeouts());
        assert!(client.user_statuses(&[]).await.unwrap().is_empty());
        assert!(
            client
                .user_statuses(&["".to_owned()])
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn user_profile_keeps_identity_when_presence_is_unavailable() {
        let base = serve(
            [
                Response::ok(
                    serde_json::json!({"id": "u1", "username": "alice"})
                        .to_string()
                        .into_bytes(),
                ),
                Response::ok(Vec::new()).with_status("404 Not Found"),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let profile = client.user_profile("u1").await.unwrap();
        assert_eq!(profile.username, "alice");
        assert!(profile.status.is_none());
    }

    #[tokio::test]
    async fn user_profile_does_not_hide_expired_session_on_presence_request() {
        let base = serve(
            [
                Response::ok(
                    serde_json::json!({"id": "u1", "username": "alice"})
                        .to_string()
                        .into_bytes(),
                ),
                Response::ok(Vec::new()).with_status("401 Unauthorized"),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        assert!(matches!(
            client.user_profile("u1").await,
            Err(ApiError::Unauthorized)
        ));
    }

    #[tokio::test]
    async fn direct_channel_posts_both_user_ids_to_mattermost() {
        let channel = serde_json::json!({
            "id": "dm-channel",
            "name": "aaa__me",
            "display_name": "Alice Example",
            "type": "D"
        })
        .to_string();
        let (base, captured) = serve_capturing([Response::ok(channel.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());

        let channel = client.direct_channel("aaa").await.unwrap();
        assert_eq!(channel.id, "dm-channel");
        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.starts_with("POST /api/v4/channels/direct "));
        let body = request.split_once("\r\n\r\n").unwrap().1;
        let user_ids: Vec<String> = serde_json::from_str(body).unwrap();

        assert_eq!(user_ids, ["aaa", "me"]);
    }

    #[tokio::test]
    async fn direct_channel_title_uses_full_name_not_nickname() {
        let channels = serde_json::json!([{
            "id": "dm",
            "name": "me__peer",
            "type": "D"
        }])
        .to_string();
        let users = serde_json::json!([{
            "id": "peer",
            "username": "peerlogin",
            "nickname": "Pee",
            "first_name": "Peer",
            "last_name": "Example"
        }])
        .to_string();
        let base = serve(
            [
                Response::ok(channels.into_bytes()),
                Response::ok(users.into_bytes()),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let channels = client.direct_channels().await.unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].peer_name.as_deref(), Some("Peer Example"));
    }

    #[tokio::test]
    async fn json_calls_still_have_a_whole_request_bound() {
        let body = vec![b'x'; 8];
        let base = serve(
            [Response::ok(body).chunked(1, Duration::from_millis(50))],
            1,
        )
        .await;
        let client = test_client(
            &base,
            Timeouts {
                request: Duration::from_millis(100),
                ..fast_timeouts()
            },
        );
        let result: Result<Vec<u8>, ApiError> = client.get_json("files/info", &[]).await;
        assert!(matches!(result, Err(ApiError::Network(_))));
    }
    #[tokio::test]
    async fn download_file_fails_when_the_server_stalls() {
        let base = serve(
            [Response::ok(vec![b'y'; 4])
                .chunked(2, Duration::ZERO)
                .stalled_after(2)],
            1,
        )
        .await;
        let client = test_client(
            &base,
            Timeouts {
                read: Duration::from_millis(150),
                ..fast_timeouts()
            },
        );
        let mut out = Vec::new();
        let result = client.download_file("file-id", &mut out, 1024).await;
        assert!(matches!(result, Err(ApiError::Network(_))));
    }
    #[tokio::test]
    async fn file_bytes_retries_on_server_errors() {
        let base = serve(
            [
                Response::ok(Vec::new()).with_status("503 Service Unavailable"),
                Response::ok(vec![1, 2, 3]),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let bytes = client
            .file_bytes("file-id", FileVariant::Preview)
            .await
            .unwrap();
        assert_eq!(bytes, vec![1, 2, 3]);
    }
    #[tokio::test]
    async fn rate_limit_honours_retry_after() {
        let base = serve(
            [
                Response::ok(Vec::new())
                    .with_status("429 Too Many Requests")
                    .with_header("Retry-After", "0"),
                Response::ok(vec![7]),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let bytes = client
            .file_bytes("file-id", FileVariant::Preview)
            .await
            .unwrap();
        assert_eq!(bytes, vec![7]);
    }
    #[tokio::test]
    async fn oversized_content_length_is_rejected_without_reading() {
        let base = serve(
            [Response::ok(Vec::new()).with_header("Content-Length", "2048")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let mut out = Vec::new();
        let result = client.download_file("file-id", &mut out, 1024).await;
        assert!(matches!(
            result,
            Err(ApiError::AttachmentTooLarge { limit: 1024 })
        ));
    }
    #[tokio::test]
    async fn downloads_do_not_consume_json_request_permits() {
        let base = serve([Response::ok(vec![9, 9])], 1).await;
        let client = test_client(&base, fast_timeouts());

        let rate_limit = client.rate_limit.clone();
        let held = rate_limit
            .acquire_many(MAX_CONCURRENT_REQUESTS as u32)
            .await
            .unwrap();
        let mut out = Vec::new();
        let written = client
            .download_file("file-id", &mut out, 1024)
            .await
            .unwrap();
        assert_eq!(written, 2);
        drop(held);
    }
    #[tokio::test]
    async fn login_maps_401_to_invalid_credentials() {
        let base = serve(
            [Response::ok(Vec::new()).with_status("401 Unauthorized")],
            1,
        )
        .await;
        let url = Url::parse(&format!("{base}/api/v4/")).unwrap();
        let mut client = ApiClient::for_test(url, fast_timeouts()).unwrap();
        let result = client.login("alice", "wrong").await;
        assert!(matches!(result, Err(ApiError::InvalidCredentials)));
    }
    #[tokio::test]
    async fn other_endpoint_401_is_unauthorized_not_invalid_credentials() {
        let base = serve(
            [Response::ok(Vec::new()).with_status("401 Unauthorized")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let result: Result<serde_json::Value, ApiError> = client.get_json("teams", &[]).await;
        assert!(matches!(result, Err(ApiError::Unauthorized)));
    }
    #[tokio::test]
    async fn generated_user_avatar_is_treated_as_missing() {
        let base = serve([Response::ok(vec![1, 2, 3])], 1).await;
        let client = test_client(&base, fast_timeouts());
        assert_eq!(client.user_avatar_bytes("user").await.unwrap(), None);
    }

    #[tokio::test]
    async fn stored_default_avatar_is_treated_as_missing() {
        for etag in ["0", "\"0\"", "W/\"0\""] {
            let base = serve([Response::ok(vec![1, 2, 3]).with_header("ETag", etag)], 1).await;
            let client = test_client(&base, fast_timeouts());
            assert_eq!(
                client.user_avatar_bytes("user").await.unwrap(),
                None,
                "ETag {etag:?} must be treated as the generated default"
            );
        }
    }

    #[tokio::test]
    async fn custom_user_avatar_returns_bytes_when_etag_is_present() {
        for etag in ["123", "\"123\"", "W/\"123\""] {
            let base = serve([Response::ok(vec![1, 2, 3]).with_header("ETag", etag)], 1).await;
            let client = test_client(&base, fast_timeouts());
            assert_eq!(
                client.user_avatar_bytes("user").await.unwrap(),
                Some(vec![1, 2, 3]),
                "ETag {etag:?} must be treated as a custom avatar"
            );
        }
    }

    #[tokio::test]
    async fn missing_user_avatar_returns_none() {
        let base = serve([Response::ok(Vec::new()).with_status("404 Not Found")], 1).await;
        let client = test_client(&base, fast_timeouts());
        assert_eq!(client.user_avatar_bytes("user").await.unwrap(), None);
    }

    #[tokio::test]
    async fn oversized_json_body_is_rejected_without_reading() {
        let base = serve(
            [Response::ok(Vec::new()).with_header("Content-Length", "40000000")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let result: Result<serde_json::Value, ApiError> = client.get_json("teams", &[]).await;
        assert!(matches!(
            result,
            Err(ApiError::ResponseTooLarge { limit }) if limit == JSON_BODY_LIMIT
        ));
    }
    #[tokio::test]
    async fn resolve_users_caches_names_and_refetches_expired_ones() {
        let user_json = serde_json::json!([{
            "id": "u1",
            "username": "alice",
            "nickname": "",
            "first_name": "New",
            "last_name": "Name"
        }])
        .to_string();
        let base = serve([Response::ok(user_json.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client.user_names.lock().unwrap().display.insert(
            "u1".to_owned(),
            (
                "Old".into(),
                Instant::now() - USER_NAME_TTL - Duration::from_secs(1),
            ),
        );
        client
            .resolve_users(&HashSet::from(["u1".to_owned()]))
            .await
            .unwrap();
        {
            let names = lock_unpoisoned(&client.user_names);
            assert_eq!(
                names.display.get("u1").map(|(name, _)| name.as_str()),
                Some("New Name")
            );
        }

        client
            .resolve_users(&HashSet::from(["u1".to_owned()]))
            .await
            .unwrap();
        let names = lock_unpoisoned(&client.user_names);
        assert_eq!(
            names.display.get("u1").map(|(name, _)| name.as_str()),
            Some("New Name")
        );
    }

    #[tokio::test]
    async fn hydrated_message_uses_full_name_over_server_post_username() {
        let user_json = serde_json::json!([{
            "id": "u1",
            "username": "alice-login",
            "nickname": "Ali",
            "first_name": "Alice",
            "last_name": "Example"
        }])
        .to_string();
        let base = serve([Response::ok(user_json.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());
        let mut post = test_post("u1", 1, "", "");
        post.username = "@server-provided-name".into();

        let hydrated = client.hydrate_post(post).await.unwrap();
        assert_eq!(hydrated.username, "Alice Example");
    }

    #[tokio::test]
    async fn message_author_cache_uses_username_when_full_name_is_missing() {
        let user_json = serde_json::json!([{
            "id": "u1",
            "username": "alice-login",
            "nickname": "Ali"
        }])
        .to_string();
        let base = serve([Response::ok(user_json.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());
        let mut post = test_post("u1", 1, "", "");
        post.username = "server-name".into();

        let hydrated = client.hydrate_post(post).await.unwrap();
        assert_eq!(hydrated.username, "alice-login");
    }

    #[tokio::test]
    async fn mention_users_loads_channel_members_and_profile_fields() {
        let members = serde_json::json!([
            {"user_id":"u2"},
            {"user_id":"me"}
        ])
        .to_string();
        let profiles = serde_json::json!([
            {"id":"me","username":"current","nickname":"","first_name":"Current","last_name":"User"},
            {"id":"u2","username":"alice","nickname":"Ali","first_name":"Alice","last_name":"Example"}
        ])
        .to_string();
        let (base, requests) = serve_capturing(
            [
                Response::ok(members.into_bytes()),
                Response::ok(profiles.into_bytes()),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let users = client.mention_users("channel", None).await.unwrap();
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].username, "alice");
        assert_eq!(users[0].display_name, "Alice Example");
        assert_eq!(users[0].first_name, "Alice");
        assert_eq!(users[1].username, "current");
        let requests = requests.lock().unwrap();
        assert!(String::from_utf8_lossy(&requests[0]).contains("page=0&per_page=200"));
        assert!(String::from_utf8_lossy(&requests[1]).starts_with("POST /api/v4/users/ids"));
    }

    #[tokio::test]
    async fn mention_users_skip_deactivated_accounts() {
        let members = serde_json::json!([
            {"user_id":"u2"},
            {"user_id":"u3"},
            {"user_id":"me"}
        ])
        .to_string();
        let profiles = serde_json::json!([
            {"id":"me","username":"current","first_name":"Current","last_name":"User","delete_at":0},
            {"id":"u2","username":"gone","first_name":"Gone","last_name":"User","delete_at":1700000000000i64},
            {"id":"u3","username":"alice","first_name":"Alice","last_name":"Example","delete_at":0}
        ])
        .to_string();
        let (base, _) = serve_capturing(
            [
                Response::ok(members.into_bytes()),
                Response::ok(profiles.into_bytes()),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let users = client.mention_users("channel", None).await.unwrap();
        assert_eq!(users.len(), 2);
        assert!(users.iter().all(|user| user.username != "gone"));
        assert!(users.iter().any(|user| user.username == "alice"));
    }

    #[test]
    fn user_profile_combines_identity_presence_and_custom_status() {
        let user: User = serde_json::from_value(serde_json::json!({
            "id": "u1",
            "username": "alice",
            "first_name": "Alice",
            "last_name": "Example",
            "nickname": "Ali",
            "position": "Engineer",
            "email": "alice@example.org",
            "locale": "en",
            "roles": "system_user system_admin",
            "auth_service": "ldap",
            "create_at": 1_700_000_000_000i64,
            "update_at": 1_700_000_100_000i64,
            "delete_at": 0,
            "timezone": {
                "useAutomaticTimezone": "true",
                "manualTimezone": "Europe/Berlin",
                "automaticTimezone": "Europe/Paris"
            },
            "props": {
                "customStatus": "{\"emoji\":\"calendar\",\"text\":\"In a meeting\",\"expires_at\":\"2999-01-01T00:00:00Z\"}"
            }
        }))
        .unwrap();
        let status: UserStatus = serde_json::from_value(serde_json::json!({
            "user_id": "u1",
            "status": "dnd",
            "manual": true,
            "last_activity_at": 1_700_000_200_000i64,
            "dnd_end_time": 1_700_000_300i64
        }))
        .unwrap();

        let profile = user.into_user_profile(Some(status));
        assert_eq!(profile.author_name, "Alice Example");
        assert_eq!(profile.full_name(), "Alice Example");
        assert_eq!(profile.position, "Engineer");
        assert_eq!(profile.email, "alice@example.org");
        assert_eq!(profile.timezone, "Europe/Paris");
        let custom = profile.custom_status.unwrap();
        assert_eq!(custom.emoji, "calendar");
        assert_eq!(custom.text, "In a meeting");
        let presence = profile.status.unwrap();
        assert_eq!(presence.status, "dnd");
        assert!(presence.manual);
        assert_eq!(presence.last_activity_at, 1_700_000_200_000);
        assert_eq!(presence.dnd_end_time, 1_700_000_300);
    }

    #[test]
    fn user_profile_uses_manual_timezone_and_skips_empty_custom_status() {
        let user: User = serde_json::from_value(serde_json::json!({
            "id": "u1",
            "username": "alice",
            "timezone": {
                "useAutomaticTimezone": "false",
                "manualTimezone": "Europe/Berlin",
                "automaticTimezone": "Europe/Paris"
            },
            "props": {"customStatus": "{\"emoji\":\"\",\"text\":\"\"}"}
        }))
        .unwrap();

        let profile = user.into_user_profile(None);
        assert_eq!(profile.timezone, "Europe/Berlin");
        assert!(profile.status.is_none());
        assert!(profile.custom_status.is_none());
        assert_eq!(profile.full_name(), "");
    }

    #[test]
    fn message_author_name_prefers_full_name_then_username_then_nickname() {
        let user: User = serde_json::from_value(serde_json::json!({
            "id": "u1",
            "username": "alice-login",
            "nickname": "Ali",
            "first_name": " Alice ",
            "last_name": "Example "
        }))
        .unwrap();
        assert_eq!(user.message_author_name(), "Alice Example");

        let user: User = serde_json::from_value(serde_json::json!({
            "id": "u1",
            "username": " alice-login ",
            "nickname": "Ali"
        }))
        .unwrap();
        assert_eq!(user.message_author_name(), "alice-login");

        let user: User = serde_json::from_value(serde_json::json!({
            "id": "u1",
            "nickname": " Ali "
        }))
        .unwrap();
        assert_eq!(user.message_author_name(), "Ali");

        let user: User = serde_json::from_value(serde_json::json!({
            "id": "u1",
            "first_name": "Alice",
            "username": "alice-login",
            "nickname": "Ali"
        }))
        .unwrap();
        assert_eq!(user.message_author_name(), "Alice");

        let user: User = serde_json::from_value(serde_json::json!({"id": "u1"})).unwrap();
        assert_eq!(user.message_author_name(), "Unknown user");
    }

    #[tokio::test]
    async fn mention_users_uses_dm_peer_without_requesting_channel_members() {
        let profiles = serde_json::json!([
            {"id":"peer","username":"alice","nickname":"","first_name":"Alice","last_name":""},
            {"id":"me","username":"current","nickname":"","first_name":"Current","last_name":"User"}
        ])
        .to_string();
        let base = serve([Response::ok(profiles.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());
        let users = client.mention_users("dm", Some("peer")).await.unwrap();
        let mut ids = users
            .iter()
            .map(|user| user.id.as_str())
            .collect::<Vec<_>>();
        ids.sort_unstable();
        assert_eq!(ids, ["me", "peer"]);
    }
    #[test]
    fn trim_user_names_drops_expired_and_oldest_entries() {
        use std::collections::HashMap;

        let mut names: HashMap<String, (SharedString, Instant)> = HashMap::new();

        names.insert(
            "expired".to_owned(),
            (
                "Expired".into(),
                Instant::now() - USER_NAME_TTL - Duration::from_secs(1),
            ),
        );
        trim_user_names(&mut names);
        assert!(names.is_empty());

        let base = Instant::now() - Duration::from_secs(60);
        for index in 0..(MAX_CACHED_USER_NAMES + 5) {
            names.insert(
                format!("u{index}"),
                (
                    format!("name{index}").into(),
                    base + Duration::from_millis(index as u64),
                ),
            );
        }
        trim_user_names(&mut names);
        assert_eq!(names.len(), MAX_CACHED_USER_NAMES);

        assert!(!names.contains_key("u0"));
        assert!(names.contains_key(&format!("u{}", MAX_CACHED_USER_NAMES + 4)));
    }
    fn upload_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mmzero-upload-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[tokio::test]
    async fn upload_files_sends_multipart_and_returns_ids_in_order() {
        let dir = upload_dir("multipart");
        let first = dir.join("a.txt");
        let second = dir.join("b.txt");
        std::fs::write(&first, b"alpha").unwrap();
        std::fs::write(&second, b"beta").unwrap();

        let response = serde_json::json!({
            "client_ids": ["", ""],
            "file_infos": [{"id": "id-a"}, {"id": "id-b"}],
        })
        .to_string();
        let (base, captured) = serve_capturing(
            [Response::ok(response.into_bytes()).with_status("201 Created")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let ids = client
            .upload_files("channel-id", &[first.clone(), second.clone()])
            .await
            .unwrap();
        assert_eq!(ids, vec!["id-a".to_owned(), "id-b".to_owned()]);

        let requests = captured
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.contains("name=\"channel_id\""));
        assert!(request.contains("channel-id"));
        assert!(request.contains("name=\"files\""));
        assert!(request.contains("filename=\"a.txt\""));
        assert!(request.contains("alpha"));
        assert!(request.contains("filename=\"b.txt\""));
        assert!(request.contains("beta"));

        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[tokio::test]
    async fn upload_files_rejects_incomplete_responses_and_directories() {
        let dir = upload_dir("reject");
        let first = dir.join("a.txt");
        let second = dir.join("b.txt");
        std::fs::write(&first, b"alpha").unwrap();
        std::fs::write(&second, b"beta").unwrap();

        let response = serde_json::json!({"file_infos": [{"id": "id-a"}]}).to_string();
        let base = serve(
            [Response::ok(response.into_bytes()).with_status("201 Created")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        let result = client
            .upload_files("channel-id", &[first.clone(), second.clone()])
            .await;
        assert!(matches!(result, Err(ApiError::InvalidUploadResponse)));

        let result = client
            .upload_files("channel-id", std::slice::from_ref(&dir))
            .await;
        assert!(matches!(result, Err(ApiError::LocalIo(_))));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn create_channel_posts_team_name_display_and_privacy() {
        let body = serde_json::json!({
            "id": "new-channel",
            "name": "project-alpha",
            "display_name": "Project Alpha",
            "type": "P"
        })
        .to_string();
        let (base, captured) = serve_capturing(
            [Response::ok(body.into_bytes()).with_status("201 Created")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let channel = client
            .create_channel("team-1", "project-alpha", "Project Alpha", "P")
            .await
            .unwrap();
        assert_eq!(channel.id, "new-channel");
        assert_eq!(channel.channel_type, "P");

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.starts_with("POST /api/v4/channels "));
        let body = request.split_once("\r\n\r\n").unwrap().1;
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["team_id"], "team-1");
        assert_eq!(body["name"], "project-alpha");
        assert_eq!(body["display_name"], "Project Alpha");
        assert_eq!(body["type"], "P");
    }

    #[tokio::test]
    async fn create_channel_reports_forbidden_without_hiding_the_server_message() {
        let body = serde_json::json!({"message": "You do not have the appropriate permissions."})
            .to_string();
        let base = serve(
            [Response::ok(body.into_bytes()).with_status("403 Forbidden")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let result = client
            .create_channel("team-1", "project-alpha", "Project Alpha", "O")
            .await;
        assert!(matches!(
            result,
            Err(ApiError::Server { status, message })
                if status == StatusCode::FORBIDDEN && message.contains("permissions")
        ));
    }

    #[tokio::test]
    async fn team_users_page_requests_active_team_members_and_maps_profiles() {
        let body = serde_json::json!([
            {
                "id": "u1",
                "username": "alice",
                "nickname": "Ali",
                "first_name": "Alice",
                "last_name": "Example"
            },
            {
                "id": "u2",
                "username": "",
                "first_name": "No",
                "last_name": "Login"
            }
        ])
        .to_string();
        let (base, captured) = serve_capturing([Response::ok(body.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());

        let users = client.team_users_page("team-1", 0, 100).await.unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].full_name(), "Alice Example");

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.starts_with("GET /api/v4/users?"));
        assert!(request.contains("in_team=team-1"));
        assert!(request.contains("active=true"));
        assert!(request.contains("page=0"));
        assert!(request.contains("per_page=100"));
    }

    #[tokio::test]
    async fn search_users_posts_term_team_and_limit() {
        let body = serde_json::json!([{
            "id": "u1",
            "username": "alice",
            "nickname": "Ali",
            "first_name": "Alice",
            "last_name": "Example"
        }])
        .to_string();
        let (base, captured) = serve_capturing([Response::ok(body.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());

        let users = client
            .search_users("alice example", "team-1", 100)
            .await
            .unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].full_name(), "Alice Example");

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.starts_with("POST /api/v4/users/search "));
        let body = request.split_once("\r\n\r\n").unwrap().1;
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["term"], "alice example");
        assert_eq!(body["team_id"], "team-1");
        assert_eq!(body["limit"], 100);
    }

    #[tokio::test]
    async fn search_users_can_request_one_more_than_the_page_size() {
        let (base, captured) = serve_capturing([Response::ok(b"[]".to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client.search_users("alice", "team-1", 101).await.unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        let body = request.split_once("\r\n\r\n").unwrap().1;
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["limit"], 101);
    }

    #[tokio::test]
    async fn multi_word_user_search_queries_each_token_and_merges_unique_users() {
        let first = serde_json::json!([{
            "id": "u1",
            "username": "alice",
            "nickname": "Ali",
            "first_name": "Alice",
            "last_name": "Example"
        }])
        .to_string();
        let second = serde_json::json!([
            {
                "id": "u1",
                "username": "alice",
                "nickname": "Ali",
                "first_name": "Alice",
                "last_name": "Example"
            },
            {
                "id": "u2",
                "username": "example",
                "first_name": "Example",
                "last_name": "User"
            }
        ])
        .to_string();
        let (base, captured) = serve_capturing(
            [
                Response::ok(first.into_bytes()),
                Response::ok(second.into_bytes()),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let users = client
            .search_users_by_name("Alice Example", "team-1", 100)
            .await
            .unwrap();
        assert_eq!(users.len(), 2);
        assert_eq!(users.iter().filter(|user| user.id == "u1").count(), 1);

        let requests = captured.lock().unwrap();
        let terms = requests
            .iter()
            .map(|request| {
                let request = String::from_utf8_lossy(request);
                let body = request.split_once("\r\n\r\n").unwrap().1;
                let body: serde_json::Value = serde_json::from_str(body).unwrap();
                body["term"].as_str().unwrap().to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(terms, ["Alice", "Example"]);
    }

    #[tokio::test]
    async fn add_reaction_posts_the_current_user_and_emoji_name() {
        let body = serde_json::json!({
            "user_id": "me",
            "post_id": "post-1",
            "emoji_name": "+1",
            "create_at": 1
        })
        .to_string();
        let (base, captured) = serve_capturing([Response::ok(body.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());

        let reaction = client.add_reaction("post-1", "+1").await.unwrap();
        assert_eq!(reaction.emoji_name, "+1");

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(request.starts_with("POST /api/v4/reactions "));
        let body: serde_json::Value =
            serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["user_id"], "me");
        assert_eq!(body["post_id"], "post-1");
        assert_eq!(body["emoji_name"], "+1");
    }

    #[tokio::test]
    async fn custom_emoji_list_pages_until_a_short_page() {
        let first = (0..200)
            .map(|index| {
                serde_json::json!({
                    "id": format!("id-{index}"),
                    "name": format!("emoji_{index:03}")
                })
            })
            .collect::<Vec<_>>();
        let second = serde_json::json!([{ "id": "id-200", "name": "zebra" }]);
        let (base, captured) = serve_capturing(
            [
                Response::ok(serde_json::to_vec(&first).unwrap()),
                Response::ok(serde_json::to_vec(&second).unwrap()),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let emoji = client.custom_emoji_list().await.unwrap();
        assert_eq!(emoji.len(), 201);
        assert_eq!(emoji[200].name, "zebra");

        let requests = captured.lock().unwrap();
        for (index, request) in requests.iter().enumerate() {
            let request = String::from_utf8_lossy(request);
            assert!(request.starts_with("GET /api/v4/emoji?"), "{request}");
            assert!(request.contains(&format!("page={index}")), "{request}");
            assert!(request.contains("per_page=200"), "{request}");
            assert!(request.contains("sort=name"), "{request}");
        }
    }

    #[tokio::test]
    async fn custom_emoji_by_name_uses_the_name_route() {
        let body = serde_json::json!({ "id": "emoji-1", "name": "yadro_fire" });
        let (base, captured) =
            serve_capturing([Response::ok(serde_json::to_vec(&body).unwrap())], 1).await;
        let client = test_client(&base, fast_timeouts());

        let emoji = client.custom_emoji_by_name("yadro_fire").await.unwrap();

        assert_eq!(emoji.unwrap().id, "emoji-1");
        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("GET /api/v4/emoji/name/yadro_fire "),
            "unexpected request: {request}"
        );
    }

    #[tokio::test]
    async fn missing_custom_emoji_by_name_returns_none() {
        let base = serve([Response::ok(Vec::new()).with_status("404 Not Found")], 1).await;
        let client = test_client(&base, fast_timeouts());

        assert!(
            client
                .custom_emoji_by_name("missing")
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn custom_emoji_disabled_on_the_server_is_treated_as_empty() {
        let base = serve(
            [Response::ok(Vec::new()).with_status("501 Not Implemented")],
            1,
        )
        .await;
        let client = test_client(&base, fast_timeouts());
        assert!(client.custom_emoji_list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn remove_reaction_deletes_the_users_own_reaction() {
        let (base, captured) =
            serve_capturing([Response::ok(br#"{"status":"OK"}"#.to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client.remove_reaction("post-1", "thumbsup").await.unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("DELETE /api/v4/users/me/posts/post-1/reactions/thumbsup "),
            "unexpected request: {request}"
        );
    }

    #[tokio::test]
    async fn leaving_a_channel_deletes_the_users_membership() {
        let (base, captured) =
            serve_capturing([Response::ok(br#"{"status":"OK"}"#.to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client.leave_channel("channel-1").await.unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("DELETE /api/v4/channels/channel-1/members/me "),
            "unexpected request: {request}"
        );
    }

    #[tokio::test]
    async fn adding_channel_members_posts_user_ids_in_one_request() {
        let (base, captured) =
            serve_capturing([Response::ok(b"{}".to_vec()).with_status("201 Created")], 1).await;
        let client = test_client(&base, fast_timeouts());

        client
            .add_channel_members("channel-1", &["u1".to_owned(), "u2".to_owned()])
            .await
            .unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("POST /api/v4/channels/channel-1/members "),
            "unexpected request: {request}"
        );
        let body = request.split_once("\r\n\r\n").unwrap().1;
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["user_ids"], serde_json::json!(["u1", "u2"]));
    }

    #[tokio::test]
    async fn adding_a_favorite_saves_the_legacy_preference() {
        let (base, captured) =
            serve_capturing([Response::ok(br#"{"status":"OK"}"#.to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client
            .set_channel_favorite("channel-1", true)
            .await
            .unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("PUT /api/v4/users/me/preferences "),
            "unexpected request: {request}"
        );
        assert!(
            request.contains("\"category\":\"favorite_channel\""),
            "{request}"
        );
        assert!(request.contains("\"name\":\"channel-1\""), "{request}");
    }

    #[tokio::test]
    async fn removing_a_favorite_deletes_the_legacy_preference() {
        let (base, captured) =
            serve_capturing([Response::ok(br#"{"status":"OK"}"#.to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client
            .set_channel_favorite("channel-1", false)
            .await
            .unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("POST /api/v4/users/me/preferences/delete "),
            "unexpected request: {request}"
        );
        assert!(
            request.contains("\"category\":\"favorite_channel\""),
            "{request}"
        );
    }

    #[tokio::test]
    async fn favorites_merge_sidebar_categories_and_legacy_preferences() {
        let categories = serde_json::json!({
            "order": ["favorites", "channels"],
            "categories": [
                {"id": "favorites", "type": "favorites", "channel_ids": ["c1", "c2"]},
                {"id": "channels", "type": "channels", "channel_ids": ["c3"]}
            ]
        });
        let preferences = serde_json::json!([
            {"name": "c2", "value": "true"},
            {"name": "c3", "value": "true"},
            {"name": "c4", "value": "false"}
        ]);
        let (base, captured) = serve_capturing(
            [
                Response::ok(categories.to_string().into_bytes()),
                Response::ok(preferences.to_string().into_bytes()),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let ids = client.favorite_channel_ids("team-1").await.unwrap();

        assert_eq!(
            ids,
            HashSet::from(["c1".to_owned(), "c2".to_owned(), "c3".to_owned()])
        );
        let requests = captured.lock().unwrap();
        let categories_request = String::from_utf8_lossy(&requests[0]);
        assert!(
            categories_request
                .starts_with("GET /api/v4/users/me/teams/team-1/channels/categories "),
            "unexpected request: {categories_request}"
        );
        let preferences_request = String::from_utf8_lossy(&requests[1]);
        assert!(
            preferences_request.starts_with("GET /api/v4/users/me/preferences/favorite_channel "),
            "unexpected request: {preferences_request}"
        );
    }

    #[tokio::test]
    async fn favorites_fall_back_to_preferences_without_sidebar_categories() {
        let preferences = serde_json::json!([{ "name": "c1", "value": "true" }]);
        let (base, _captured) = serve_capturing(
            [
                Response::ok(Vec::new()).with_status("404 Not Found"),
                Response::ok(preferences.to_string().into_bytes()),
            ],
            2,
        )
        .await;
        let client = test_client(&base, fast_timeouts());

        let ids = client.favorite_channel_ids("team-1").await.unwrap();

        assert_eq!(ids, HashSet::from(["c1".to_owned()]));
    }

    #[tokio::test]
    async fn following_a_thread_uses_the_following_route() {
        let (base, captured) =
            serve_capturing([Response::ok(br#"{"status":"OK"}"#.to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client
            .set_thread_following("team-1", "thread-1", true)
            .await
            .unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("PUT /api/v4/users/me/teams/team-1/threads/thread-1/following "),
            "unexpected request: {request}"
        );
    }

    #[tokio::test]
    async fn unfollowing_a_thread_deletes_the_following_route() {
        let (base, captured) =
            serve_capturing([Response::ok(br#"{"status":"OK"}"#.to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client
            .set_thread_following("team-1", "thread-1", false)
            .await
            .unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("DELETE /api/v4/users/me/teams/team-1/threads/thread-1/following "),
            "unexpected request: {request}"
        );
    }

    #[tokio::test]
    async fn patch_post_sends_the_new_message_and_reads_the_edit_time() {
        let post = serde_json::json!({
            "id": "post-1",
            "user_id": "",
            "channel_id": "channel-1",
            "message": "edited text",
            "create_at": 10,
            "edit_at": 20
        })
        .to_string();
        let (base, captured) = serve_capturing([Response::ok(post.into_bytes())], 1).await;
        let client = test_client(&base, fast_timeouts());

        let post = client.patch_post("post-1", "edited text").await.unwrap();

        assert_eq!(post.message, "edited text");
        assert_eq!(post.edit_at, 20);
        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("PUT /api/v4/posts/post-1/patch "),
            "unexpected request: {request}"
        );
        assert!(request.contains("\"message\":\"edited text\""), "{request}");
    }

    #[tokio::test]
    async fn deleting_a_post_uses_the_posts_delete_route() {
        let (base, captured) =
            serve_capturing([Response::ok(br#"{"status":"OK"}"#.to_vec())], 1).await;
        let client = test_client(&base, fast_timeouts());

        client.delete_post("post-1").await.unwrap();

        let requests = captured.lock().unwrap();
        let request = String::from_utf8_lossy(&requests[0]);
        assert!(
            request.starts_with("DELETE /api/v4/posts/post-1 "),
            "unexpected request: {request}"
        );
    }
}
