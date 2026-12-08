//! Narrow `jiff` shim reproducing the exact `chrono`/`chrono-tz` wire formats
//! (SQLite/YAML/JSON/ICS) used across SantaCita. See `tests/time_compat.rs`.
use jiff::{SignedDuration as JSignedDuration, Timestamp as JTimestamp, tz};
use std::borrow::Cow;
use std::ops::{Add, Sub};
use std::str::FromStr;
use std::sync::OnceLock;

/// An instant in time, mirroring `chrono::DateTime<Utc>` at millisecond and
/// microsecond resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(JTimestamp);

impl Timestamp {
    /// The current wall-clock time.
    pub fn now() -> Self {
        Self(JTimestamp::now())
    }
    /// Milliseconds since the Unix epoch, or `None` when out of range.
    pub fn from_millis(millis: i64) -> Option<Self> {
        JTimestamp::from_millisecond(millis).ok().map(Self)
    }
    /// Microseconds since the Unix epoch, or `None` when out of range.
    pub fn from_micros(micros: i64) -> Option<Self> {
        JTimestamp::from_microsecond(micros).ok().map(Self)
    }
    /// Whole milliseconds since the Unix epoch (truncating).
    pub fn as_millis(self) -> i64 {
        self.0.as_millisecond()
    }
    /// Whole microseconds since the Unix epoch (floor), like
    /// `chrono::DateTime::timestamp_micros`.
    pub fn as_micros(self) -> i64 {
        // jiff truncates `as_microsecond` toward zero; derive the floor from
        // the floored seconds and the nonnegative sub-second nanoseconds.
        self.as_seconds() * 1_000_000 + i64::from(self.subsec_nanos()) / 1_000
    }
    /// Whole seconds since the Unix epoch (floor), like `chrono::DateTime::timestamp`.
    pub fn as_seconds(self) -> i64 {
        // jiff truncates toward zero and reports a signed sub-second part.
        if self.0.subsec_nanosecond() < 0 {
            self.0.as_second() - 1
        } else {
            self.0.as_second()
        }
    }
    /// Sub-second part in microseconds, `0..1_000_000`.
    pub fn subsec_micros(self) -> u32 {
        // jiff's `subsec_microsecond` truncates a negative fraction toward
        // zero; derive from the normalized nonnegative nanoseconds instead.
        self.subsec_nanos() / 1_000
    }
    /// Sub-second part in nanoseconds, `0..1_000_000_000`.
    pub fn subsec_nanos(self) -> u32 {
        let nanos = self.0.subsec_nanosecond();
        if nanos < 0 {
            (1_000_000_000 + nanos) as u32
        } else {
            nanos as u32
        }
    }
    /// `checked_add_signed` of `chrono::DateTime<Utc>`.
    pub fn checked_add_signed(self, duration: SignedDuration) -> Option<Self> {
        self.0.checked_add(duration.0).ok().map(Self)
    }
    /// `checked_sub_signed` of `chrono::DateTime<Utc>`.
    pub fn checked_sub_signed(self, duration: SignedDuration) -> Option<Self> {
        self.0.checked_sub(duration.0).ok().map(Self)
    }
    /// `naive_utc()` of `chrono::DateTime<Utc>`: the UTC calendar date and time.
    pub fn to_utc_datetime(self) -> civil::DateTime {
        civil::DateTime(tz::Offset::UTC.to_datetime(self.0))
    }
    /// `DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc)`: `None` when
    /// the calendar date and time falls outside jiff's UTC timestamp range,
    /// which is narrower than the `civil::DateTime` range near year 9999.
    pub fn from_utc(local: civil::DateTime) -> Option<Self> {
        tz::Offset::UTC.to_timestamp(local.0).ok().map(Self)
    }
}

/// Like `chrono`, `DateTime<Utc> + Duration` panics when the result leaves the
/// representable range; callers rely on `checked_add_signed` for fallible math.
impl Add<SignedDuration> for Timestamp {
    type Output = Self;
    fn add(self, duration: SignedDuration) -> Self {
        self.checked_add_signed(duration).expect("timestamp out of range")
    }
}

/// Like `chrono`, `DateTime<Utc> - Duration` panics when the result leaves the
/// representable range; callers rely on `checked_sub_signed` for fallible math.
impl Sub<SignedDuration> for Timestamp {
    type Output = Self;
    fn sub(self, duration: SignedDuration) -> Self {
        self.checked_sub_signed(duration).expect("timestamp out of range")
    }
}

/// `DateTime<Utc> - DateTime<Utc>` as `chrono::Duration`.
impl Sub<Timestamp> for Timestamp {
    type Output = SignedDuration;
    fn sub(self, other: Self) -> SignedDuration {
        SignedDuration(self.0 - other.0)
    }
}

