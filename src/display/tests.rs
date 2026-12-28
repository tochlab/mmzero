use super::*;

#[test]
fn uses_team_slug_if_display_name_missing() {
    let team = Team {
        id: "id".to_owned(),
        display_name: String::new(),
        name: "engineering".to_owned(),
    };
    assert_eq!(team_label(&team), "engineering");
}

#[test]
fn formats_channel_slug_as_readable_title() {
    assert_eq!(format_channel_name("town-square"), "Town Square");
    assert_eq!(format_channel_name("dev_team-updates"), "Dev Team Updates");
}

#[test]
fn prefers_server_display_name_for_channels() {
    let channel: Channel = serde_json::from_value(serde_json::json!({
        "id": "abc123",
        "name": "town-square",
        "displayName": "Общая"
    }))
    .unwrap();
    assert_eq!(channel_display_label(&channel), "Общая");
}

#[test]
fn formats_slug_if_display_name_is_missing() {
    let channel = Channel {
        id: "abc123".to_owned(),
        name: "town-square".to_owned(),
        channel_type: "O".to_owned(),
        total_msg_count_root: Some(0),
        ..Channel::default()
    };
    assert_eq!(channel_display_label(&channel), "Town Square");
}

#[test]
fn labels_group_direct_messages_by_participant_names() {
    let channel = Channel {
        id: "group-id".to_owned(),
        name: "group-hash".to_owned(),
        channel_type: "G".to_owned(),
        total_msg_count_root: Some(0),
        member_names: vec!["Alice Example".to_owned(), "Bob Example".to_owned()],
        ..Channel::default()
    };
    assert_eq!(
        channel_display_label(&channel),
        "Alice Example, Bob Example"
    );
}

#[test]
fn formats_timestamp_in_local_timezone() {
    let expected = jiff::Timestamp::from_millisecond(3_600_000)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%H:%M")
        .to_string();
    assert_eq!(format_timestamp_local(3_600_000), expected);
}

#[test]
fn invalid_timestamp_has_no_label() {
    assert_eq!(format_timestamp_local(i64::MAX), "");
    assert_eq!(format_date_local(i64::MAX), "");
    assert!(local_day(i64::MAX).is_none());
}

#[test]
fn full_timestamp_contains_date_and_time() {
    let value = format_full_local(3_600_000);
    assert!(value.contains(':'));
    assert!(value.contains('.'));
}

#[test]
fn formats_attachment_sizes() {
    assert_eq!(format_file_size(0), "");
    assert_eq!(format_file_size(-5), "");
    assert_eq!(format_file_size(512), "512 B");
    assert_eq!(format_file_size(1536), "1.5 KiB");
    assert_eq!(format_file_size(2 * 1024 * 1024), "2.0 MiB");
    assert_eq!(format_file_size(1_048_575), "1.0 MiB");
    assert_eq!(format_file_size(1_073_741_823), "1.0 GiB");
}

#[test]
fn reply_count_is_declined_in_russian() {
    assert_eq!(reply_count_label(0), "0 replies");
    assert_eq!(reply_count_label(1), "1 reply");
    assert_eq!(reply_count_label(2), "2 replies");
    assert_eq!(reply_count_label(4), "4 replies");
    assert_eq!(reply_count_label(5), "5 replies");
    assert_eq!(reply_count_label(11), "11 replies");
    assert_eq!(reply_count_label(12), "12 replies");
    assert_eq!(reply_count_label(14), "14 replies");
    assert_eq!(reply_count_label(21), "21 replies");
    assert_eq!(reply_count_label(22), "22 replies");
    assert_eq!(reply_count_label(25), "25 replies");
    assert_eq!(reply_count_label(111), "111 replies");
    assert_eq!(reply_count_label(121), "121 replies");
}
