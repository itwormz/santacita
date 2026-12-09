//! The exact chrono-compatible text forms SantaCita stores and exchanges:
//! SQLite rows, YAML/JSON state, ICS feeds, Telegram notes and diagnostics.
//!
//! This module owns every one of those forms. Callers ask for *the* stored
//! timestamp, *the* note stamp or *the* serde form instead of picking a
//! precision (`secs`/`micros`/`millis`) themselves, which is what previously
//! left the same "seconds unless micros" rule reimplemented in six places.
//!
//! Nothing here is a general-purpose time API: instant arithmetic, calendar
//! values and zones live in [`crate::time`]. See `crates/ceh-core/tests/
//! time_compat.rs` for the golden wire formats this module must keep.
use jiff::{Timestamp as JTimestamp, tz};
use std::borrow::Cow;
use std::str::FromStr;

use crate::time::{civil, Timestamp, TimeZone};

/// The stored timestamp: UTC, `+00:00`, seconds when the instant has no
/// fractional second and exactly six digits otherwise. This is the form the
/// Python 0.3.x line wrote and every reader still expects.
pub fn store_stamp(at: &Timestamp) -> String {
    let utc = at.jiff().to_zoned_datetime(tz::TimeZone::UTC).datetime();
    let digits = if utc.subsec_nanosecond() / 1_000 == 0 { 0 } else { 6 };
    format_rfc3339_civil(&utc, digits, "+00:00")
}

/// Reads a stored timestamp: RFC 3339, the naive forms a Python row could
/// hold, or a date alone (midnight UTC). `None` outside the years the
/// Python line could write and for fractions past a microsecond.
pub fn parse_store_stamp(value: &str) -> Option<Timestamp> {
    let time = if let Some(value) = parse_rfc3339(value) {
        value.jiff()
    } else {
        tz::Offset::UTC.to_timestamp(parse_local_datetime(value)?.jiff()).ok()?
    };
    let year = i32::from(
        time.to_zoned_datetime(tz::TimeZone::UTC)
            .datetime()
            .date()
            .year(),
    );
    if !(1..=9999).contains(&year) || subsec_nanos(time) >= 1_000_000_000 {
        return None;
    }
    // Drop sub-microsecond digits, like the old `with_nanosecond` step:
    // `as_microsecond` truncates toward zero, which would round a pre-epoch
    // instant *up* across a second boundary, so subtract the remainder of the
    // non-negative `subsec_nanos` fraction instead.
    let remainder = i64::from(subsec_nanos(time) % 1_000);
    time
        .checked_add(jiff::SignedDuration::from_nanos(-remainder))
        .ok()
        .map(Timestamp::from_jiff)
}

/// A note or timeline stamp in a named zone: millis and a `±HH:MM` offset,
/// never `Z`. Used where a person reads the local time next to its offset.
pub fn zoned_stamp(at: &Timestamp, zone: &TimeZone) -> String {
    let local = zone.to_local_datetime(*at).jiff();
    format_rfc3339_civil(&local, 3, &offset_string(zone.offset_at(*at)))
}

/// chrono's `to_rfc3339()`: an AutoSi fraction and a `+00:00` offset. The
/// serde form is `Display` below, which uses `Z` instead.
pub fn rfc3339_auto(at: &Timestamp) -> String {
    format_rfc3339(at.jiff(), subsec_digits(subsec_nanos(at.jiff())), "+00:00")
}

/// Strict RFC 3339 with an offset or `Z`: chrono rejects leap seconds and
/// jiff's bracketed zone annotations, and both must stay rejected.
pub fn parse_rfc3339(value: &str) -> Option<Timestamp> {
    if value.contains('[') || has_leap_second(value) {
        return None;
    }
    let widened = widen_signed_year(value);
    let value = truncate_fraction(&widened);
    JTimestamp::from_str(&value).ok().map(Timestamp::from_jiff)
}

