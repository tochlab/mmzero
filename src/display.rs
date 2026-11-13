use crate::mattermost::{Channel, Team};

/// Emoji and wording used by the navigation list. Kept free of egui so the
/// state machine can compute labels once and tests do not need a UI context.
pub fn team_label(team: &Team) -> &str {
    if team.display_name.is_empty() {
        &team.name
    } else {
        &team.display_name
    }
}

pub fn format_channel_name(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn channel_display_label(channel: &Channel) -> String {
    match channel.channel_type.as_str() {
        "D" => channel
            .peer_name
            .clone()
            .unwrap_or_else(|| "Личный диалог".to_owned()),
        "G" if !channel.member_names.is_empty() => channel.member_names.join(", "),
        "G" => "Групповой чат".to_owned(),
        _ if !channel.display_name.trim().is_empty() => channel.display_name.trim().to_owned(),
        _ if !channel.name.trim().is_empty() => format_channel_name(channel.name.trim()),
        _ => "Без названия".to_owned(),
    }
}

/// Russian plural form for "ответ" with the number attached.
pub fn reply_count_label(count: i64) -> String {
    let word = if (11..=14).contains(&(count % 100)) {
        "ответов"
    } else {
        match count % 10 {
            1 => "ответ",
            2..=4 => "ответа",
            _ => "ответов",
        }
    };
    format!("{count} {word}")
}

/// Human-readable attachment size. Empty string is returned for unknown sizes
/// so callers can omit the separator entirely.
pub fn format_file_size(bytes: i64) -> String {
    if bytes <= 0 {
        return String::new();
    }
    const UNITS: [&str; 4] = ["Б", "КиБ", "МиБ", "ГиБ"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn local_timestamp(timestamp_ms: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp_millis(timestamp_ms)
        .map(|value| value.with_timezone(&chrono::Local))
}

pub fn format_timestamp_local(timestamp_ms: i64) -> String {
    local_timestamp(timestamp_ms)
        .map(|timestamp| timestamp.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn format_date_local(timestamp_ms: i64) -> String {
    local_timestamp(timestamp_ms)
        .map(|timestamp| timestamp.format("%d.%m.%Y").to_string())
        .unwrap_or_default()
}

pub fn format_full_local(timestamp_ms: i64) -> String {
    local_timestamp(timestamp_ms)
        .map(|timestamp| timestamp.format("%d.%m.%Y %H:%M:%S").to_string())
        .unwrap_or_default()
}

pub fn local_day(timestamp_ms: i64) -> Option<chrono::NaiveDate> {
    local_timestamp(timestamp_ms).map(|timestamp| timestamp.date_naive())
}

#[cfg(test)]
mod tests {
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
            display_name: String::new(),
            name: "town-square".to_owned(),
            channel_type: "O".to_owned(),
            last_post_at: 0,
            last_human_root_at: 0,
            sort_time_known: false,
            total_msg_count: 0,
            total_msg_count_root: Some(0),
            peer_name: None,
            member_names: Vec::new(),
        };
        assert_eq!(channel_display_label(&channel), "Town Square");
    }

    #[test]
    fn labels_group_direct_messages_by_participant_names() {
        let channel = Channel {
            id: "group-id".to_owned(),
            display_name: String::new(),
            name: "group-hash".to_owned(),
            channel_type: "G".to_owned(),
            last_post_at: 0,
            last_human_root_at: 0,
            sort_time_known: false,
            total_msg_count: 0,
            total_msg_count_root: Some(0),
            peer_name: None,
            member_names: vec!["Alice Example".to_owned(), "Bob Example".to_owned()],
        };
        assert_eq!(
            channel_display_label(&channel),
            "Alice Example, Bob Example"
        );
    }

    #[test]
    fn formats_timestamp_in_local_timezone() {
        let expected = chrono::DateTime::from_timestamp_millis(3_600_000)
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%H:%M")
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
        assert_eq!(format_file_size(512), "512 Б");
        assert_eq!(format_file_size(1536), "1.5 КиБ");
        assert_eq!(format_file_size(2 * 1024 * 1024), "2.0 МиБ");
    }

    #[test]
    fn reply_count_is_declined_in_russian() {
        assert_eq!(reply_count_label(0), "0 ответов");
        assert_eq!(reply_count_label(1), "1 ответ");
        assert_eq!(reply_count_label(2), "2 ответа");
        assert_eq!(reply_count_label(4), "4 ответа");
        assert_eq!(reply_count_label(5), "5 ответов");
        assert_eq!(reply_count_label(11), "11 ответов");
        assert_eq!(reply_count_label(12), "12 ответов");
        assert_eq!(reply_count_label(14), "14 ответов");
        assert_eq!(reply_count_label(21), "21 ответ");
        assert_eq!(reply_count_label(22), "22 ответа");
        assert_eq!(reply_count_label(25), "25 ответов");
        assert_eq!(reply_count_label(111), "111 ответов");
        assert_eq!(reply_count_label(121), "121 ответ");
    }
}
