use crate::mattermost::{Channel, Team};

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
            .unwrap_or_else(|| "Direct message".to_owned()),
        "G" if !channel.member_names.is_empty() => channel.member_names.join(", "),
        "G" => "Group chat".to_owned(),
        _ if !channel.display_name.trim().is_empty() => channel.display_name.trim().to_owned(),
        _ if !channel.name.trim().is_empty() => format_channel_name(channel.name.trim()),
        _ => "Untitled".to_owned(),
    }
}

pub fn reply_count_label(count: i64) -> String {
    if count == 1 {
        "1 reply".to_owned()
    } else {
        format!("{count} replies")
    }
}

pub fn format_file_size(bytes: i64) -> String {
    if bytes <= 0 {
        return String::new();
    }
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn local_timestamp(timestamp_ms: i64) -> Option<jiff::ZonedDateTime> {
    jiff::Timestamp::from_millisecond(timestamp_ms)
        .ok()
        .map(|value| value.to_zoned_datetime(jiff::tz::TimeZone::system()))
}

pub fn format_timestamp_local(timestamp_ms: i64) -> String {
    local_timestamp(timestamp_ms)
        .map(|timestamp| timestamp.strftime("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn format_date_local(timestamp_ms: i64) -> String {
    local_timestamp(timestamp_ms)
        .map(|timestamp| timestamp.strftime("%d.%m.%Y").to_string())
        .unwrap_or_default()
}

pub fn format_full_local(timestamp_ms: i64) -> String {
    local_timestamp(timestamp_ms)
        .map(|timestamp| timestamp.strftime("%d.%m.%Y %H:%M:%S").to_string())
        .unwrap_or_default()
}

pub fn local_day(timestamp_ms: i64) -> Option<jiff::civil::Date> {
    local_timestamp(timestamp_ms).map(|timestamp| timestamp.date())
}

#[cfg(test)]
#[path = "tests/display.rs"]
mod tests;