/// A span of time, mirroring `chrono::Duration`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SignedDuration(JSignedDuration);

impl SignedDuration {
    /// A duration of `secs` seconds.
    pub fn seconds(secs: i64) -> Option<Self> {
        Some(Self(JSignedDuration::from_secs(secs)))
    }
    /// A duration of `millis` milliseconds.
    pub fn milliseconds(millis: i64) -> Option<Self> {
        Some(Self(JSignedDuration::from_millis(millis)))
    }
    /// A duration of `micros` microseconds.
    pub fn microseconds(micros: i64) -> Option<Self> {
        Some(Self(JSignedDuration::from_micros(micros)))
    }
    /// A duration of `mins` minutes, or `None` on overflow.
    pub fn minutes(mins: i64) -> Option<Self> {
        mins.checked_mul(60).map(|secs| Self(JSignedDuration::from_secs(secs)))
    }
    /// A duration of `hours` hours, or `None` on overflow.
    pub fn hours(hours: i64) -> Option<Self> {
        JSignedDuration::try_from_hours(hours).map(Self)
    }
    /// A duration of `days` 24-hour days, or `None` on overflow.
    pub fn days(days: i64) -> Option<Self> {
        days.checked_mul(86_400).map(|secs| Self(JSignedDuration::from_secs(secs)))
    }
    /// Total microseconds, or `None` when it does not fit in `i64`.
    pub fn num_microseconds(self) -> Option<i64> {
        i64::try_from(self.0.as_micros()).ok()
    }
    /// Total whole seconds (floor).
    pub fn num_seconds(self) -> i64 {
        self.0.as_secs()
    }
    /// `chrono::Duration::num_days()`: total whole days (truncating toward zero).
    pub fn num_days(self) -> i64 {
        self.0.as_secs() / 86_400
    }
    /// Total whole milliseconds (truncating toward zero), saturating like the
    /// other `num_*` accessors when the span does not fit in `i64`.
    pub fn num_milliseconds(self) -> i64 {
        match i64::try_from(self.0.as_millis()) {
            Ok(value) => value,
            Err(_) => {
                if self.0.is_negative() {
                    i64::MIN
                } else {
                    i64::MAX
                }
            }
        }
    }
    /// `chrono::Duration::abs()`: the same span without its sign.
    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }
    /// Whether the duration is exactly zero.
    pub fn is_zero(self) -> bool {
        self.0.is_zero()
    }
}

/// Calendar-only types, mirroring `chrono::NaiveDate`/`NaiveTime`/`NaiveDateTime`.
pub mod civil {
    use super::SignedDuration;
    use std::fmt;
    use std::str::FromStr;

    /// A proleptic Gregorian calendar date (`chrono::NaiveDate`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Date(pub(crate) jiff::civil::Date);

    impl Date {
        /// `NaiveDate::MIN`: the first representable date.
        pub const MIN: Self = Self(jiff::civil::Date::MIN);
        /// `NaiveDate::MAX`: the last representable date.
        pub const MAX: Self = Self(jiff::civil::Date::MAX);
        /// `NaiveDate::from_ymd_opt`: `None` for an invalid calendar date.
        pub fn from_ymd_opt(year: i32, month: i8, day: i8) -> Option<Self> {
            let year = i16::try_from(year).ok()?;
            jiff::civil::Date::new(year, month, day).ok().map(Self)
        }
        /// `NaiveDate::from_isoywd_opt`: the `weekday` of ISO week `week` of
        /// `year`; `None` for an out-of-range week or weekday.
        pub fn from_isoywd_opt(year: i32, week: u32, weekday: Weekday) -> Option<Self> {
            let year = i16::try_from(year).ok()?;
            let week = i8::try_from(week).ok()?;
            jiff::civil::ISOWeekDate::new(year, week, weekday.0)
                .ok()
                .map(|week_date| Self(jiff::civil::Date::from_iso_week_date(week_date)))
        }
        /// The proleptic Gregorian year.
        pub fn year(self) -> i32 {
            i32::from(self.0.year())
        }
        /// The month, `1..=12`.
        pub fn month(self) -> i8 {
            self.0.month()
        }
        /// The day of month, `1..=31`.
        pub fn day(self) -> i8 {
            self.0.day()
        }
        /// `NaiveDate::pred_opt`: the previous day, or `None` at the range start.
        pub fn pred_opt(self) -> Option<Self> {
            self.0.yesterday().ok().map(Self)
        }
        /// `NaiveDate::succ_opt`: the next day, or `None` at the range end.
        pub fn succ_opt(self) -> Option<Self> {
            self.0.tomorrow().ok().map(Self)
        }
        /// `NaiveDate::and_time`.
        pub fn and_time(self, time: Time) -> DateTime {
            DateTime(self.0.to_datetime(time.0))
        }
        /// `NaiveDate::and_hms_opt`.
        pub fn and_hms_opt(self, hour: i8, minute: i8, second: i8) -> Option<DateTime> {
            Time::from_hms_opt(hour, minute, second).map(|time| self.and_time(time))
        }
    }