/// An RFC 3339 stamp written again in its own offset (`Z` as `+00:00`), with seconds, or six fraction digits
/// when it has a fraction: the export form of chrono's `to_rfc3339_opts(Secs | Micros, false)`. `None` when it
/// does not parse or its local year is outside `1..=9999`.
pub fn normalize_rfc3339(value: &str) -> Option<String> {
    let at = parse_rfc3339(value)?.jiff();
    let offset = if value.ends_with(['Z', 'z']) {
        0
    } else {
        let tail = value.get(value.len().checked_sub(6)?..)?;
        let sign = match tail.get(..1)? {
            "+" => 1,
            "-" => -1,
            _ => return None,
        };
        let hours: i32 = tail.get(1..3)?.parse().ok()?;
        let minutes: i32 = tail.get(4..6)?.parse().ok()?;
        sign * (hours * 3600 + minutes * 60)
    };
    let local = tz::Offset::from_seconds(offset).ok()?.to_datetime(at);
    if !(1..=9999).contains(&local.year()) {
        return None;
    }
    let digits = if subsec_nanos(at) / 1_000 == 0 { 0 } else { 6 };
    Some(format_rfc3339_civil(&local, digits, &offset_string(offset)))
}

/// The naive datetimes a Python row or form could hold: `T` or a space
/// between date and time, with or without seconds and a fraction, or a date
/// alone at midnight. Offsets are not accepted here.
pub fn parse_local_datetime(value: &str) -> Option<civil::DateTime> {
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Some(parsed) = parse_naive_datetime(value, format) {
            return Some(parsed);
        }
    }
    parse_date(value).map(|date| date.and_time(civil::Time::MIN))
}

/// `%Y-%m-%d` as chrono read it: month and day may be unpadded, trailing
/// input is not allowed.
pub fn parse_date(value: &str) -> Option<civil::Date> {
    // Separators are not at fixed byte offsets once month or day is unpadded,
    // so split on the two `-` characters and require digits elsewhere.
    let mut parts = value.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let number = |text: &str, max_digits: usize| -> Option<i32> {
        if text.is_empty() || text.len() > max_digits || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse().ok()
    };
    civil::Date::from_ymd_opt(number(year, 4)?, number(month, 2)? as i8, number(day, 2)? as i8)
}

/// `%H:%M` as the forms showed it: strict, no trailing input.
pub fn parse_time(value: &str) -> Option<civil::Time> {
    jiff::civil::Time::strptime("%H:%M", value)
        .ok()
        .map(civil::Time::from_jiff)
}

/// Interprets a civil datetime as being at a fixed UTC offset in seconds,
/// `None` when the result falls outside the representable timestamp range.
pub fn timestamp_at_offset(local: civil::DateTime, offset_secs: i32) -> Option<Timestamp> {
    let offset = tz::Offset::from_seconds(offset_secs).ok()?;
    offset.to_timestamp(local.jiff()).ok().map(Timestamp::from_jiff)
}

/// chrono's `DateTime<Utc>` `Display`: an AutoSi fraction and a `Z` suffix.
impl std::fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.pad(&format_rfc3339(
            self.jiff(),
            subsec_digits(subsec_nanos(self.jiff())),
            "Z",
        ))
    }
}

/// Strict RFC 3339, like `"…Z".parse()`.
impl FromStr for Timestamp {
    type Err = jiff::Error;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.contains('[') || has_leap_second(value) {
            return Err(jiff::Error::from_args(format_args!("invalid RFC 3339 timestamp")));
        }
        let widened = widen_signed_year(value);
        let value = truncate_fraction(&widened);
        JTimestamp::from_str(&value).map(Timestamp::from_jiff)
    }
}

/// Serde as `chrono::DateTime<Utc>`: the `Display` form, so `Option<Timestamp>`
/// and `Vec<(Timestamp, Timestamp)>` fields of persisted states round-trip.
impl serde::Serialize for Timestamp {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> serde::Deserialize<'de> for Timestamp {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_str(&text).map_err(|_| serde::de::Error::custom("invalid RFC 3339 timestamp"))
    }
}

/// Sub-second part of an instant in nanoseconds, `0..1_000_000_000`: jiff
/// reports a signed fraction matching its toward-zero seconds, so a pre-epoch
/// instant's negative part folds back into the positive range chrono used.
fn subsec_nanos(at: JTimestamp) -> u32 {
    let nanos = at.subsec_nanosecond();
    if nanos < 0 {
        (1_000_000_000 + nanos) as u32
    } else {
        nanos as u32
    }
}

/// Chrono's `SecondsFormat::AutoSi` digit count: 0, 3, 6 or 9.
fn subsec_digits(nanos: u32) -> usize {
    if nanos == 0 {
        0
    } else if nanos.is_multiple_of(1_000_000) {
        3
    } else if nanos.is_multiple_of(1_000) {
        6
    } else {
        9
    }
}

