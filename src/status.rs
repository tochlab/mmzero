pub const DND_DURATION_MINUTES: [u32; 5] = [30, 60, 120, 240, 480];

pub const MAX_CUSTOM_STATUS_TEXT_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusChoice {
    Online,
    Away,
    Dnd(Option<u32>),
}

impl StatusChoice {
    pub fn api_status(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Away => "away",
            Self::Dnd(_) => "dnd",
        }
    }

    pub fn dnd_end_time(self, now_seconds: i64) -> i64 {
        match self {
            Self::Dnd(Some(minutes)) => now_seconds.saturating_add(i64::from(minutes) * 60),
            Self::Online | Self::Away | Self::Dnd(None) => 0,
        }
    }

    pub fn success_message(self) -> &'static str {
        match self {
            Self::Online => "Status set to Online",
            Self::Away => "Status set to Away",
            Self::Dnd(_) => "Status set to Do Not Disturb",
        }
    }
}

pub fn duration_label(minutes: u32) -> &'static str {
    match minutes {
        30 => "30 minutes",
        60 => "1 hour",
        120 => "2 hours",
        240 => "4 hours",
        480 => "8 hours",
        _ => "Custom",
    }
}

pub fn format_until(epoch_seconds: i64) -> String {
    chrono::DateTime::from_timestamp(epoch_seconds, 0)
        .map(|timestamp| {
            let local = timestamp.with_timezone(&chrono::Local);
            let today = chrono::Local::now().date_naive();
            if local.date_naive() == today {
                format!("Until {}", local.format("%H:%M"))
            } else {
                format!("Until {}", local.format("%d.%m.%Y %H:%M"))
            }
        })
        .unwrap_or_else(|| "Until cleared".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_choices_map_to_api_values_and_dnd_deadlines() {
        assert_eq!(StatusChoice::Online.api_status(), "online");
        assert_eq!(StatusChoice::Away.dnd_end_time(1_000), 0);
        assert_eq!(StatusChoice::Away.api_status(), "away");
        assert_eq!(StatusChoice::Dnd(None).api_status(), "dnd");
        assert_eq!(StatusChoice::Dnd(None).dnd_end_time(1_000), 0);
        assert_eq!(StatusChoice::Dnd(Some(30)).dnd_end_time(1_000), 2_800);
        assert_eq!(StatusChoice::Dnd(Some(480)).dnd_end_time(1_000), 29_800);
    }

    #[test]
    fn duration_labels_cover_all_presets() {
        assert_eq!(duration_label(30), "30 minutes");
        assert_eq!(duration_label(60), "1 hour");
        assert_eq!(duration_label(120), "2 hours");
        assert_eq!(duration_label(240), "4 hours");
        assert_eq!(duration_label(480), "8 hours");
        assert_eq!(
            DND_DURATION_MINUTES.map(duration_label),
            ["30 minutes", "1 hour", "2 hours", "4 hours", "8 hours"]
        );
    }
}