    /// `%Y-%m-%d`, like `NaiveDate::to_string`.
    impl fmt::Display for Date {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{}", self.0)
        }
    }

    /// Strict `YYYY-MM-DD`, like `NaiveDate::from_str`.
    impl FromStr for Date {
        type Err = jiff::Error;
        fn from_str(s: &str) -> Result<Self, Self::Err> {
            jiff::civil::Date::strptime("%Y-%m-%d", s).map(Self)
        }
    }

    /// `%Y-%m-%d`, like `chrono::NaiveDate`'s serde.
    impl serde::Serialize for Date {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(&self.to_string())
        }
    }

    /// Strict `YYYY-MM-DD`, like `chrono::NaiveDate`'s serde.
    impl<'de> serde::Deserialize<'de> for Date {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let text = String::deserialize(deserializer)?;
            text.parse().map_err(|_| serde::de::Error::custom("invalid date"))
        }
    }

    /// A day of the week (`chrono::Weekday`), Monday first.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Weekday(pub(crate) jiff::civil::Weekday);

    impl Weekday {
        /// Monday.
        pub const MON: Self = Self(jiff::civil::Weekday::Monday);
        /// Tuesday.
        pub const TUE: Self = Self(jiff::civil::Weekday::Tuesday);
        /// Wednesday.
        pub const WED: Self = Self(jiff::civil::Weekday::Wednesday);
        /// Thursday.
        pub const THU: Self = Self(jiff::civil::Weekday::Thursday);
        /// Friday.
        pub const FRI: Self = Self(jiff::civil::Weekday::Friday);
        /// Saturday.
        pub const SAT: Self = Self(jiff::civil::Weekday::Saturday);
        /// Sunday.
        pub const SUN: Self = Self(jiff::civil::Weekday::Sunday);
    }

    /// A time of day (`chrono::NaiveTime`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Time(pub(crate) jiff::civil::Time);

    impl Time {
        /// `NaiveTime::MIN`: midnight.
        pub const MIN: Self = Self(jiff::civil::Time::MIN);
        /// `NaiveTime::from_hms_opt`: `None` for an invalid time.
        pub fn from_hms_opt(hour: i8, minute: i8, second: i8) -> Option<Self> {
            jiff::civil::Time::new(hour, minute, second, 0).ok().map(Self)
        }
    }

    /// `%H:%M`, matching `NaiveTime::format("%H:%M")` call sites.
    impl fmt::Display for Time {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{:02}:{:02}", self.0.hour(), self.0.minute())
        }
    }

    /// A date without a time zone (`chrono::NaiveDateTime`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct DateTime(pub(crate) jiff::civil::DateTime);

    impl DateTime {
        /// `NaiveDateTime::from_ymd_hms_opt`.
        pub fn from_ymd_hms_opt(
            year: i32,
            month: i8,
            day: i8,
            hour: i8,
            minute: i8,
            second: i8,
        ) -> Option<Self> {
            let year = i16::try_from(year).ok()?;
            jiff::civil::DateTime::new(year, month, day, hour, minute, second, 0)
                .ok()
                .map(Self)
        }
        /// The calendar date part.
        pub fn date(self) -> Date {
            Date(self.0.date())
        }
        /// The time-of-day part.
        pub fn time(self) -> Time {
            Time(self.0.time())
        }
        /// The proleptic Gregorian year.
        pub fn year(self) -> i32 {
            i32::from(self.0.year())
        }
        /// The month, `1..=12`.
        pub fn month(self) -> i8 {
            self.0.month()
        }
        /// The day of month, `1..=31`.
        pub fn day(self) -> i8 {
            self.0.day()
        }
        /// The hour, `0..=23`.
        pub fn hour(self) -> i8 {
            self.0.hour()
        }
        /// The minute, `0..=59`.
        pub fn minute(self) -> i8 {
            self.0.minute()
        }
        /// The second, `0..=59`.
        pub fn second(self) -> i8 {
            self.0.second()
        }
        /// Sub-second nanoseconds, as `exports::normalized_time` prints manually.
        pub fn nanosecond(self) -> u32 {
            self.0.subsec_nanosecond().cast_unsigned()
        }
        /// `NaiveDateTime::checked_sub_signed`: `None` when the result leaves the range.
        pub fn checked_sub_signed(self, duration: SignedDuration) -> Option<Self> {
            self.0.checked_sub(duration.0).ok().map(Self)
        }
    }

    /// `NaiveDateTime + Duration`, panicking when the result leaves the range.
    impl std::ops::Add<SignedDuration> for DateTime {
        type Output = Self;
        fn add(self, duration: SignedDuration) -> Self {
            Self(self.0 + duration.0)
        }
    }

    /// `NaiveDateTime - Duration`, panicking when the result leaves the range.
    impl std::ops::Sub<SignedDuration> for DateTime {
        type Output = Self;
        fn sub(self, duration: SignedDuration) -> Self {
            Self(self.0 - duration.0)
        }
    }

    /// `NaiveDateTime - NaiveDateTime` as `chrono::Duration`.
    impl std::ops::Sub<DateTime> for DateTime {
        type Output = SignedDuration;
        fn sub(self, other: Self) -> SignedDuration {
            // A civil difference is a day-time span; days resolve as fixed
            // 24-hour seconds without an anchor date, like chrono's naive diff.
            SignedDuration(
                (self.0 - other.0)
                    .to_duration(jiff::SpanRelativeTo::days_are_24_hours())
                    .expect("civil date time difference in range"),
            )
        }
    }

    /// `%Y-%m-%dT%H:%M:%S` without a fractional part.
    impl fmt::Display for DateTime {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "{}T{:02}:{:02}:{:02}",
                self.0.date(),
                self.0.hour(),
                self.0.minute(),
                self.0.second()
            )
        }
    }
}