/// Formats a UTC instant with a fixed fraction width and offset suffix.
fn format_rfc3339(ts: JTimestamp, digits: usize, suffix: &str) -> String {
    format_rfc3339_civil(&tz::Offset::UTC.to_datetime(ts), digits, suffix)
}

fn format_rfc3339_civil(local: &jiff::civil::DateTime, digits: usize, suffix: &str) -> String {
    let mut text = format!(
        "{}-{:02}-{:02}T{:02}:{:02}:{:02}",
        format_year(local.year()),
        local.month(),
        local.day(),
        local.hour(),
        local.minute(),
        local.second()
    );
    if digits > 0 {
        let nanos = local.subsec_nanosecond().cast_unsigned();
        text.push('.');
        text.push_str(&format!("{:09}", nanos)[..digits]);
    }
    text.push_str(suffix);
    text
}

/// chrono's `%Y`: four zero-padded digits for ordinary years and a signed
/// extended year (`-0001`) outside `0..=9999`, where `{:04}` would emit `-001`.
fn format_year(year: i16) -> String {
    if (0..10_000).contains(&year) {
        format!("{year:04}")
    } else {
        format!("{year:+05}")
    }
}

/// `chrono::FixedOffset`-style `±HH:MM`: the absolute offset rounded to the
/// nearest minute (chrono's whole-minute representation), then signed.
fn offset_string(seconds: i32) -> String {
    let (sign, magnitude) = if seconds < 0 { ('-', -seconds) } else { ('+', seconds) };
    let minutes = (magnitude + 30) / 60;
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// chrono rejects a `:60` seconds field while jiff clamps it to `:59`.
fn has_leap_second(value: &str) -> bool {
    // The time component follows the date separator: `T`/`t` for RFC 3339 and
    // either `T` or a space for the stored naive formats.
    let Some((_, time)) = value.split_once(['T', 't', ' ']) else {
        return false;
    };
    // `HH:MM:SS` is the first three colon-separated fields of the time part,
    // ending at the fraction, offset or designator.
    matches!(time.split([':', '.', '+', '-', 'Z', 'z']).nth(2), Some("60"))
}

/// chrono's `%Y` writes `-0001`, but jiff's RFC 3339 parser wants a sign and
/// six digits; widen the legacy signed year. Ordinary years pass through.
fn widen_signed_year(value: &str) -> Cow<'_, str> {
    let bytes = value.as_bytes();
    if bytes.len() > 5
        && matches!(bytes.first(), Some(b'+' | b'-'))
        && bytes[1..5].iter().all(u8::is_ascii_digit)
        && bytes[5] == b'-'
    {
        return Cow::Owned(format!("{}{:0>6}{}", &value[..1], &value[1..5], &value[5..]));
    }
    Cow::Borrowed(value)
}

/// chrono truncated fractional seconds past nine digits; jiff rejects them.
/// Cut the time's fraction to nine digits, keeping the offset suffix.
fn truncate_fraction(value: &str) -> Cow<'_, str> {
    let Some(time) = value.find(['T', 't']) else { return Cow::Borrowed(value) };
    let Some(dot) = value[time..].find('.') else { return Cow::Borrowed(value) };
    let dot = time + dot;
    let digits = value[dot + 1..].bytes().take_while(u8::is_ascii_digit).count();
    if digits <= 9 {
        return Cow::Borrowed(value);
    }
    Cow::Owned(format!("{}{}", &value[..dot + 10], &value[dot + 1 + digits..]))
}

