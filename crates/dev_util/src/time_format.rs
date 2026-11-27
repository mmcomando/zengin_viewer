//! Formatting of save timestamps, the in-game clock and play time.

/// Formats a unix timestamp as the timestamp used in save directory names:
/// `YYYY-MM-DD_HH-MM-SS` in UTC.
pub fn format_unix_utc(seconds: u64) -> String {
    let (date, hour, minute, second) = split_unix_utc(seconds);
    format!("{date}_{hour:02}-{minute:02}-{second:02}")
}

/// Formats a unix timestamp for the load screen: `YYYY-MM-DD - HH:MM` in UTC.
pub fn format_unix_utc_minutes(seconds: u64) -> String {
    let (date, hour, minute, _second) = split_unix_utc(seconds);
    format!("{date} - {hour:02}:{minute:02}")
}

/// Formats the in-game clock as `Day: N  Time: HH:MM`.
pub fn format_game_time(day: u32, minutes_of_day: u32) -> String {
    format!(
        "Day: {day}  Time: {:02}:{:02}",
        minutes_of_day / 60,
        minutes_of_day % 60
    )
}

/// Formats real play time as `Xh Ymin`.
pub fn format_play_time(seconds: f64) -> String {
    let total_minutes = (seconds.max(0.0) / 60.0) as u64;
    format!("{}h {}min", total_minutes / 60, total_minutes % 60)
}

/// Splits a unix timestamp into `(YYYY-MM-DD, hour, minute, second)` in UTC.
fn split_unix_utc(seconds: u64) -> (String, u64, u64, u64) {
    let days = (seconds / 86_400) as i64;
    let seconds_of_day = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    (
        format!("{year:04}-{month:02}-{day:02}"),
        hour,
        minute,
        second,
    )
}

/// Converts days since 1970-01-01 into a proleptic Gregorian calendar date.
/// Based on Howard Hinnant's `civil_from_days` algorithm.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_and_minute_timestamps_agree() {
        assert_eq!(format_unix_utc(0), "1970-01-01_00-00-00");
        assert_eq!(format_unix_utc_minutes(1_762_957_800), "2025-11-12 - 14:30");
    }

    #[test]
    fn game_time_is_formatted_as_day_and_clock() {
        assert_eq!(format_game_time(49, 13 * 60 + 45), "Day: 49  Time: 13:45");
    }
}
