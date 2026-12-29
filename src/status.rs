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
    jiff::Timestamp::from_second(epoch_seconds)
        .map(|timestamp| {
            let local = timestamp.to_zoned_datetime(jiff::tz::TimeZone::system());
            let today = jiff::ZonedDateTime::now().date();
            if local.date() == today {
                format!("Until {}", local.strftime("%H:%M"))
            } else {
                format!("Until {}", local.strftime("%d.%m.%Y %H:%M"))
            }
        })
        .unwrap_or_else(|_| "Until cleared".to_owned())
}

#[cfg(test)]
#[path = "tests/status.rs"]
mod tests;