/// `NaiveDateTime::parse_from_str` with one of the four stored formats.
/// jiff's `strptime` has no `%.f`, so the optional `.ddd` fraction (0-9
/// digits, right-padded to nanoseconds) is split off first.
fn parse_naive_datetime(value: &str, format: &str) -> Option<civil::DateTime> {
    if has_leap_second(value) {
        return None;
    }
    let (head, fraction) = match format {
        "%Y-%m-%dT%H:%M:%S%.f" | "%Y-%m-%d %H:%M:%S%.f" => match value.split_once('.') {
            Some((head, digits)) => {
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                // chrono read at most nine fractional digits and ignored the rest.
                (head, Some(&digits[..digits.len().min(9)]))
            }
            None => (value, None),
        },
        "%Y-%m-%dT%H:%M" | "%Y-%m-%d %H:%M" => (value, None),
        _ => return None,
    };
    let with_seconds = format.contains("%S");
    let jiff_format = match (with_seconds, format.contains('T')) {
        (true, true) => "%Y-%m-%dT%H:%M:%S",
        (true, false) => "%Y-%m-%d %H:%M:%S",
        (false, true) => "%Y-%m-%dT%H:%M",
        (false, false) => "%Y-%m-%d %H:%M",
    };
    let mut parsed = jiff::civil::DateTime::strptime(jiff_format, head).ok()?;
    if let Some(digits) = fraction {
        let nanos: i32 = format!("{digits:0<9}").parse().ok()?;
        parsed = parsed.with().subsec_nanosecond(nanos).build().ok()?;
    }
    Some(civil::DateTime::from_jiff(parsed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{SignedDuration, Timestamp};

    fn at(secs: i64, nanos: u32) -> Timestamp {
        Timestamp::from_jiff(
            JTimestamp::from_second(secs)
                .unwrap()
                .checked_add(jiff::SignedDuration::from_nanos(i64::from(nanos)))
                .unwrap(),
        )
    }

    #[test]
    fn rfc3339_auto_matches_chrono_to_rfc3339() {
        assert_eq!(rfc3339_auto(&Timestamp::from_millis(0).unwrap()), "1970-01-01T00:00:00+00:00");
        assert_eq!(rfc3339_auto(&at(1_793_361_600, 123_000_000)), "2026-10-30T12:00:00.123+00:00");
        assert_eq!(rfc3339_auto(&at(1_793_361_600, 123_456_789)), "2026-10-30T12:00:00.123456789+00:00");
    }

    #[test]
    fn store_stamp_matches_chrono_seconds_and_micros() {
        let us = at(1_793_361_600, 456_789_000);
        assert_eq!(store_stamp(&us), "2026-10-30T12:00:00.456789+00:00");
        assert_eq!(store_stamp(&at(1_793_361_600, 456_789_123)), "2026-10-30T12:00:00.456789+00:00");
        // The Python line held microseconds, so a sub-microsecond part reads as
        // no fraction at all and the seconds form is written.
        assert_eq!(store_stamp(&at(1_793_361_600, 500)), "2026-10-30T12:00:00+00:00");
        assert_eq!(store_stamp(&Timestamp::from_millis(0).unwrap()), "1970-01-01T00:00:00+00:00");
    }

    #[test]
    fn parse_store_stamp_accepts_the_python_rows() {
        let stored = "2026-10-30T12:00:00.456789+00:00";
        assert_eq!(store_stamp(&parse_store_stamp(stored).unwrap()), stored);
        let space = parse_store_stamp("2026-10-30 12:00:00.456789").unwrap();
        assert_eq!(store_stamp(&space), stored);
        let date = parse_store_stamp("2026-10-30").unwrap();
        assert_eq!(store_stamp(&date), "2026-10-30T00:00:00+00:00");
        // Years the Python line could not write are not stored timestamps.
        assert_eq!(parse_store_stamp("10000-01-01T00:00:00Z"), None);
        assert_eq!(parse_store_stamp("0000-12-31T23:59:59Z"), None);
    }

    #[test]
    fn parse_store_stamp_floors_sub_microsecond_digits() {
        // The old chrono path dropped sub-microsecond digits by truncating the
        // non-negative nanosecond field, a floor even before the epoch. jiff's
        // `as_microsecond` truncates toward zero, so these pre-epoch rows must
        // keep the seconds form the Python line wrote.
        assert_eq!(
            store_stamp(&parse_store_stamp("1969-12-31T23:59:59.9999995Z").unwrap()),
            "1969-12-31T23:59:59.999999+00:00"
        );
        assert_eq!(
            store_stamp(&parse_store_stamp("1960-01-01T00:00:00.0000005Z").unwrap()),
            "1960-01-01T00:00:00+00:00"
        );
        assert_eq!(
            store_stamp(&parse_store_stamp("2026-01-01T00:00:00.0000005Z").unwrap()),
            "2026-01-01T00:00:00+00:00"
        );
    }

    #[test]
    fn madrid_millis_offset_always_shows_offset() {
        let summer = parse_rfc3339("2026-06-15T12:00:00Z").unwrap();
        let winter = parse_rfc3339("2026-12-15T12:00:00Z").unwrap();
        assert_eq!(zoned_stamp(&summer, TimeZone::madrid()), "2026-06-15T14:00:00.000+02:00");
        assert_eq!(zoned_stamp(&winter, TimeZone::madrid()), "2026-12-15T13:00:00.000+01:00");
    }

    #[test]
    fn serde_uses_z_suffix() {
        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct Row {
            at: Timestamp,
        }
        let json = serde_json::to_string(&Row { at: at(1_793_361_600, 123_456_789) }).unwrap();
        assert_eq!(json, r#"{"at":"2026-10-30T12:00:00.123456789Z"}"#);
        assert_eq!(
            serde_json::to_string(&Row { at: Timestamp::from_millis(0).unwrap() }).unwrap(),
            r#"{"at":"1970-01-01T00:00:00Z"}"#
        );
        assert_eq!(
            serde_json::from_str::<Row>(r#"{"at":"2026-10-30T12:00:00.456789+00:00"}"#).unwrap(),
            Row { at: at(1_793_361_600, 456_789_000) }
        );
    }

    #[test]
    fn parses_rfc3339_offsets_and_z() {
        assert_eq!(parse_rfc3339("2026-11-10T11:00:00Z").unwrap().as_seconds(), 1_794_308_400);
        assert_eq!(parse_rfc3339("2026-11-10T11:00:00.5+00:00").unwrap().jiff().subsec_nanosecond(), 500_000_000);
        assert_eq!(
            parse_rfc3339("2026-11-10T12:00:00+01:00"),
            parse_rfc3339("2026-11-10T11:00:00Z")
        );
    }

    #[test]
    fn local_datetime_formats() {
        let parsed = parse_local_datetime("2026-12-07T10:36").unwrap();
        assert_eq!(parsed.to_string(), "2026-12-07T10:36:00");
        assert_eq!(parsed.jiff().subsec_nanosecond(), 0);
        let parsed = parse_local_datetime("2026-12-07 10:36:09.123").unwrap();
        assert_eq!(parsed.jiff().subsec_nanosecond(), 123_000_000);
        let parsed = parse_local_datetime("2026-12-07T10:36:09.123456789").unwrap();
        assert_eq!(parsed.jiff().subsec_nanosecond(), 123_456_789);
        assert_eq!(parse_local_datetime("2026-12-07T10:36:09."), None);
        assert_eq!(parse_local_datetime("2026-12-07T10:36:09Z"), None);
    }

    #[test]
    fn date_and_time_forms() {
        let date = parse_date("2026-12-07").unwrap();
        assert_eq!(date.to_string(), "2026-12-07");
        assert_eq!(parse_date("2026-12-07 "), None);
        let time = parse_time("09:05").unwrap();
        assert_eq!(time.to_string(), "09:05");
        assert_eq!(civil::Time::MIN.to_string(), "00:00");
    }

    #[test]
    fn timestamp_at_offset_matches_chrono() {
        let local = civil::Date::from_ymd_opt(2026, 3, 29)
            .unwrap()
            .and_time(civil::Time::from_hms_opt(2, 30, 0).unwrap());
        let ts = timestamp_at_offset(local, 3_600).unwrap();
        assert_eq!(ts, parse_rfc3339("2026-03-29T01:30:00Z").unwrap());
    }

    #[test]
    fn leap_second_check_reads_the_seconds_field_only() {
        assert!(has_leap_second("2016-12-31T23:59:60Z"));
        assert!(has_leap_second("2016-12-31 23:59:60"));
        assert!(has_leap_second("2016-12-31T23:59:60.5+02:00"));
        // `:60` in the minutes field is a different (also invalid) value.
        assert!(!has_leap_second("2016-12-31T23:60:59Z"));
        assert!(!has_leap_second("2016-12-31T23:59:59.60Z"));
        assert!(!has_leap_second("2016-12-31"));
    }

    #[test]
    fn duration_and_timestamp_math() {
        let base = Timestamp::from_millis(1_793_361_600_123).unwrap();
        assert_eq!(base.as_millis(), 1_793_361_600_123);
        assert_eq!(base.jiff().subsec_nanosecond(), 123_000_000);
        let pause = SignedDuration::microseconds(1_500).unwrap();
        assert_eq!((base + pause) - base, pause);
        assert_eq!(base.checked_add_signed(pause), Some(base + pause));
        assert_eq!(base.checked_sub_signed(pause), Some(base - pause));
    }
}