/// A named time zone, mirroring the `chrono_tz::Europe::Madrid` usage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeZone(tz::TimeZone);

impl TimeZone {
    /// `timezone.parse::<chrono_tz::Tz>().ok()`: a named IANA zone, `None` when unknown.
    ///
    /// Resolves against the system database first, then falls back to the
    /// bundled copy, so zones stored from newer tzdata (`America/Coyhaique`)
    /// keep validating on hosts with older system data.
    pub fn get(name: &str) -> Option<Self> {
        tz::TimeZone::get(name)
            .or_else(|_| tz::TimeZoneDatabase::bundled().get(name))
            .ok()
            .map(Self)
    }
    /// `chrono_tz::TZ_VARIANTS`: every IANA zone name known to the system or
    /// bundled database, sorted by name like chrono's static list.
    pub fn available_names() -> Vec<String> {
        // jiff yields `TimeZoneName` strings directly and makes no ordering
        // promise, so collect, sort and drop the overlap between the two
        // databases explicitly.
        let mut names: Vec<String> = tz::db()
            .available()
            .chain(tz::TimeZoneDatabase::bundled().available())
            .map(|name| name.as_str().to_owned())
            .collect();
        names.sort();
        names.dedup();
        names
    }
    /// `chrono_tz::Europe::Madrid`.
    pub fn madrid() -> &'static Self {
        static TIME_ZONE: OnceLock<TimeZone> = OnceLock::new();
        TIME_ZONE.get_or_init(|| Self(tz::TimeZone::get("Europe/Madrid").expect("Europe/Madrid")))
    }
    /// `chrono_tz::Atlantic::Canary_Islands`.
    pub fn canary() -> &'static Self {
        static TIME_ZONE: OnceLock<TimeZone> = OnceLock::new();
        TIME_ZONE.get_or_init(|| {
            Self(tz::TimeZone::get("Atlantic/Canary").expect("Atlantic/Canary"))
        })
    }
    /// `TimeZone::from_local_datetime(&naive).single()`: `None` for a DST gap
    /// or a fold, where jiff reports two instants via `unambiguous()`.
    pub fn to_local(&self, local: civil::DateTime) -> Option<Timestamp> {
        self.0
            .to_ambiguous_zoned_datetime(local.0)
            .unambiguous()
            .ok()
            .map(|zoned| Timestamp(zoned.timestamp()))
    }
    /// `time.with_timezone(&zone).naive_local()`.
    pub fn to_local_datetime(&self, at: Timestamp) -> civil::DateTime {
        civil::DateTime(at.0.to_zoned_datetime(self.0.clone()).datetime())
    }
    /// `chrono_tz::Tz::name()`: the IANA identifier.
    pub fn name(&self) -> Option<&str> {
        self.0.iana_name()
    }
    /// `TimeZone::from_local_datetime(&local).earliest()`: `Some` for a single
    /// mapping or a fold (the earlier instant), `None` for a DST gap.
    pub fn to_local_earliest(&self, local: civil::DateTime) -> Option<Timestamp> {
        let ambiguous = self.0.to_ambiguous_zoned_datetime(local.0);
        if let Ok(zoned) = ambiguous.clone().unambiguous() {
            return Some(Timestamp(zoned.timestamp()));
        }
        let earliest = ambiguous.earlier().ok()?;
        // For a fold the civil datetime round-trips; for a gap it does not.
        if earliest.datetime() == local.0 {
            Some(Timestamp(earliest.timestamp()))
        } else {
            None // gap
        }
    }
    /// The UTC offset in seconds at the given instant, for `±HH:MM` printing.
    pub fn offset_at(&self, at: Timestamp) -> i32 {
        self.0.to_offset(at.0).seconds()
    }
    fn offset_seconds(&self, at: Timestamp) -> i32 {
        self.0.to_offset(at.0).seconds()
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

/// `chrono::DateTime<Utc>::to_rfc3339()`: AutoSi fraction and a `+00:00` offset.
pub fn rfc3339_auto(at: &Timestamp) -> String {
    format_rfc3339(at.0, subsec_digits(at.subsec_nanos()), "+00:00")
}

/// `chrono::DateTime<Utc>`'s `Display`: an RFC 3339 string with an AutoSi
/// fraction and a `Z` suffix.
impl std::fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.pad(&format_rfc3339(
            self.0,
            subsec_digits(self.subsec_nanos()),
            "Z",
        ))
    }
}

/// `to_rfc3339_opts(SecondsFormat::Secs, false)`.
pub fn rfc3339_secs(at: &Timestamp) -> String {
    format_rfc3339(at.0, 0, "+00:00")
}

/// `to_rfc3339_opts(SecondsFormat::Micros, false)`: exactly six digits,
/// truncating nanoseconds, with a `+00:00` offset.
pub fn rfc3339_micros(at: &Timestamp) -> String {
    format_rfc3339(at.0, 6, "+00:00")
}

/// `to_rfc3339_opts(SecondsFormat::Micros, true)`: exactly six digits and `Z`.
pub fn rfc3339_micros_z(at: &Timestamp) -> String {
    format_rfc3339(at.0, 6, "Z")
}

/// `to_rfc3339_opts(SecondsFormat::Millis, false)` in a named zone: exactly
/// three digits and a `±HH:MM` offset, never `Z`.
pub fn rfc3339_millis_offset(at: &Timestamp, zone: &TimeZone) -> String {
    let local = at.0.to_zoned_datetime(zone.0.clone()).datetime();
    format_rfc3339_civil(&local, 3, &offset_string(zone.offset_seconds(*at)))
}

/// Formats a UTC instant with a fixed fraction width and offset suffix.
fn format_rfc3339(ts: JTimestamp, digits: usize, suffix: &str) -> String {
    let local = tz::Offset::UTC.to_datetime(ts);
    format_rfc3339_civil(&local, digits, suffix)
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
pub fn offset_string(seconds: i32) -> String {
    let (sign, magnitude) = if seconds < 0 { ('-', -seconds) } else { ('+', seconds) };
    let minutes = (magnitude + 30) / 60;
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// chrono rejects a `:60` seconds field while jiff clamps it to `:59`, so the
/// statistics parsers check the seconds component before normalizing.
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

/// `DateTime::parse_from_rfc3339(...).with_timezone(&Utc)`: strict RFC 3339,
/// rejecting leap seconds and jiff's bracketed zone annotations.
pub fn parse_rfc3339(value: &str) -> Option<Timestamp> {
    if value.contains('[') || has_leap_second(value) {
        return None;
    }
    let widened = widen_signed_year(value);
    let value = truncate_fraction(&widened);
    JTimestamp::from_str(&value).ok().map(Timestamp)
}

/// `FixedOffset::from_offset(offset).from_local_datetime(&local).single().unwrap().with_timezone(&Utc)`:
/// interprets a civil datetime as being at the given UTC offset in seconds,
/// `None` when the result falls outside the representable timestamp range.
pub fn timestamp_from_offset(local: civil::DateTime, offset_secs: i32) -> Option<Timestamp> {
    let offset = tz::Offset::from_seconds(offset_secs).ok()?;
    offset.to_timestamp(local.0).ok().map(Timestamp)
}

/// `DateTime::<Utc>::from_str`: strict RFC 3339, like `"…Z".parse()`.
impl FromStr for Timestamp {
    type Err = jiff::Error;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        // chrono rejected leap seconds and does not accept jiff's bracketed
        // zone annotations in an RFC 3339 instant.
        if value.contains('[') || has_leap_second(value) {
            return Err(jiff::Error::from_args(format_args!("invalid RFC 3339 timestamp")));
        }
        let widened = widen_signed_year(value);
        let value = truncate_fraction(&widened);
        JTimestamp::from_str(&value).map(Self)
    }
}

/// `NaiveDateTime::parse_from_str` for the formats SantaCita stores:
/// `%Y-%m-%dT%H:%M:%S%.f`, `%Y-%m-%d %H:%M:%S%.f`, `%Y-%m-%dT%H:%M` and
/// `%Y-%m-%d %H:%M`. jiff's `strptime` has no `%.f`, so the optional
/// `.ddd` fraction (0-9 digits, right-padded to nanoseconds) is split off.
pub fn parse_naive_datetime(value: &str, format: &str) -> Option<civil::DateTime> {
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
    let jiff_format = match format {
        "%Y-%m-%dT%H:%M:%S%.f" | "%Y-%m-%dT%H:%M" => "%Y-%m-%dT%H:%M",
        _ => "%Y-%m-%d %H:%M",
    };
    let jiff_format = if format.contains("%S") {
        if format.contains('T') {
            "%Y-%m-%dT%H:%M:%S"
        } else {
            "%Y-%m-%d %H:%M:%S"
        }
    } else {
        jiff_format
    };
    let mut parsed = jiff::civil::DateTime::strptime(jiff_format, head).ok()?;
    if let Some(digits) = fraction {
        let nanos: i32 = format!("{digits:0<9}").parse().ok()?;
        parsed = parsed.with().subsec_nanosecond(nanos).build().ok()?;
    }
    Some(civil::DateTime(parsed))
}

/// `NaiveDate::parse_from_str(value, "%Y-%m-%d")`: chrono ignores padding, so
/// month and day may have one or two digits, but no trailing input is allowed.
pub fn parse_naive_date(value: &str, format: &str) -> Option<civil::Date> {
    if format != "%Y-%m-%d" {
        return None;
    }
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

/// `NaiveTime::parse_from_str(value, "%H:%M")`: strict, no trailing input.
pub fn parse_naive_time(value: &str, format: &str) -> Option<civil::Time> {
    if format != "%H:%M" {
        return None;
    }
    jiff::civil::Time::strptime("%H:%M", value).ok().map(civil::Time)
}

/// Serde as `chrono::DateTime<Utc>`: an RFC 3339 string with an AutoSi
/// fraction and a `Z` suffix. `Option<Timestamp>` and
/// `Vec<(Timestamp, Timestamp)>` fields of persisted states round-trip.
impl serde::Serialize for Timestamp {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// Same wire format.
impl<'de> serde::Deserialize<'de> for Timestamp {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_str(&text).map_err(|_| serde::de::Error::custom("invalid RFC 3339 timestamp"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64, nanos: u32) -> Timestamp {
        Timestamp(
            JTimestamp::from_second(secs)
                .unwrap()
                .checked_add(JSignedDuration::from_nanos(i64::from(nanos)))
                .unwrap(),
        )
    }

    #[test]
    fn rfc3339_auto_matches_chrono() {
        assert_eq!(rfc3339_auto(&Timestamp::from_millis(0).unwrap()), "1970-01-01T00:00:00+00:00");
        assert_eq!(rfc3339_auto(&at(1_793_361_600, 123_000_000)), "2026-10-30T12:00:00.123+00:00");
        assert_eq!(rfc3339_auto(&at(1_793_361_600, 123_456_000)), "2026-10-30T12:00:00.123456+00:00");
        assert_eq!(rfc3339_auto(&at(1_793_361_600, 123_456_789)), "2026-10-30T12:00:00.123456789+00:00");
    }

    #[test]
    fn rfc3339_opts_match_chrono() {
        let us = at(1_793_361_600, 456_789_000);
        assert_eq!(rfc3339_secs(&us), "2026-10-30T12:00:00+00:00");
        assert_eq!(rfc3339_micros(&us), "2026-10-30T12:00:00.456789+00:00");
        assert_eq!(rfc3339_micros_z(&us), "2026-10-30T12:00:00.456789Z");
        assert_eq!(rfc3339_micros(&at(1_793_361_600, 123_456_789)), "2026-10-30T12:00:00.123456+00:00");
    }

    #[test]
    fn madrid_millis_offset_always_shows_offset() {
        let summer = parse_rfc3339("2026-06-15T12:00:00Z").unwrap();
        let winter = parse_rfc3339("2026-12-15T12:00:00Z").unwrap();
        assert_eq!(rfc3339_millis_offset(&summer, TimeZone::madrid()), "2026-06-15T14:00:00.000+02:00");
        assert_eq!(rfc3339_millis_offset(&winter, TimeZone::madrid()), "2026-12-15T13:00:00.000+01:00");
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
            serde_json::to_string(&Row { at: at(1_793_361_600, 123_000_000) }).unwrap(),
            r#"{"at":"2026-10-30T12:00:00.123Z"}"#
        );
        assert_eq!(
            serde_json::from_str::<Row>(r#"{"at":"2026-10-30T12:00:00.456789+00:00"}"#).unwrap(),
            Row { at: at(1_793_361_600, 456_789_000) }
        );
    }

    #[test]
    fn parses_rfc3339_offsets_and_z() {
        assert_eq!(parse_rfc3339("2026-11-10T11:00:00Z").unwrap().as_seconds(), 1_794_308_400);
        assert_eq!(parse_rfc3339("2026-11-10T11:00:00.5+00:00").unwrap().subsec_nanos(), 500_000_000);
        assert_eq!(parse_rfc3339("2026-11-10T12:00:00+01:00").unwrap(), parse_rfc3339("2026-11-10T11:00:00Z").unwrap());
    }

    #[test]
    fn naive_date_round_trip() {
        let date = civil::Date::from_ymd_opt(2026, 12, 7).unwrap();
        assert_eq!(date.to_string(), "2026-12-07");
        assert_eq!(parse_naive_date("2026-12-07", "%Y-%m-%d"), Some(date));
        assert_eq!(parse_naive_date("2026-12-07 ", "%Y-%m-%d"), None);
        assert_eq!(date.succ_opt().unwrap().to_string(), "2026-12-08");
        assert_eq!(date.year(), 2026);
        assert_eq!(date.month(), 12);
        assert_eq!(date.day(), 7);
    }

    #[test]
    fn naive_datetime_formats() {
        let parsed = parse_naive_datetime("2026-12-07T10:36", "%Y-%m-%dT%H:%M").unwrap();
        assert_eq!(parsed.to_string(), "2026-12-07T10:36:00");
        assert_eq!(parsed.nanosecond(), 0);
        let parsed = parse_naive_datetime("2026-12-07 10:36:09.123", "%Y-%m-%d %H:%M:%S%.f").unwrap();
        assert_eq!(parsed.nanosecond(), 123_000_000);
        let parsed = parse_naive_datetime("2026-12-07T10:36:09.123456789", "%Y-%m-%dT%H:%M:%S%.f").unwrap();
        assert_eq!(parsed.nanosecond(), 123_456_789);
        assert_eq!(parse_naive_datetime("2026-12-07T10:36:09.", "%Y-%m-%dT%H:%M:%S%.f"), None);
        assert_eq!(
            civil::DateTime::from_ymd_hms_opt(2026, 12, 7, 10, 36, 9).unwrap().to_string(),
            "2026-12-07T10:36:09"
        );
    }

    #[test]
    fn naive_time_formats() {
        let time = parse_naive_time("09:05", "%H:%M").unwrap();
        assert_eq!(time.to_string(), "09:05");
        assert_eq!(civil::Time::MIN.to_string(), "00:00");
    }

    #[test]
    fn madrid_single_rejects_gap_and_fold() {
        let gap = civil::DateTime::from_ymd_hms_opt(2026, 3, 29, 2, 30, 0).unwrap();
        assert_eq!(TimeZone::madrid().to_local(gap), None);
        let fold = civil::DateTime::from_ymd_hms_opt(2026, 10, 25, 2, 30, 0).unwrap();
        assert_eq!(TimeZone::madrid().to_local(fold), None);
        let noon = civil::DateTime::from_ymd_hms_opt(2026, 6, 15, 14, 0, 0).unwrap();
        assert_eq!(TimeZone::madrid().to_local(noon), parse_rfc3339("2026-06-15T12:00:00Z"));
        assert_eq!(
            TimeZone::madrid().to_local_datetime(parse_rfc3339("2026-12-07T00:30:00Z").unwrap()),
            civil::DateTime::from_ymd_hms_opt(2026, 12, 7, 1, 30, 0).unwrap()
        );
    }

    #[test]
    fn duration_and_timestamp_math() {        let base = Timestamp::from_millis(1_793_361_600_123).unwrap();
        assert_eq!(base.as_millis(), 1_793_361_600_123);
        assert_eq!(base.subsec_micros(), 123_000);
        assert_eq!(base.subsec_nanos(), 123_000_000);
        let pause = SignedDuration::microseconds(1_500).unwrap();
        assert_eq!((base + pause) - base, pause);
        assert_eq!(base.checked_add_signed(pause), Some(base + pause));
        assert_eq!(base.checked_sub_signed(pause), Some(base - pause));
        assert_eq!(SignedDuration::days(1).unwrap().num_seconds(), 86_400);
        assert_eq!(SignedDuration::hours(2).unwrap().num_microseconds(), Some(7_200_000_000));
        assert!(SignedDuration::seconds(0).unwrap().is_zero());
    }

    #[test]
    fn utc_datetime_round_trip() {
        let at = at(1_793_361_600, 123_456_000);
        let naive = at.to_utc_datetime();
        assert_eq!(naive.year(), 2026);
        assert_eq!(naive.month(), 10);
        assert_eq!(naive.day(), 30);
        assert_eq!(naive.hour(), 12);
        assert_eq!(naive.minute(), 0);
        assert_eq!(naive.second(), 0);
        assert_eq!(naive.nanosecond(), 123_456_000);
        assert_eq!(Timestamp::from_utc(naive), Some(at));
        assert_eq!(
            Timestamp::from_utc(civil::DateTime::from_ymd_hms_opt(1970, 1, 1, 0, 0, 0).unwrap()),
            Some(Timestamp::from_millis(0).unwrap())
        );
    }

    #[test]
    fn signed_duration_abs_and_millis() {
        let back = SignedDuration::milliseconds(-1_500).unwrap();
        assert_eq!(back.num_milliseconds(), -1_500);
        assert_eq!(back.abs().num_milliseconds(), 1_500);
        assert_eq!(SignedDuration::seconds(2).unwrap().num_milliseconds(), 2_000);
        assert_eq!(SignedDuration::microseconds(-2_500).unwrap().abs().num_microseconds(), Some(2_500));
    }

    #[test]
    fn signed_duration_minutes() {
        assert_eq!(SignedDuration::minutes(1).unwrap().num_seconds(), 60);
        assert_eq!(SignedDuration::minutes(60).unwrap().num_seconds(), 3_600);
        assert_eq!(SignedDuration::minutes(-5).unwrap().num_seconds(), -300);
    }

    #[test]
    fn civil_datetime_checked_sub_signed() {
        let dt = civil::DateTime::from_ymd_hms_opt(2026, 3, 29, 2, 30, 0).unwrap();
        let one_min = SignedDuration::minutes(1).unwrap();
        assert_eq!(
            dt.checked_sub_signed(one_min),
            Some(civil::DateTime::from_ymd_hms_opt(2026, 3, 29, 2, 29, 0).unwrap())
        );
    }

    #[test]
    fn available_names_are_sorted_iana_ids() {
        let names = TimeZone::available_names();
        assert!(names.contains(&"Europe/Madrid".to_owned()));
        assert!(names.contains(&"Atlantic/Canary".to_owned()));
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(names.iter().all(|name| TimeZone::get(name).is_some()));
    }

    #[test]
    fn timezone_name_returns_iana_id() {
        assert_eq!(TimeZone::madrid().name(), Some("Europe/Madrid"));
        assert_eq!(TimeZone::canary().name(), Some("Atlantic/Canary"));
    }

    #[test]
    fn timezone_get_accepts_iana_names_only() {
        assert_eq!(TimeZone::get("Europe/Madrid").unwrap().name(), Some("Europe/Madrid"));
        assert_eq!(TimeZone::get("Atlantic/Canary").unwrap().name(), Some("Atlantic/Canary"));
        assert_eq!(TimeZone::get("Not/AZone"), None);
        assert_eq!(TimeZone::get(""), None);
    }

    #[test]
    fn civil_datetime_time_part() {
        let parsed = parse_naive_datetime("2026-12-07T09:05", "%Y-%m-%dT%H:%M").unwrap();
        assert_eq!(parsed.time(), parse_naive_time("09:05", "%H:%M").unwrap());
        assert_eq!(parsed.time().to_string(), "09:05");
    }

    #[test]
    fn to_local_earliest_gap_returns_none() {
        let gap = civil::DateTime::from_ymd_hms_opt(2026, 3, 29, 2, 30, 0).unwrap();
        assert_eq!(TimeZone::madrid().to_local_earliest(gap), None);
    }

    #[test]
    fn to_local_earliest_fold_returns_earlier() {
        let fold = civil::DateTime::from_ymd_hms_opt(2026, 10, 25, 2, 30, 0).unwrap();
        // Europe/Madrid fold: 02:30 occurs twice; earliest is CEST (+02:00).
        assert_eq!(
            TimeZone::madrid().to_local_earliest(fold),
            parse_rfc3339("2026-10-25T00:30:00Z")
        );
    }

    #[test]
    fn to_local_earliest_single() {
        let noon = civil::DateTime::from_ymd_hms_opt(2026, 6, 15, 14, 0, 0).unwrap();
        assert_eq!(
            TimeZone::madrid().to_local_earliest(noon),
            parse_rfc3339("2026-06-15T12:00:00Z")
        );
    }

    #[test]
    fn timestamp_from_offset_matches_chrono() {
        let local = civil::DateTime::from_ymd_hms_opt(2026, 3, 29, 2, 30, 0).unwrap();
        // +01:00 = 3600 seconds
        let ts = timestamp_from_offset(local, 3600).unwrap();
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
}
